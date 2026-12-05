#!/usr/bin/env python3
"""End-to-end API checks against a running stack (stdlib only).

    python3 scripts/smoke_test.py                         # http://localhost:8080
    BASE_URL=https://shop.example.com python3 scripts/smoke_test.py

Needs the demo seed (docker compose runs it) and SEED_DEMO_PASSWORD in the environment
or in .env. Creates throwaway users/products/orders; safe to run repeatedly.
Registration emails are read from Mailpit (MAILPIT_URL, default http://localhost:8025).
"""

import json
import os
import pathlib
import re
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
import uuid

BASE = os.environ.get("BASE_URL", "http://localhost:8080").rstrip("/")
API = f"{BASE}/api/v1"
MAILPIT = os.environ.get("MAILPIT_URL", "http://localhost:8025").rstrip("/")


def demo_password():
    if os.environ.get("SEED_DEMO_PASSWORD"):
        return os.environ["SEED_DEMO_PASSWORD"]
    env = pathlib.Path(__file__).resolve().parent.parent / ".env"
    for line in env.read_text().splitlines():
        if line.startswith("SEED_DEMO_PASSWORD="):
            return line.split("=", 1)[1].strip().strip("'\"")
    sys.exit("SEED_DEMO_PASSWORD not set")


PASSWORD = demo_password()
FAILURES = []


def call(method, path, body=None, token=None, headers=None, raw_url=None, honour_429=True):
    """One request. A 429 is waited out (Retry-After) and retried, like a polite client;
    pass honour_429=False where the 429 itself is what is being tested."""
    status, payload, hdrs = _call(method, path, body, token, headers, raw_url)
    if status == 429 and honour_429:
        wait = min(int(hdrs.get("retry-after", "1")), 70)
        print(f"       (rate limited, waiting {wait}s as instructed by Retry-After)")
        time.sleep(wait)
        status, payload, hdrs = _call(method, path, body, token, headers, raw_url)
    return status, payload, hdrs


def _call(method, path, body, token, headers, raw_url):
    url = raw_url or f"{API}{path}"
    data = None if body is None else json.dumps(body).encode()
    req = urllib.request.Request(url, data=data, method=method)
    req.add_header("Accept", "application/json")
    if body is not None:
        req.add_header("Content-Type", "application/json")
    if token:
        req.add_header("Authorization", f"Bearer {token}")
    for k, v in (headers or {}).items():
        req.add_header(k, v)
    try:
        with urllib.request.urlopen(req, timeout=15) as resp:
            text = resp.read().decode()
            return resp.status, (json.loads(text) if text else None), {k.lower(): v for k, v in resp.headers.items()}
    except urllib.error.HTTPError as e:
        text = e.read().decode()
        try:
            payload = json.loads(text) if text else None
        except json.JSONDecodeError:
            payload = text
        return e.code, payload, {k.lower(): v for k, v in e.headers.items()}


def check(name, condition, detail=""):
    print(f"  {'ok  ' if condition else 'FAIL'} {name}" + (f"  ({detail})" if detail and not condition else ""))
    if not condition:
        FAILURES.append(name)


def mailpit(path):
    with urllib.request.urlopen(f"{MAILPIT}/api/v1{path}", timeout=10) as resp:
        return json.loads(resp.read().decode())


def wait_for_email(address, timeout=30):
    """The newest email to `address` (the outbox worker delivers within seconds)"""
    query = urllib.parse.quote(f'to:"{address}"')
    deadline = time.time() + timeout
    while time.time() < deadline:
        found = mailpit(f"/search?query={query}&limit=1")["messages"]
        if found:
            return mailpit(f"/message/{found[0]['ID']}")
        time.sleep(0.5)
    raise AssertionError(f"no email to {address} within {timeout}s (is Mailpit at {MAILPIT}?)")


def verification_token(message):
    match = re.search(r"/verify-email\?token=([A-Za-z0-9_-]+)", message["Text"])
    assert match, "no verification link in the email"
    return match.group(1)


