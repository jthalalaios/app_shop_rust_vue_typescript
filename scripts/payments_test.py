#!/usr/bin/env python3
"""End-to-end checks of checkout and payments against the local Compose stack.

Needs PAYMENT_PROVIDER=fake (the Compose default), ORDER_PAYMENT_TIMEOUT_MINUTES=120 (default),
SEED_DEMO_PASSWORD in the environment or in .env, and `docker compose` (it reads and shapes
rows through psql to reach states a browser cannot, e.g. an order past its payment deadline).
Covers: checkout idempotency (also with Redis wiped and under concurrency), one payment per
order under concurrent starts, refunds on cancellation, the processing guard, database
invariants, webhooks, admin listing validation, payment deadlines and the expiry sweep, and
voiding payments that never reached the provider. Takes about 1.5 minutes (it waits for the
reconciler's once-a-minute sweep).

    python3 scripts/payments_test.py
"""
import json
import os
import subprocess
import sys
import time
import urllib.error
import urllib.request
import uuid
from concurrent.futures import ThreadPoolExecutor

BASE = os.environ.get("BASE_URL", "http://localhost:8080").rstrip("/") + "/api/v1"
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def demo_password():
    if os.environ.get("SEED_DEMO_PASSWORD"):
        return os.environ["SEED_DEMO_PASSWORD"]
    for line in open(os.path.join(ROOT, ".env")).read().splitlines():
        if line.startswith("SEED_DEMO_PASSWORD="):
            return line.split("=", 1)[1].strip().strip("'\"")
    sys.exit("SEED_DEMO_PASSWORD not set")


PASSWORD = demo_password()
failures = []


def call(method, path, token=None, body=None, headers=None):
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(BASE + path, data=data, method=method)
    req.add_header("Accept", "application/json")
    if data is not None:
        req.add_header("Content-Type", "application/json")
    if token:
        req.add_header("Authorization", f"Bearer {token}")
    for k, v in (headers or {}).items():
        req.add_header(k, v)
    try:
        with urllib.request.urlopen(req, timeout=30) as r:
            raw = r.read()
            return r.status, json.loads(raw) if raw else None
    except urllib.error.HTTPError as e:
        raw = e.read()
        try:
            return e.code, json.loads(raw)
        except Exception:
            return e.code, raw.decode()


def check(name, cond, detail=""):
    print(("PASS " if cond else "FAIL ") + name + ("" if cond else f"  -> {detail}"))
    if not cond:
        failures.append(name)


def sql(query):
    out = subprocess.run(
        ["docker", "compose", "exec", "-T", "postgres", "sh", "-c", 'psql -U "$POSTGRES_USER" -d "$POSTGRES_DB" -At'],
        input=query, capture_output=True, text=True, cwd=ROOT,
    )
    return out.stdout.strip()


def login(email):
    s, b = call("POST", "/auth/login", body={"email": email, "password": PASSWORD})
    assert s == 200, (s, b)
    return b["token"]


user = login("user@shop.test")
admin = login("admin@shop.test")

s, meta = call("GET", "/meta")
check("meta exposes the unpaid order timeout", meta["payments"].get("unpaid_order_timeout_minutes") == 120, meta.get("payments"))
check("meta exposes payments", s == 200 and meta["payments"]["enabled"] and meta["payments"]["provider"] == "fake"
      and meta["payments"]["publishable_key"] is None and meta["payments"]["livemode"] is False, meta.get("payments"))

s, products = call("GET", "/products?in_stock=true&per_page=5")
product = products["data"][0]


def place(qty=1, key=None):
    body = {"items": [{"product_id": product["id"], "quantity": qty}], "shipping_name": "Uma User",
            "shipping_address": "1 Test Street", "shipping_city": "Athens", "shipping_postal_code": "10431"}
    key = key or uuid.uuid4().hex
    for _ in range(12):
        s, b = call("POST", "/orders", user, body, {"Idempotency-Key": key})
        if s != 429:  # checkout is rate limited (10/min/user): wait the window out
            return s, b
        time.sleep(6)
    return s, b


