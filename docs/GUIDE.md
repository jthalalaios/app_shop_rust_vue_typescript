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
├── scripts/realtime_test.mjs  end-to-end WebSocket / chat / support / currency checks (Node 22)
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
node scripts/realtime_test.mjs                         # WebSockets, chat, support, currencies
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
| `chat.post`: write in the community chat | ✓ | ✓ | ✓ |
| `support.create`: open a support conversation about an own order | ✓ | ✓ | ✓ |
| `support.manage`: support queue, accept and answer conversations | | ✓ | ✓ |
| `chat.moderate`: mute and unmute in the community chat | | ✓ | ✓ |
| `currencies.manage`: offer or withdraw currencies, refresh rates | | | ✓ |

Admins cannot change their own role or disable themselves. Disabling a user revokes all of their
tokens immediately.

Moderation rules: operators can mute customers only. Admins can mute everyone except other
admins. Nobody can mute themselves.

## REST API (`/api/v1`)

All bodies are JSON. Authenticate with `Authorization: Bearer <token>`. Send
`Accept-Language: en` or `el`, and the API answers in that language. Every error has the same
shape: `{"message", "code", "errors"?: {"field": ["..."]}, "retry_after"?, "request_id"?}`.
`message` is translated and ready to show. `code` is stable (`validation.failed`,
`products.stale`, `chat.cooldown`, ...). `request_id` is included on 5xx responses only, so a
user can quote it to support. Statuses: 422 validation, 401, 403, 404, 409 conflict, 429 (with
`Retry-After`), 502 upstream provider, and 503 when the database is busy (after automatic
retries, with `Retry-After`). Lists are paginated as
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
| `GET /meta` (base currency, locales, whether Google sign-in is on), `GET /currencies` | public |
| `PATCH /auth/preferences` (`locale`, `currency`) | signed in |
| `GET /auth/google/redirect`, `GET /auth/google/callback`, `POST /auth/google/exchange` | guest (browser redirects) |
| `POST /auth/google/link`, `DELETE /auth/google` | signed in |
| `POST /realtime/ticket`, then `GET /ws?ticket=&lang=` (WebSocket) | signed in |
| `GET /chat/messages?before=&limit=` | signed in |
| `GET POST /chat/mutes`, `DELETE /chat/mutes/{user_id}` | `chat.moderate` |
| `GET POST /support/conversations`, `GET /support/conversations/{id}`, `POST .../{id}/close` | signed in (own conversations; staff see all) |
| `POST /support/conversations/{id}/accept` | `support.manage` |
| `GET /admin/currencies`, `POST /admin/currencies/refresh`, `PATCH /admin/currencies/{code}` | `currencies.manage` |

`GET /api/health` (liveness) and `GET /api/ready` (PostgreSQL + Redis) are probe endpoints.

Order lifecycle: `pending → paid → shipped → delivered`. An order can be cancelled while it is
`pending` (by its customer or by staff) or `paid` (by staff only). Cancelling restores the stock.
Payments are **not integrated**: orders start as `pending` (pay on delivery / manual
confirmation) and staff mark them `paid`.

## Languages (English, Greek)

- **SPA**: `vue3-frontend/src/i18n/`. `en.ts` is the source catalog. `el.ts` is typed against
  it, so a missing or misspelled key fails `npm run typecheck`, in templates too. Plurals use
  `Intl.PluralRules`, and dates, numbers and money use `Intl` with the selected language. The
  choice is saved in the browser and, when signed in, on the account (`users.locale`).
- **API**: `rust-api/lang/{en,el}.json` are compiled into the binary, and a test checks that both
  have the same keys and placeholders. A middleware reads `Accept-Language` for each request.
  WebSocket messages use the `?lang=` given at connect time.

## Multi-currency

- Prices are stored in the base currency, **EUR**, as integer cents. The `currencies` table holds
  each currency's ISO 4217 decimals and its rate against EUR as an exact `NUMERIC`. The
  `exchange_rates` table keeps the history of rates.
- Rates come from exchangerate-api.com (`EXCHANGE_RATE_API_KEY` in `.env`, free plan). One
  replica, elected through a Redis lock, refreshes them every `EXCHANGE_RATE_REFRESH_MINUTES`.
  Admins can also refresh from the back office.
- A currency is offered only while it is active and its rate is younger than
  `EXCHANGE_RATE_MAX_AGE_HOURS`. Customers are never charged at a stale rate: the currency
  disappears until the next successful refresh. Without an API key, only EUR is offered.