def login(email, password=PASSWORD):
    status, body, _ = call("POST", "/auth/login", {"email": email, "password": password})
    assert status == 200, f"login {email}: {status} {body}"
    return body["token"]


def main():
    print("health")
    s, b, h = call("GET", "", raw_url=f"{BASE}/api/health")
    check("liveness 200", s == 200 and b["status"] == "ok")
    s, b, _ = call("GET", "", raw_url=f"{BASE}/api/ready")
    check("readiness: db + redis", s == 200 and b["database"] and b["redis"], b)
    check("security headers", h.get("x-content-type-options") == "nosniff" and h.get("cache-control") == "no-store" and h.get("x-frame-options") == "DENY", h)
    check("request id", len(h.get("x-request-id", "")) == 32, h)

    print("catalog")
    s, cats, _ = call("GET", "/categories")
    check("categories listed", s == 200 and len(cats) >= 8)
    s, page, h = call("GET", "/products?per_page=12&page=2&sort=price_asc")
    check("paginated products", s == 200 and len(page["data"]) == 12 and page["meta"]["current_page"] == 2, page.get("meta"))
    check("length-aware meta", page["meta"]["total"] >= 2000 and page["meta"]["from"] == 13 and page["meta"]["to"] == 24)
    prices = [p["price_cents"] for p in page["data"]]
    check("sorted by price", prices == sorted(prices))
    check("rate limit headers", "x-ratelimit-limit" in h)
    s, filtered, _ = call("GET", f"/products?category_id={cats[0]['id']}&in_stock=true&per_page=100")
    check("category + stock filter", s == 200 and all(p["category_id"] == cats[0]["id"] and p["stock"] > 0 for p in filtered["data"]))
    s, searched, _ = call("GET", "/products?search=%25")
    check("LIKE wildcards are literal", s == 200 and searched["meta"]["total"] == 0, searched.get("meta"))
    s, b, _ = call("GET", "/products?per_page=1000")
    check("per_page clamped to 100", s == 200 and b["meta"]["per_page"] == 100)
    s, b, _ = call("GET", "/products?min_price=500&max_price=100")
    check("min > max rejected (422)", s == 422 and "max_price" in b["errors"])
    s, b, _ = call("GET", "/products?evil=1")
    check("unknown query param rejected", s == 422)
    s, b, _ = call("GET", "/products/999999999")
    check("missing product 404 JSON", s == 404 and b["message"])
    s, b, _ = call("GET", "/products/abc")
    check("non-numeric id 404", s == 404)

    print("auth")
    email = f"smoke-{uuid.uuid4().hex[:10]}@example.com"
    s, b, _ = call("POST", "/auth/register", {"name": "Smoke Tester", "email": email.upper(), "password": "short"})
    check("weak password rejected", s == 422 and "password" in b["errors"], b)
    s, b, _ = call("POST", "/auth/register", {"name": "Smoke Tester", "email": email, "password": "a-long-password-1", "role": "admin"})
    check("mass assignment (role) rejected", s == 422, b)
    s, b, _ = call("POST", "/auth/register", {"name": "  Smoke Tester  ", "email": f"  {email.upper()} ", "password": "a-long-password-1"})
    check("register 201, no session before verification", s == 201 and "token" not in b and b["verification_required"] is True, b)
    check("email normalised, cooldown announced", b["email"] == email and email in b["message"] and b["resend_cooldown"] == 60, b)
    s, b, _ = call("POST", "/auth/register", {"name": "Dup", "email": email, "password": "a-long-password-1"})
    check("duplicate email 422", s == 422 and "email" in b["errors"])

    greek = f"smoke-el-{uuid.uuid4().hex[:10]}@example.com"
    s, b, _ = call("POST", "/auth/register", {"name": "Μαρία", "email": greek, "password": "a-long-password-1"}, headers={"Accept-Language": "el"})
    check("registration message in Greek", s == 201 and "Στείλαμε" in b["message"], b)

    print("email verification")
    # Sign-in attempts on the second account: each address allows 5 per 5 minutes per IP,
    # and the first one still needs its own for the checks further down
    s, b, _ = call("POST", "/auth/login", {"email": greek, "password": "a-long-password-1"})
    check("unverified login refused 403 auth.email_unverified", s == 403 and b["code"] == "auth.email_unverified", b)
    s, b, _ = call("POST", "/auth/login", {"email": greek, "password": "a-long-password-1"}, headers={"Accept-Language": "el"})
    check("refusal is localised (el)", s == 403 and "Επιβεβαιώστε" in b["message"], b)
    s, b, _ = call("POST", "/auth/login", {"email": greek, "password": "wrong-password"})
    check("wrong password on unverified account: plain 401 (no hint)", s == 401 and b["code"] == "auth.failed", b)
    mail = wait_for_email(greek)
    check("email in the registration language (el)", "Επιβεβαιώστε" in mail["Subject"] and 'lang="el"' in mail["HTML"] and "Μαρία" in mail["HTML"], mail["Subject"])
    mail = wait_for_email(email)
    check("verification email delivered (subject, recipient)", "Shop" in mail["Subject"] and mail["To"][0]["Address"] == email, mail["Subject"])
    check("email has themed HTML + text parts", "prefers-color-scheme: dark" in mail["HTML"] and "/verify-email?token=" in mail["Text"])
    check("email greets the user", "Smoke Tester" in mail["HTML"])
    token = verification_token(mail)
    s, b, _ = call("POST", "/auth/email/resend", {"email": email}, honour_429=False)
    check("resend within cooldown: 429 auth.verification.wait", s == 429 and b["code"] == "auth.verification.wait" and b["retry_after"] > 0, b)
    s, b, _ = call("POST", "/auth/email/resend", {"email": "nobody-" + email})
    check("resend for unknown address: 202, generic message", s == 202 and b["message"] and b["resend_cooldown"] == 60, b)
    s, b, _ = call("POST", "/auth/email/resend", {"email": "not-an-email"})
    check("resend validates the address", s == 422 and "email" in b["errors"], b)
    s, b, _ = call("POST", "/auth/email/verify", {"token": "shop_" + "A" * 43})
    check("unknown token 400 auth.verification.invalid", s == 400 and b["code"] == "auth.verification.invalid", b)
    s, b, _ = call("POST", "/auth/email/verify", {"token": "garbage"})
    check("malformed token 400", s == 400 and b["code"] == "auth.verification.invalid", b)
    s, b, _ = call("POST", "/auth/email/verify", {"token": token, "extra": 1})
    check("unknown fields rejected", s == 422, b)
    s, b, _ = call("POST", "/auth/email/verify", {"token": token})
    check("link verifies the address (no session)", s == 200 and b["email"] == email and "token" not in b, b)
    s, b, _ = call("POST", "/auth/email/verify", {"token": token})
    check("link works once", s == 400 and b["code"] == "auth.verification.invalid", b)
    s, b, _ = call("POST", "/auth/login", {"email": email, "password": "a-long-password-1"})
    check("verified user signs in", s == 200 and b["token"].startswith("shop_") and b["user"]["email_verified_at"], b)
    check("registered as plain user, name trimmed", b["user"]["role"] == "user" and b["user"]["name"] == "Smoke Tester")
    user_token = b["token"]
    s, b, _ = call("POST", "/auth/login", {"email": email, "password": "wrong-password"})
    check("bad password 401 (generic message)", s == 401 and "credentials" in b["message"])
    s, b, _ = call("POST", "/auth/login", {"email": "nobody-" + email, "password": "wrong-password"})
    check("unknown email: same 401", s == 401 and "credentials" in b["message"])
    s, me, _ = call("GET", "/auth/me", token=user_token)
    check("me", s == 200 and me["email"] == email and "orders.create" in me["permissions"] and "catalog.manage" not in me["permissions"])
    s, _, h = call("GET", "/auth/me")
    check("no token 401 + WWW-Authenticate", s == 401 and h.get("www-authenticate") == "Bearer")
    s, _, _ = call("GET", "/auth/me", token="shop_" + "A" * 43)
    check("forged token 401", s == 401)

    print("authorization (roles)")
    s, _, _ = call("GET", "/admin/products", token=user_token)
    check("user -> admin products 403", s == 403)
    s, _, _ = call("GET", "/admin/users", token=user_token)
    check("user -> admin users 403", s == 403)
    operator = login("operator@shop.test")
    admin = login("admin@shop.test")
    s, _, _ = call("GET", "/admin/products?status=all", token=operator)
    check("operator -> admin products 200", s == 200)
    s, _, _ = call("GET", "/admin/users", token=operator)
    check("operator -> users 403", s == 403)
    s, users, _ = call("GET", "/admin/users?per_page=5&search=smoke-", token=admin)
    check("admin -> users 200 + search", s == 200 and users["meta"]["total"] >= 1)
    s, stats, _ = call("GET", "/admin/dashboard", token=operator)
    check("operator dashboard", s == 200 and stats["users_total"] >= 4)

    print("catalog management")
    product = {"category_id": cats[0]["id"], "name": "Smoke Test Gadget", "description": "Created by smoke test", "price_cents": 1999, "stock": 3, "image_url": "javascript:alert(1)"}
    s, b, _ = call("POST", "/admin/products", product, token=operator)
    check("non-https image URL rejected", s == 422 and "image_url" in b["errors"], b)
    product["image_url"] = None
    s, created, _ = call("POST", "/admin/products", product, token=operator)
    check("operator creates product", s == 201 and created["stock"] == 3 and created["slug"] == "smoke-test-gadget", created)
    pid = created["id"]
    s, b, _ = call("GET", f"/products/{pid}")
    check("new product visible in store (cache invalidated)", s == 200 and b["name"] == "Smoke Test Gadget")
    s, _, _ = call("POST", "/admin/products", product, token=user_token)
    check("user cannot create products", s == 403)

    print("orders")
    order = {"items": [{"product_id": pid, "quantity": 2}], "shipping_name": "Smoke Tester", "shipping_address": "1 Test Street", "shipping_city": "Testville", "shipping_postal_code": "12345"}
    s, b, _ = call("POST", "/orders", {**order, "items": [{"product_id": pid, "quantity": 0}]}, token=user_token)
    check("quantity 0 rejected with path", s == 422 and "items.0.quantity" in b["errors"], b)
    key = uuid.uuid4().hex
    s, placed, _ = call("POST", "/orders", order, token=user_token, headers={"Idempotency-Key": key})
    check("order placed 201", s == 201 and placed["status"] == "pending" and placed["total_cents"] == 3998, placed)
    s, replay, _ = call("POST", "/orders", order, token=user_token, headers={"Idempotency-Key": key})
    check("idempotent replay returns same order", s == 200 and replay["id"] == placed["id"])
    s, b, _ = call("GET", f"/products/{pid}")
    check("stock decremented (detail cache invalidated)", b["stock"] == 1, b.get("stock"))
    s, b, _ = call("POST", "/orders", order, token=user_token)
    check("oversell prevented", s == 422 and "items.0.quantity" in b["errors"], b)
    s, mine, _ = call("GET", "/orders", token=user_token)
    check("own order history", s == 200 and mine["meta"]["total"] == 1)
    other = login("user@shop.test")
    s, _, _ = call("GET", f"/orders/{placed['id']}", token=other)
    check("other user's order is 404 (no leak)", s == 404)
    s, _, _ = call("GET", f"/orders/{placed['id']}", token=operator)
    check("staff sees any order", s == 200)
    s, b, _ = call("PATCH", f"/admin/orders/{placed['id']}/status", {"status": "delivered"}, token=operator)
    check("illegal transition 409", s == 409, b)
    s, b, _ = call("PATCH", f"/admin/orders/{placed['id']}/status", {"status": "paid"}, token=user_token)
    check("user cannot change status", s == 403)
    s, b, _ = call("POST", f"/orders/{placed['id']}/cancel", token=user_token)
    check("customer cancels pending order", s == 200 and b["status"] == "cancelled", b)
    s, b, _ = call("GET", f"/products/{pid}")
    check("cancel restored stock", b["stock"] == 3, b.get("stock"))

    print("access changes apply immediately")
    user_id = me["id"]
    s, b, _ = call("PATCH", f"/admin/users/{user_id}", {"role": "operator"}, token=admin)
    check("admin promotes user", s == 200 and b["role"] == "operator")
    s, _, _ = call("GET", "/admin/products", token=user_token)
    check("promotion effective on next request", s == 200)
    s, b, _ = call("PATCH", f"/admin/users/{me['id']}", {"role": "user"}, token=operator)
    check("operator cannot manage users", s == 403)
    s, admin_me, _ = call("GET", "/auth/me", token=admin)
    s, b, _ = call("PATCH", f"/admin/users/{admin_me['id']}", {"role": "user"}, token=admin)
    check("admin cannot demote themselves", s == 403)
    s, b, _ = call("PATCH", f"/admin/users/{user_id}", {"is_active": False}, token=admin)
    check("admin disables user", s == 200 and b["is_active"] is False)
    s, _, _ = call("GET", "/auth/me", token=user_token)
    check("disabled user's token revoked at once", s == 401)
    s, b, _ = call("POST", "/auth/login", {"email": email, "password": "a-long-password-1"})
    check("disabled user cannot log in", s == 403, b)
    call("PATCH", f"/admin/users/{user_id}", {"is_active": True, "role": "user"}, token=admin)

    print("sessions")
    t1 = login(email, "a-long-password-1")
    t2 = login(email, "a-long-password-1")
    s, _, _ = call("PUT", "/auth/password", {"current_password": "wrong", "password": "another-long-pass-2"}, token=t1)
    check("password change needs current password", s == 422)
    s, _, _ = call("PUT", "/auth/password", {"current_password": "a-long-password-1", "password": "another-long-pass-2"}, token=t1)
    check("password changed", s == 204)
    s1, _, _ = call("GET", "/auth/me", token=t1)
    s2, _, _ = call("GET", "/auth/me", token=t2)
    check("other sessions signed out, current kept", s1 == 200 and s2 == 401, (s1, s2))
    s, _, _ = call("POST", "/auth/logout", token=t1)
    s1, _, _ = call("GET", "/auth/me", token=t1)
    check("logout revokes the token", s == 204 and s1 == 401)

    print("cleanup")
    s, _, _ = call("DELETE", f"/admin/products/{pid}", token=operator)
    check("product deleted (order lines keep snapshot)", s == 204)
    s, b, _ = call("GET", f"/orders/{placed['id']}", token=admin)
    check("order still readable after product deletion", s == 200 and b["items"][0]["product_id"] is None and b["items"][0]["product_name"] == "Smoke Test Gadget")

    print("brute-force protection")
    target = f"victim-{uuid.uuid4().hex[:10]}@example.com"  # fresh account: its counter starts at 0
    statuses = [call("POST", "/auth/login", {"email": target, "password": f"guess-{i}"}, honour_429=False)[0] for i in range(7)]
    # At most 5 guesses per account+IP get through (fewer if the per-IP budget is already spent)
    check("login throttled (<= 5 guesses, then 429)", statuses[0] in (401, 429) and statuses.count(401) <= 5 and statuses[-2:] == [429, 429], statuses)

    print()
    if FAILURES:
        print(f"{len(FAILURES)} check(s) failed:", *FAILURES, sep="\n  - ")
        sys.exit(1)
    print("all checks passed")


if __name__ == "__main__":
    main()
