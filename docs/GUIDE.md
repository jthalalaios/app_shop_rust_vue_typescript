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

Ports (loopback only): 8080 gateway, 5173 Vite, 5438 PostgreSQL, 6379 Redis, 8025 Mailpit (every
email the app sends in development, such as verification links). The frontend runs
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
| `POST /auth/register` (optional `currency`, defaults to EUR; 201 `{message, email, verification_required, resend_cooldown}`, no token), `POST /auth/login` (403 `auth.email_unverified` until verified) | guest (strict rate limits) |
| `POST /auth/email/verify` `{token}` (single use, does not sign in), `POST /auth/email/resend` `{email}` (always 202) | guest (rate limited) |
| `GET /categories`, `GET /products`, `GET /products/{id}` | public, cached. `/products` accepts `search`, `category_id`, `min_price`, `max_price`, `in_stock`, `sort` |
| `GET /auth/me`, `GET /auth/profile`, `PUT /auth/password` | signed in |
| `POST /auth/logout`, `POST /auth/logout-all` | signed in |
| `GET /orders`, `POST /orders` (supports `Idempotency-Key`; optional `currency` and `expected_rate`, 409 `currency.rate_changed` if the rate moved), `GET /orders/{id}`, `POST /orders/{id}/cancel` | `orders.view_own` / `orders.create` |
| `POST /orders/{id}/payment` (start or resume paying; 201 new / 200 existing, with `client_secret` while the customer has to act), `GET /orders/{id}/payment` (latest payment) | `orders.create` (own orders) / owner or staff |
| `POST /payments/webhooks/{provider}` (signed by the provider; only the configured provider exists) | public, signature-authenticated |
| `GET /admin/payments` (`status`, `provider`, `order_id`, `user_id`, `refund_due`) | `orders.view_all` |
| `POST /admin/payments/{id}/sync` (read from the provider now, settle refunds / cancellations) | `orders.update_status` |
| `GET POST /admin/products`, `GET PUT DELETE /admin/products/{id}` | `catalog.manage` |
| `GET POST /admin/categories`, `PUT DELETE /admin/categories/{id}` | `catalog.manage` |
| `GET /admin/orders`, `GET /admin/orders/{id}` | `orders.view_all` |
| `PATCH /admin/orders/{id}/status` | `orders.update_status` |
| `GET /admin/dashboard` | `dashboard.view` |
| `GET /admin/users`, `PATCH /admin/users/{id}` | `users.view` / `users.manage` |
| `GET /meta` (base currency, locales, whether Google sign-in is on, payment provider and its publishable key), `GET /currencies` | public |
| `PATCH /auth/preferences` (`locale`, `currency`) | signed in |
| `GET /auth/google/redirect`, `GET /auth/google/callback`, `POST /auth/google/exchange` | guest (browser redirects) |
| `POST /auth/google/link`, `DELETE /auth/google` | signed in |
| `POST /realtime/ticket`, then `GET /ws?ticket=&lang=` (WebSocket) | signed in |
| `GET /chat/messages?before=&limit=` | signed in |
| `GET /chat/presence` (who is online: `administrators`, `operators`, `members`, `total`, `members_truncated`; names and roles only) | signed in |
| `GET POST /chat/mutes`, `DELETE /chat/mutes/{user_id}` | `chat.moderate` |
| `GET POST /support/conversations`, `GET /support/conversations/{id}`, `POST .../{id}/close` | signed in (own conversations; staff see all) |
| `POST /support/conversations/{id}/accept` | `support.manage` |
| `GET /admin/currencies`, `GET /admin/currencies/sync` (rate job state), `POST /admin/currencies/refresh`, `PATCH /admin/currencies/{code}` | `currencies.manage` |

`GET /api/health` (liveness) and `GET /api/ready` (PostgreSQL + Redis) are probe endpoints.

Order lifecycle: `pending → paid → shipped → delivered`. An order can be cancelled while it is
`pending` (by its customer or by staff) or `paid` (by staff only). Cancelling restores the stock,
and refunds the order's payment if it was paid online. An order becomes `paid` when its online
payment succeeds, or when staff mark it paid (manual payment). While a payment is `processing`
(the bank has not answered), the order cannot be cancelled or marked paid: `409 payments.processing`.
Every status change, whoever makes it, reaches the customer's open pages as an `order.updated`
WebSocket event.

## Online payments

Payments go through a pluggable provider, chosen with `PAYMENT_PROVIDER`:

