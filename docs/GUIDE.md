# Shop: Rust API + Vue 3

An online shop for a large catalog and 100k+ users. The REST API is written in **Rust** (axum + sqlx),
organised like a Laravel application. The storefront and back office are a **Vue 3** SPA.
PostgreSQL is the source of truth and Redis holds the cache, cached token identities and rate limits.

```
.
├── rust-api/            REST API ("Laravel in Rust": see layout below)
├── vue3-frontend/       Vue 3 + TypeScript SPA: storefront + role-aware back office
├── configuration/nginx/ dev gateway: /api → api, / → Vite dev server
├── deploy/docker/       production images (api: distroless ~52 MB, frontend: unprivileged nginx)
├── deploy/k8s/          Kubernetes (Kustomize, Gateway API, HPA, NetworkPolicies): see its README
├── scripts/smoke_test.py  end-to-end API checks (stdlib Python)
└── docker-compose.yml   local development stack
```

## Quick start (Docker)

```bash
cp .env.example .env          # then set DB_PASSWORD, REDIS_PASSWORD, SEED_DEMO_PASSWORD
docker compose up -d --build  # api migrates on boot; the one-shot "seed" service adds demo data
open http://localhost:8080
```

| Account | Role | Password |
|---|---|---|
| `admin@shop.test` | admin | `SEED_DEMO_PASSWORD` from `.env` |
| `operator@shop.test` | operator | 〃 |
| `user@shop.test` | user | 〃 |

```bash
docker compose run --rm seed users:bulk-seed 100000   # 100k users for load tests (idempotent)
python3 scripts/smoke_test.py                          # end-to-end API checks against :8080
docker compose watch                                   # rebuild the api on Rust source changes
```

Ports (loopback only): 8080 gateway, 5173 Vite, 5438 PostgreSQL, 6379 Redis. The frontend runs
the Vite dev server with hot reload. The production frontend image is in `deploy/docker/`.

## Roles and permissions

Permissions are checked by the API on every route group. The SPA reads the same permission list
from `GET /auth/me` and uses it to hide links and buttons (`v-can`) and to guard routes. The
SPA checks are for convenience only. The API's checks are what protect the data.

| Permission | user | operator | admin |
|---|:-:|:-:|:-:|
| `orders.create`: place orders | ✓ | ✓ | ✓ |
| `orders.view_own`: own order history, cancel own pending orders | ✓ | ✓ | ✓ |
| `catalog.manage`: products and categories CRUD | | ✓ | ✓ |
| `orders.view_all`: every order | | ✓ | ✓ |
| `orders.update_status`: paid → shipped → delivered / cancel | | ✓ | ✓ |
| `dashboard.view`: sales dashboard | | ✓ | ✓ |
| `users.view`: user list and search | | | ✓ |
| `users.manage`: change roles, disable accounts | | | ✓ |

Admins cannot change their own role or disable themselves. Disabling a user revokes all of their
tokens immediately.

## REST API (`/api/v1`)

All bodies are JSON. Authenticate with `Authorization: Bearer <token>`. Errors use Laravel's
shape: `{"message": "...", "errors": {"field": ["..."]}}`, with 422 for validation, 401, 403,
404 and 429 (with `Retry-After`). Lists are paginated as
`{data, meta: {current_page, per_page, total, last_page, from, to}}` (`?page=&per_page=`, max 100).

| Method & path | Access |
|---|---|
| `POST /auth/register`, `POST /auth/login` | guest (strict rate limits) |
| `GET /categories`, `GET /products`, `GET /products/{id}` | public, cached. `/products` accepts `search`, `category_id`, `min_price`, `max_price`, `in_stock`, `sort` |
| `GET /auth/me`, `GET /auth/profile`, `PUT /auth/password` | signed in |
| `POST /auth/logout`, `POST /auth/logout-all` | signed in |
| `GET /orders`, `POST /orders` (supports `Idempotency-Key`), `GET /orders/{id}`, `POST /orders/{id}/cancel` | `orders.view_own` / `orders.create` |
| `GET POST /admin/products`, `GET PUT DELETE /admin/products/{id}` | `catalog.manage` |
| `GET POST /admin/categories`, `PUT DELETE /admin/categories/{id}` | `catalog.manage` |
| `GET /admin/orders`, `GET /admin/orders/{id}` | `orders.view_all` |
| `PATCH /admin/orders/{id}/status` | `orders.update_status` |
| `GET /admin/dashboard` | `dashboard.view` |
| `GET /admin/users`, `PATCH /admin/users/{id}` | `users.view` / `users.manage` |