def stock():
    return call("GET", f"/products/{product['id']}")[1]["stock"]


# --- checkout idempotency, also when Redis forgot the key -----------------------------------------
key = "e2e-" + uuid.uuid4().hex[:20]
s1, o1 = place(key=key)
s2, o2 = place(key=key)
check("checkout: first 201, replay 200 same order", s1 == 201 and s2 == 200 and o1["id"] == o2["id"], (s1, s2))
subprocess.run(["docker", "compose", "exec", "-T", "redis", "sh", "-c",
                f'REDISCLI_AUTH="$REDIS_PASSWORD" redis-cli --scan --pattern "*idem:order*{key}*" | xargs -r env REDISCLI_AUTH="$REDIS_PASSWORD" redis-cli del'],
               cwd=ROOT, capture_output=True)
s3, o3 = place(key=key)
check("checkout: replay without Redis returns the same order (database key)", s3 == 200 and o3["id"] == o1["id"], (s3, o3.get("id")))
check("checkout: idempotency key stored on the order", sql(f"select idempotency_key from orders where id={o1['id']}") == key)

# --- concurrent payment starts: one payment, order paid ------------------------------------------
order_id = o1["id"]
with ThreadPoolExecutor(6) as pool:
    results = list(pool.map(lambda _: call("POST", f"/orders/{order_id}/payment", user), range(6)))
statuses = sorted(r[0] for r in results)
payment_ids = {r[1]["id"] for r in results if r[0] in (200, 201)}
check("payment: 6 concurrent starts -> exactly one payment", len(payment_ids) == 1 and statuses.count(201) == 1, statuses)
check("payment: exactly one row in the database", sql(f"select count(*) from payments where order_id={order_id}") == "1")
s, order = call("GET", f"/orders/{order_id}", user)
check("payment: order is paid", order["status"] == "paid", order["status"])
s, p = call("GET", f"/orders/{order_id}/payment", user)
check("payment: GET shows succeeded, no secrets", s == 200 and p["status"] == "succeeded" and "client_secret" not in p
      and "idempotency_key" not in p and "provider_customer_id" not in p and p["amount_minor"] == order["currency_total_minor"], p)
s, again = call("POST", f"/orders/{order_id}/payment", user)
check("payment: start on a paid order returns the same payment (200)", s == 200 and again["id"] == p["id"], (s, again))

# --- ownership and validation ----------------------------------------------------------------------
s, b = call("POST", f"/orders/{order_id}/payment", admin)
check("payment: someone else's order is 404", s == 404, (s, b))
s, b = call("GET", f"/orders/{order_id}/payment", admin)
check("payment: staff may view it", s == 200, s)
for path in ["/orders/0/payment", "/orders/999999999/payment", "/orders/abc/payment"]:
    s, b = call("POST", path, user)
    check(f"payment: {path} is 404", s == 404, (s, b))
s, b = call("POST", f"/orders/{order_id}/payment")
check("payment: unauthenticated is 401", s == 401, s)

# --- staff cancels a paid order: refund ------------------------------------------------------------
before = stock()
s, b = call("PATCH", f"/admin/orders/{order_id}/status", admin, {"status": "cancelled"})
check("refund: staff cancel of a paid order accepted", s == 200 and b["status"] == "cancelled", (s, b))
for _ in range(20):
    s, p = call("GET", f"/orders/{order_id}/payment", user)
    if p["status"] == "refunded":
        break
    time.sleep(0.25)
check("refund: payment refunded in the background", p["status"] == "refunded" and p["amount_refunded_minor"] == p["amount_minor"]
      and p["refund_due"] is False and p["refunded_at"], p)
check("refund: stock restored", stock() == before + 1, (before, stock()))

# --- cancelled before paying -----------------------------------------------------------------------
s, o = place()
s, b = call("POST", f"/orders/{o['id']}/cancel", user)
s, b = call("POST", f"/orders/{o['id']}/payment", user)
check("not payable: cancelled order refused (409 payments.order_not_payable)", s == 409 and b["code"] == "payments.order_not_payable", (s, b))