| Provider | What it does |
|---|---|
| `stripe` | Stripe PaymentIntents with automatic payment methods (cards, 3-D Secure, wallets). Card data stays in Stripe's iframes (Stripe.js Payment Element). |
| `fake` | Every payment succeeds at once and no money moves. For development and demos; refused in production. Docker Compose uses it by default. |
| `none` | Online payment is off. Orders stay `pending` until staff mark them paid. |

Flow: the customer places an order, then **Pay** on the order page calls
`POST /orders/{id}/payment`. The API opens one payment for the order's exact total (in its
checkout currency) and returns Stripe's `client_secret`. The browser confirms the payment with
Stripe. Stripe's webhook, the browser coming back, or the reconciler then read the result from
Stripe, and the order becomes `paid` in the same transaction as the payment becomes `succeeded`.
The SPA gets a `payment.updated` WebSocket event and refreshes. With Stripe, checkout lands on
the order page with the payment form already open.

**Payment deadline.** With online payment on, an order reserves its stock only until its
`payment_due_at`, stamped at checkout `ORDER_PAYMENT_TIMEOUT_MINUTES` (default 120) after it was
placed, and shown on the order page and in the checkout note. Once a minute the reconciler
cancels pending orders past their deadline and puts their stock back on sale; the customer sees
it live (`order.updated`). It is careful about money:

- an order whose payment is `processing`, or was opened less than 15 minutes ago (the customer
  is on the card form or in 3-D Secure), is left alone;
- an open payment is first read back from the provider, so one that succeeded without a webhook
  pays its order instead of being voided;
- the cancellation re-checks all of this under the order lock (`orders::Actor::System`), so a
  payment landing at the same moment always wins, and is refunded if it lands after.

Past the deadline the API opens no new payment (`409 payments.order_expired`). Orders placed
while payment was collected on delivery (`payment_due_at` NULL) are never auto-cancelled, and
changing the setting later never moves an existing order's deadline. `0` turns it off.

Tables: `payments` (the ledger: one row per attempt, statuses `pending`, `requires_action`,
`processing`, `succeeded`, `failed`, `cancelled`, `refunded`), `payment_events` (every verified
webhook with its redelivery count, kept 90 days), and `users.stripe_customer_id` (the account's
Stripe Customer, created at its first payment).

Guarantees:

- **No double charge.** At most one live payment per order (a unique index in PostgreSQL), the
  order row is locked while a payment opens, and every Stripe write carries an idempotency key
  derived from the payment. Repeating `POST /orders/{id}/payment` (double click, second tab,
  retry after a timeout) returns the same payment.
- **The provider is the source of truth.** A webhook only says that something changed. The API
  reads the PaymentIntent from Stripe and applies it under the order and payment locks, moving
  the payment only forward. Late, duplicated or out-of-order events are harmless, and a forged
  event cannot mark anything paid. Webhooks are verified (HMAC-SHA256 signature, constant-time
  comparison, 5-minute replay window), and test-mode events never touch a live shop.
- **Money that cannot pay its order goes back.** A payment that succeeds for an order that was
  cancelled or paid another way meanwhile, or for a different amount, is flagged `refund_due`
  and refunded. Open payments of orders that can no longer be paid are cancelled at Stripe.
- **Nothing is left behind.** A reconciler (one replica per minute) retries owed refunds and
  cancellations, re-reads payments no webhook confirmed within 10 minutes, and finishes payments
  whose creation timed out.
- **Nothing is created just to be cancelled.** A payment whose creation at the provider failed
  and whose order closed meanwhile is voided locally (`failed`, code `order_closed`) instead of
  being created at the provider first: with an instant provider that would have charged and then
  refunded the customer.
- No HTTP call to Stripe is ever made while a database lock is held.

Stripe setup (test mode):

1. Dashboard → Developers → API keys: put `sk_test_...` in `STRIPE_SECRET_KEY` and
   `pk_test_...` in `STRIPE_PUBLISHABLE_KEY`, and set `PAYMENT_PROVIDER=stripe`.
2. Webhooks: locally run
   `stripe listen --forward-to localhost:8080/api/v1/payments/webhooks/stripe` and put the
   `whsec_...` it prints in `STRIPE_WEBHOOK_SECRET`. In production, add the endpoint
   `<APP_URL>/api/v1/payments/webhooks/stripe` with the events `payment_intent.*` and
   `charge.refunded`.