`GET /api/health` (liveness) and `GET /api/ready` (PostgreSQL + Redis) are probe endpoints.

Order lifecycle: `pending → paid → shipped → delivered`. An order can be cancelled while it is
`pending` (by its customer or by staff) or `paid` (by staff only). Cancelling restores the stock.
Payments are **not integrated**: orders start as `pending` (pay on delivery / manual
confirmation) and staff mark them `paid`.

## Backend layout ("Laravel in Rust")

```
rust-api/src/
├── main.rs                   artisan-like CLI: serve | migrate | db:seed | users:bulk-seed N
│                             | users:create-admin <email> <name> | healthcheck
├── config.rs                 typed env config (validated at boot)
├── bootstrap/                DB / Redis connections, router + middleware stack, graceful shutdown
├── routes/api.rs             every route, grouped by middleware (auth, can:permission)
├── http/
│   ├── middleware/           authenticate, require_permission, client IP + global throttle
│   ├── requests/             FormRequest-style validated input (unknown fields rejected)
│   ├── resources/            API resources (the JSON the client sees)
│   └── controllers/          storefront, auth, orders, admin/*
├── policies/                 Role → Permission matrix, order ownership
├── models/                   User, Category, Product, Order (+ status state machine)
├── services/                 auth tokens, passwords, cache, rate limiter, order placement
├── support/                  errors, validation, pagination, slugs
└── database/seeders.rs       demo data, bulk users
rust-api/migrations/          SQL migrations (sqlx)
```

## Security

- **Tokens**: `shop_` + 256 random bits, given to the client once. Only the SHA-256 hash is
  stored. Tokens expire (24h by default) and each user can hold at most 10. These take effect
  immediately because the identity cached in Redis is purged together with the token: logging
  out, changing the password (which signs out the other sessions), disabling an account (which
  revokes all of its tokens) and changing a role.
- **Passwords**: Argon2id on a bounded blocking pool. Unknown e-mails are hashed against a dummy
  hash, so response times don't reveal which accounts exist.
- **Rate limits** (Redis): 300 req/min per IP overall. Login is limited per IP, per IP + account
  and per account, and fails closed if Redis is down. The edge nginx / Envoy adds its own limits.
- **Input**: every request is validated and unknown fields are rejected. Search uses
  parameterised, LIKE-escaped queries. Bodies are capped at 64 KB and requests time out.
- **Orders**: totals are computed on the server from locked product rows, so the client never
  sends prices. Stock is decremented in the same transaction (`FOR UPDATE`, in a consistent lock
  order), and an idempotency key prevents double submits.
- **Headers**: CSP, `X-Content-Type-Options`, `X-Frame-Options`/`frame-ancestors`,
  `Referrer-Policy`, and `no-store` on API responses. CORS is off by default (same origin).
- **SPA**: tokens go to sessionStorage by default (localStorage only with "remember me"). The
  strict CSP blocks injected scripts, and post-login redirects are restricted to app paths.
- **Containers**: non-root, read-only root filesystem, all capabilities dropped. The api image is
  distroless (no shell).

## Scaling to 100k users

- Catalog pages, product details and categories are cached in Redis. Any catalog write bumps a
  version key, which invalidates every cached page at once.
- Partial indexes match each catalog sort order, and trigram indexes back product and user
  search. The users table is indexed for login by lower-cased e-mail.
- The API is stateless, so it scales horizontally (Kubernetes HPA 2→10 pods). See
  [deploy/k8s/README.md](../deploy/k8s/README.md) for capacity notes.

## Development without Docker

```bash
cd rust-api && cargo run -- serve        # needs DB_* / REDIS_* env (see .env.example)
cd vue3-frontend && npm install && npm run dev
cargo clippy -- -D warnings && cargo test
npm run build                             # vue-tsc type check + production bundle
```