- Conversions are computed in PostgreSQL as `round(cents × rate × 10^(decimals − 2))`, per unit
  price, then multiplied by quantity. The SPA repeats exactly the same computation with BigInt,
  so the price shown is the price charged. At checkout the order snapshots the currency, the
  rate, the decimals and every converted amount. Base-currency totals are kept for accounting.

## Google sign-in

1. Google Cloud console → *APIs & Services* → *Credentials* → *Create OAuth client ID* → type
   *Web application*. Add the authorised redirect URI `<APP_URL>/api/v1/auth/google/callback`,
   for example `http://localhost:8080/api/v1/auth/google/callback`.
2. Put the client ID and secret into `.env` as `GOOGLE_CLIENT_ID` and `GOOGLE_CLIENT_SECRET`
   (Kubernetes: the `app-secrets` Secret). Then run `docker compose up -d api`.

The flow is the authorization code flow with PKCE, a `state` value bound to an HttpOnly cookie,
and a nonce. The API redirects back to `/auth/callback#code=…`, and the SPA trades that
one-time code (valid 60 s) for a normal session. The token never appears in a URL.

A Google login whose email matches an existing password account is **refused**, not merged.
Merging would let someone pre-register a victim's email and take over the account. Users link
Google from *My account* while signed in instead. Accounts created through Google can set a
password later, and unlinking Google requires that a password exists.

## Live chat and order support (WebSockets)

- **Connect**: `POST /realtime/ticket` returns a single-use ticket valid for 30 s. Open
  `wss://<host>/api/v1/ws?ticket=…&lang=el`. The server checks the Origin, pings every 25 s and
  closes connections idle for 70 s.
- **Client frames**: `chat.send {body}`, `support.send {conversation_id, body}`,
  `support.join/leave {conversation_id}`, `ping`. Each carries a `ref`, and the server answers
  `ack {ref, data}` or `error {ref, status, error: {message, code, retry_after?}}`, so the SPA
  shows the reason.
- **Server events**: `hello`, `chat.message`, `chat.muted`, `chat.unmuted`, `support.requested`
  (staff only), `support.accepted`, `support.message`, `support.closed`, `session.revoked`,
  `session.changed`, `system.resync`.
- **Close codes**: 4001 means the session ended (sign out, password change, account disabled).
  4002 means the role changed (reconnect to get the new permissions). 1013 means the client was
  too slow (reconnect).
- **Scaling**: each replica keeps its sockets in memory, and events cross replicas through Redis
  pub/sub (`shop:ws:*`). A slow client is disconnected rather than buffered without limit.
- **Community chat**: each user may post one message per `CHAT_COOLDOWN_SECONDS` (default 10),
  enforced with Redis `SET NX EX` across all replicas and tabs. Muted users get a live notice and
  cannot post. Mutes can be timed or permanent.
- **Support**: a customer opens a conversation about one of their own orders. An order has at
  most one open conversation, enforced by a unique index. Every online operator sees it in the
  queue and gets a toast and an optional desktop notification. Accepting is a single conditional
  `UPDATE`, so when two operators click at once exactly one wins and the other gets a 409. Only
  the customer and the accepting operator can write. The customer, that operator or an admin can
  close the conversation.

## Reliability: locks, retries and errors

- Every transaction starts with `lock_timeout = 3s` and `statement_timeout = 10s`, so a request
  never waits on a lock forever.
- Checkout and status changes lock product rows `FOR UPDATE` in ascending id order (no
  deadlocks), re-check stock under the lock, and run in one transaction. Deadlocks,
  serialization failures and lock timeouts are retried 3 times with backoff. If they still fail,
  the API answers 503 with `Retry-After`. Database constraints (`stock >= 0`) are the last line
  of defence.
- Products carry a `version` that every write bumps. An admin form saved from an outdated
  version gets `409 products.stale` and reloads instead of overwriting newer data, such as stock
  sold in the meantime.
- In the SPA, every API call goes through one client that turns failures into an `ApiError`
  with the translated message, and every view catches its errors and shows them. A global
  handler catches anything that slipped through.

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
│   └── controllers/          storefront, auth, oauth, orders, chat, support, realtime,
│                             currencies, meta, admin/*
├── policies/                 Role → Permission matrix, order ownership
├── models/                   User, Category, Product, Order, Currency, Chat, Support
├── services/                 auth tokens, passwords, cache, rate limiter, order placement,
│                             exchange rates, google (OAuth), chat, support, realtime/ (hub)
├── support/                  errors, i18n, db (transactions + retries), validation, pagination
└── database/seeders.rs       demo data, bulk users
rust-api/migrations/          SQL migrations (sqlx)
rust-api/lang/                en.json, el.json: API messages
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