# --- staff marked it paid by hand ------------------------------------------------------------------
s, o = place()
call("PATCH", f"/admin/orders/{o['id']}/status", admin, {"status": "paid"})
s, b = call("POST", f"/orders/{o['id']}/payment", user)
check("not payable: manually paid order refused", s == 409 and b["code"] == "payments.order_not_payable", (s, b))

# --- a payment still processing blocks cancellation; sync settles it --------------------------------
s, o = place()
amount, cur = o["currency_total_minor"], o["currency"]
pid = sql(f"""insert into payments (order_id, user_id, provider, provider_payment_id, status, amount_minor, currency,
              currency_minor_unit, idempotency_key)
              values ({o['id']}, {o['user_id']}, 'fake', 'fake_pi_{amount}_{cur}_e2e{o['id']}', 'processing', {amount}, '{cur}',
                      {o['currency_minor_unit']}, 'pay_e2e_{uuid.uuid4().hex}') returning id""").splitlines()[0]
s, b = call("POST", f"/orders/{o['id']}/cancel", user)
check("processing: customer cannot cancel (409 payments.processing)", s == 409 and b["code"] == "payments.processing", (s, b))
s, b = call("PATCH", f"/admin/orders/{o['id']}/status", admin, {"status": "cancelled"})
check("processing: staff cannot cancel either", s == 409 and b["code"] == "payments.processing", (s, b))
s, b = call("POST", f"/admin/payments/{pid}/sync", admin)
check("processing: staff sync applies the provider state (succeeded)", s == 200 and b["status"] == "succeeded", (s, b))
s, order = call("GET", f"/orders/{o['id']}", user)
check("processing: order paid by the synced payment", order["status"] == "paid", order["status"])
s, b = call("POST", f"/admin/payments/{pid}/sync", user)
check("admin sync is forbidden to customers", s == 403, s)

# --- the database refuses a second live payment ------------------------------------------------------
dup = sql(f"""insert into payments (order_id, user_id, provider, status, amount_minor, currency, currency_minor_unit, idempotency_key)
              values ({o['id']}, {o['user_id']}, 'fake', 'pending', 1, 'EUR', 2, 'pay_e2e_{uuid.uuid4().hex}') returning id""")
check("database: second live payment for one order is refused", dup == "", dup)
bad = sql(f"update payments set status = 'succeeded', succeeded_at = NULL where id = {pid} returning id")
check("database: status/timestamp consistency enforced", bad == "", bad)

# --- webhooks ----------------------------------------------------------------------------------------
s, b = call("POST", "/payments/webhooks/stripe", body={"id": "evt_1"})
check("webhook: unconfigured provider is 404", s == 404, (s, b))
s, b = call("POST", "/payments/webhooks/fake", body={"id": "evt_1"})
check("webhook: fake provider refuses webhooks (400)", s == 400 and b["code"] == "payments.webhook_invalid", (s, b))
s, b = call("POST", "/payments/webhooks/..%2Fadmin", body={})
check("webhook: junk provider is 404", s == 404, (s, b))

# --- admin list and its validation -------------------------------------------------------------------
s, b = call("GET", "/admin/payments?status=refunded&provider=fake", admin)
check("admin list: filters work", s == 200 and b["data"] and all(p["status"] == "refunded" for p in b["data"]), s)
for q in ["status=paid", "provider=Bad%20x", "order_id=0", "amount=5", "refund_due=maybe"]:
    s, b = call("GET", f"/admin/payments?{q}", admin)
    check(f"admin list: invalid {q} -> 422", s == 422, (s, b))
s, b = call("GET", "/admin/payments", user)
check("admin list: customers forbidden", s == 403, s)

# --- payment deadline and expiry ---------------------------------------------------------------------
s, o = place()
gap = sql(f"select round(extract(epoch from payment_due_at - created_at)) from orders where id={o['id']}")
check("deadline: stamped at checkout (created + 120 min)", gap == "7200" and o["payment_due_at"], (gap, o.get("payment_due_at")))