3. `docker compose up -d api`, then pay an order with the card `4242 4242 4242 4242`.

The API refuses to start with test keys in production or live keys in development, and the
production CSP (`deploy/docker/frontend-nginx.conf`) allows Stripe.js.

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
- Offered: the world's ten most traded currencies (BIS Triennial Survey), in this order: EUR
  (base), USD, JPY, GBP, CNY, AUD, CAD, CHF, HKD, SGD (`currencies.sort_order`). Currencies
  dropped from earlier versions are deleted, or only switched off when an order used them, so old
  orders still render. The SPA shows currency names in the selected language (`Intl.DisplayNames`).
- **One consistent snapshot**: every rate comes from a single `GET <URL>/<KEY>/latest/EUR`, so all
  currencies are priced from the same moment and a price in any currency is exactly
  `EUR price × rate`. The books stay in EUR: each order keeps its EUR total next to the charged
  amount and the locked rate.
- **Circuit breaker**: a new rate more than 25% away from the stored, still-fresh rate is held
  back. It is logged and reported to the admin refresh as `held_back`, and the previous rate stays.
  If the move is real and lasts, the old rate goes stale, the currency is withdrawn, and the next
  refresh accepts the new level automatically.
- Rates come from exchangerate-api.com (`EXCHANGE_RATE_API_KEY` in `.env`, free plan). A
  background job fetches them every `EXCHANGE_RATE_REFRESH_MINUTES` (default 60):
  - **Schedule and lock in one row.** The single row of `exchange_rate_sync` holds
    `next_attempt_at`. Every replica checks it every 15 seconds, and the one whose
    `UPDATE … WHERE next_attempt_at <= now()` succeeds runs the fetch. That update also takes a
    5-minute lease, so a replica that dies mid-fetch is replaced. Restarts and deploys keep the
    schedule, and nothing fetches twice.
  - **Success.** The job writes the rates to `currencies` (`rate`, `rate_updated_at`) and rewrites
    the Redis key `shop:currencies:available`, the list served by `GET /currencies`. It
    broadcasts `currencies.updated` over the WebSocket, so open pages re-price at once. The next
    fetch is one interval later.
  - **Failure.** Network errors, provider errors and unusable answers count as failures. The job
    retries after **1 minute, 1 hour, 2 hours, then 1 day**, and daily after that. Meanwhile
    nothing is overwritten: the previous rates stay in use. The first success resets the ladder.
  - The back office (Currencies) shows the job's state: last success, next attempt, failures in
    a row and the last error (`GET /admin/currencies/sync`). It can also fetch at once; a manual
    success resets the schedule as well.
- A currency is offered only while it is active and its rate is younger than
  `EXCHANGE_RATE_MAX_AGE_HOURS`. Customers are never charged at a stale rate: the currency
  disappears until the next successful refresh. Without an API key, only EUR is offered.
- Conversions are computed in PostgreSQL as
  `round(minor × rate × 10^(decimals − base decimals))`, per unit price, then multiplied by
  quantity. Each currency keeps its own number of decimals (ISO 4217): 2 for EUR and USD, 0 for
  JPY. The SPA repeats exactly the same computation with BigInt, so the price shown is the price
  charged. At checkout the order snapshots the currency, the rate, the decimals and every
  converted amount. Base-currency totals are kept for accounting.
- **The price seen is the price charged.** The checkout sends the rate it displayed
  (`expected_rate`). If an hourly refresh changed it in between, the API refuses with
  409 `currency.rate_changed`. The page then reloads the rates and asks the customer to confirm
  the new total, so nothing is charged at a rate the customer did not see.
- Rates are shown with the precision they need: 4 decimals from 1 upwards (`1 EUR = 1.0825 USD`),
  more below 1 (`1 JPY = 0.005747 EUR`), next to every converted price.

## Google sign-in

1. Google Cloud console → *APIs & Services* → *Credentials* → *Create OAuth client ID* → type
   *Web application*. Add the authorised redirect URI `<APP_URL>/api/v1/auth/google/callback`,
   for example `http://localhost:8080/api/v1/auth/google/callback`.
2. Put the client ID and secret into `.env` as `GOOGLE_CLIENT_ID` and `GOOGLE_CLIENT_SECRET`
   (Kubernetes: the `app-secrets` Secret). Then run `docker compose up -d api`.

The flow is the authorization code flow with PKCE, a `state` value bound to an HttpOnly cookie,
and a nonce. The API redirects back to `/auth/callback#code=…`, and the SPA trades that
one-time code (valid 60 s) for a normal session. The token never appears in a URL.

A Google login whose email matches an existing *verified* password account is **refused**, not
merged. Users link Google from *My account* while signed in instead. If the password account was
never verified, nobody ever proved they own the address, and Google just did. So the Google user
takes the account over and the unproven password is deleted. Someone who pre-registers a victim's
email therefore keeps no way in. Google sign-in marks the address verified. Accounts created
through Google can set a password later, and unlinking Google requires that a password exists.

## Email verification and outgoing email

- **Registration** creates the account, a verification token and the email in one transaction,
  and returns `201` without a session. The SPA shows *Check your inbox* with a resend button
  (60 s cooldown).
- **The link** is `<APP_URL>/verify-email?token=…`. Only the token's SHA-256 is stored, pinned
  to the address it was sent to, and it expires after `EMAIL_VERIFICATION_TTL_MINUTES` (24 h).
  The page takes the token out of the address bar and verifies on a button click, because mail
  security scanners open links on their own. Verifying consumes the token (single use), does not
  sign in, and sends the user to the sign-in page with the address filled in.
- **Sign-in**: a correct password on an unverified address is refused with
  `403 auth.email_unverified` (localised). The check runs after the password, so it tells an
  attacker nothing. The SPA shows a warning notification and an inline panel with a resend
  button.
- **Resend** always answers `202` with the same message, whether the address exists, is verified
  or not (no account enumeration). It is limited per IP (10/h), per address (5/h) and by a 60 s
  cooldown (`429 auth.verification.wait`).
- **Housekeeping** (hourly, one replica): registrations never verified are deleted after 7 days,
  so nobody can hold an address they do not own. Expired tokens and delivered emails older than
  30 days go too.
- Existing users, seeded users and Google users count as verified. Migration
  `20261205000005` grandfathers everyone who exists when it runs.

**Delivery.** Emails go through a transactional outbox (`outbound_emails`). Every replica runs a
worker that claims due rows with `FOR UPDATE SKIP LOCKED` and a 5-minute lease, then sends
outside any transaction over SMTP (lettre, rustls). Failures back off from 30 s doubling up to
1 h, for 8 attempts. A permanent rejection (5xx) gives up at once, except authentication errors,
which are a configuration problem and keep retrying. An SMTP outage therefore never fails a
registration: the email waits and goes out when the server answers. Bodies are deleted once an
email is delivered or abandoned, because they contain the link. At startup the API logs whether
the SMTP server is reachable and accepts the login.

**Fallback to Mailpit (development).** With `MAIL_FALLBACK_HOST` set (Compose sets `mailpit`),
an email the provider does not take is delivered to that catcher at once, whatever the reason:
a wrong Gmail App Password, a network error, a rejected recipient. It shows up at
<http://localhost:8025>. The row counts as sent, and its `last_error` keeps the provider's
answer (`delivered to the fallback mailpit:1025; provider error: [535] …`). The API logs a
warning with the same details. A message that cannot even be built (an invalid address) is not
sent to the fallback. If the catcher is down too, the email retries on the normal schedule. The
API refuses to start with a fallback when `APP_ENV=production`, where it would divert customers'
emails to a place they never see.

**Templates** (`rust-api/src/services/mail/template.rs`): a responsive, table-based layout that
renders the same in Gmail, Outlook and Apple Mail, plus a plain-text part. The theme comes from
`APP_NAME` and `MAIL_BRAND_COLOR`. The text colour on the accent is chosen for WCAG contrast, and
the tints are derived from the accent, so any brand colour stays readable. Dark mode follows
`prefers-color-scheme`. All text comes from the `mail.*` keys of `lang/{en,el}.json` in the
user's language, and every dynamic value is HTML-escaped.

**Gmail as the SMTP provider**

1. Turn on 2-Step Verification for the Google account, then create an App Password at
   <https://myaccount.google.com/apppasswords>.
2. In `.env`, set `MAIL_HOST=smtp.gmail.com`, `MAIL_USERNAME=you@gmail.com` and
   `MAIL_PASSWORD=<the 16 letters>` (the spaces Google shows are fine). Port 587 with STARTTLS is
   the default. For implicit TLS, use `MAIL_PORT=465` with `MAIL_ENCRYPTION=tls`.