def overdue(order_id):
    """Moves the order back in time, past its payment deadline (the CHECK wants due > created)"""
    sql(f"update orders set created_at = now() - interval '3 hours', payment_due_at = now() - interval '1 minute' where id={order_id}")
s, b = call("POST", f"/orders/{o['id']}/payment", user)
check("deadline: not yet due -> payable", s == 201, (s, b))
# A: overdue, never paid
s, a = place()
overdue(a["id"])
s, b = call("POST", f"/orders/{a['id']}/payment", user)
check("deadline: overdue order takes no new payment (409 payments.order_expired)", s == 409 and b["code"] in ("payments.order_expired", "payments.order_not_payable"), (s, b))
# B: overdue with an old open payment the provider already settled (missed webhook): paid, not cancelled
s, bo = place()
amount, cur = bo["currency_total_minor"], bo["currency"]
sql(f"""insert into payments (order_id, user_id, provider, provider_payment_id, status, amount_minor, currency, currency_minor_unit,
        idempotency_key, created_at) values ({bo['id']}, {bo['user_id']}, 'fake', 'fake_pi_{amount}_{cur}_exp{bo['id']}', 'pending',
        {amount}, '{cur}', {bo['currency_minor_unit']}, 'pay_e2e_{uuid.uuid4().hex}', now() - interval '1 hour')""")
overdue(bo["id"])
# C: overdue, but the customer opened the payment form a minute ago: spared
s, co = place()
amount, cur = co["currency_total_minor"], co["currency"]
sql(f"""insert into payments (order_id, user_id, provider, status, amount_minor, currency, currency_minor_unit, idempotency_key)
        values ({co['id']}, {co['user_id']}, 'fake', 'pending', {amount}, '{cur}', {co['currency_minor_unit']}, 'pay_e2e_{uuid.uuid4().hex}')""")
overdue(co["id"])
before = stock()
print("... waiting for the reconciler's expiry sweep (up to 75 s)")
for _ in range(75):
    if call("GET", f"/orders/{a['id']}", user)[1]["status"] != "pending":
        break
    time.sleep(1)
time.sleep(2)
check("expiry: overdue unpaid order cancelled by the sweep", call("GET", f"/orders/{a['id']}", user)[1]["status"] == "cancelled")
check("expiry: its stock released", stock() == before + 1, (before, stock()))
check("expiry: overdue order whose payment had gone through is paid, not cancelled",
      call("GET", f"/orders/{bo['id']}", user)[1]["status"] == "paid", call("GET", f"/orders/{bo['id']}", user)[1]["status"])
check("expiry: overdue order with a payment opened minutes ago is spared",
      call("GET", f"/orders/{co['id']}", user)[1]["status"] == "pending")
# Leave nothing behind for the next run: cancel the leftovers (restores their stock)
s, b = call("POST", f"/orders/{co['id']}/cancel", user)
check("void: order with a never-created payment cancels", s == 200 and b["status"] == "cancelled", (s, b))
for _ in range(20):
    s, p = call("GET", f"/orders/{co['id']}/payment", user)
    if p["status"] != "pending":
        break
    time.sleep(0.25)
check("void: its payment is voided locally, never charged or refunded", p["status"] == "failed" and p["failure_code"] == "order_closed" and p["amount_refunded_minor"] == 0
      and p["succeeded_at"] is None and p["provider_payment_id"] is None, p)

# --- checkout idempotency survives a dropped request (no stuck Redis claim) ---------------------------
key = "e2e-" + uuid.uuid4().hex[:20]
with ThreadPoolExecutor(4) as pool:
    results = list(pool.map(lambda _: place(key=key), range(4)))
ids = {r[1].get("id") for r in results}
check("checkout: 4 concurrent identical checkouts -> one order, no 409", len(ids) == 1 and all(r[0] in (200, 201) for r in results)
      and [r[0] for r in results].count(201) == 1, [r[0] for r in results])
call("POST", f"/orders/{ids.pop()}/cancel", user)

print("\n" + ("ALL PASSED" if not failures else f"{len(failures)} FAILED: {failures}"))
sys.exit(1 if failures else 0)