3. `MAIL_FROM_ADDRESS` must be that account or an alias verified in Gmail. It defaults to
   `MAIL_USERNAME`.
4. Run `docker compose up -d api`. The log should show `SMTP server reachable`.

Gmail sends to about 500 recipients a day from a free account (2,000 with Workspace). For more,
use a transactional provider (SES, Postmark, Mailgun): only the `MAIL_*` values change.

## Live chat and order support (WebSockets)

- **Connect**: `POST /realtime/ticket` returns a single-use ticket valid for 30 s. Open
  `wss://<host>/api/v1/ws?ticket=…&lang=el`. The server checks the Origin, pings every 25 s and
  closes connections idle for 70 s.
- **Client frames**: `chat.send {body}`, `support.send {conversation_id, body}`,
  `support.join/leave {conversation_id}`, `ping`. Each carries a `ref`, and the server answers
  `ack {ref, data}` or `error {ref, status, error: {message, code, retry_after?}}`, so the SPA
  shows the reason.
- **Server events**: `hello`, `chat.message`, `chat.muted`, `chat.unmuted`, `presence.joined
  {id, name, role}`, `presence.left {id}`, `support.requested` (staff only), `support.accepted`,
  `support.message`, `support.closed`, `order.updated {order_id, status}`, `payment.updated`,
  `currencies.updated`, `session.revoked`, `session.changed`, `system.resync`.
- **Close codes**: 4001 means the session ended (sign out, password change, account disabled).
  4002 means the role changed (reconnect to get the new permissions). 1013 means the client was
  too slow (reconnect).
- **Scaling**: each replica keeps its sockets in memory, and events cross replicas through Redis
  pub/sub (`shop:ws:*`). A slow client is disconnected rather than buffered without limit.
- **Community chat**: each user may post one message per `CHAT_COOLDOWN_SECONDS` (default 10),
  enforced with Redis `SET NX EX` across all replicas and tabs. Muted users get a live notice and
  cannot post. Mutes can be timed or permanent.
- **Who is online**: the chat page lists everyone signed in with the app open, grouped into
  Administrators, Operators and Members, with live joins and leaves. Only names and roles are
  shared, never emails. Each replica heartbeats its own users into Redis every 20 s (`ZSET
  shop:presence` of user ids by last heartbeat, a per-user hash of the replicas holding them, and
  a profile key); every key expires by itself, so a crashed replica's users drop out within 60 s.
  `presence.left` is sent only when no replica holds the user anymore, so closing one of two tabs
  does not flicker. Events from different replicas can race, so the panel re-reads
  `GET /chat/presence` every minute while it is on screen and after any reconnect. Snapshots list
  all staff and up to 500 members (`members_truncated` beyond, with an exact `total`).
- **Support**: a customer opens a conversation about one of their own orders. An order has at
  most one open conversation, enforced by a unique index. Every online operator sees it in the
  queue and gets a toast and an optional desktop notification. Accepting is a single conditional
  `UPDATE`, so when two operators click at once exactly one wins and the other gets a 409. Only
  the customer and the accepting operator can write. The customer, that operator or an admin can
  close the conversation.

## Reliability: locks, retries and errors

- Every transaction starts with `lock_timeout = 3s` and `statement_timeout = 10s`, so a request
  never waits on a lock forever.
- A customer's checkouts are serialised by a transaction-scoped advisory lock on the user, and
  an `Idempotency-Key` is unique per user in the database, so a retried checkout returns the
  first order even when Redis is down. Redis only caches finished checkouts (key → order id, 24
  h) so replays skip the database; it never holds an "in progress" claim, which a request killed
  mid-flight (client gone, pod restarted) would leave behind, refusing every retry for a day.
- Every transaction locks in the same order: orders, then payments, then products.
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
│   └── controllers/          storefront, auth (incl. email verification), oauth, orders, chat, support, realtime,
│                             currencies, meta, admin/*
├── policies/                 Role → Permission matrix, order ownership
├── models/                   User, Category, Product, Order, Currency, Chat, Support
├── services/                 auth tokens, passwords, cache, rate limiter, order placement,
│                             exchange rates, google (OAuth), chat, support, realtime/ (hub),
│                             mail/ (outbox worker, SMTP, themed templates), email_verification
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
- **Email verification**: password accounts cannot sign in until the address is confirmed.
  Links are 256-bit, single use, expire, and are stored as SHA-256 hashes. Resending does not
  reveal whether an account exists. SMTP always uses TLS outside development.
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
