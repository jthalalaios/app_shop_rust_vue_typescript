# Shop: Rust API + Vue 3

A full-stack online shop built for a large catalog and 100k+ users. The REST API is written in **Rust**
with a Laravel-style structure, and the storefront and back office are a **Vue 3** single-page app.

![Rust](https://img.shields.io/badge/Rust-axum%20%2B%20sqlx-orange) ![Vue](https://img.shields.io/badge/Vue-3%20%2B%20TypeScript-42b883) ![PostgreSQL](https://img.shields.io/badge/PostgreSQL-18-336791) ![Redis](https://img.shields.io/badge/Redis-8-dc382d) ![Docker](https://img.shields.io/badge/Docker-Compose%20%7C%20Kubernetes-2496ed)

## Features

- **Storefront**: themed product cards, catalog with search, filters, sorting and pagination,
  cart, checkout and order history. Light and dark mode.
- **Back office**: sales dashboard, product and category management, order processing, and user
  management.
- **Roles**: `user`, `operator` and `admin`. Permissions are enforced by the API and mirrored in
  the UI.
- **English and Greek**: a language switcher translates the whole UI, and the API answers in the
  same language, error messages included.
- **Multi-currency**: prices are stored in EUR and shown and charged in the customer's currency.
  Exchange rates come from [exchangerate-api.com](https://www.exchangerate-api.com) and are locked
  into each order.
- **Google sign-in** (OAuth 2.0 with PKCE), plus linking Google to an existing account.
- **Live chat over WebSockets**: a community chat (one message every 10 s, mute/unmute
  moderation) and order support, where a customer opens a conversation about an order and an
  operator accepts it from a live queue with notifications.
- **Safe checkout**: row locks in a fixed order, automatic retries on lock conflicts, idempotency
  keys, optimistic locking for admin edits, and every error returned to the UI with a message.
- **Security**: revocable bearer tokens (only hashes stored), Argon2id passwords, Redis rate
  limiting, strict input validation, CSP and other security headers, non-root read-only containers.
- **Performance**: Redis-cached catalog with instant invalidation, and indexed search and
  pagination that stay fast at 100k users. The stateless API scales horizontally.

## Stack

| Layer | Technology |
|---|---|
| API | Rust · axum · sqlx · tokio |
| Frontend | Vue 3 · TypeScript · Vite · Pinia · Vue Router |
| Realtime | WebSockets (axum) · Redis pub/sub between API replicas |
| Data | PostgreSQL (source of truth) · Redis (cache, tokens, rate limits, chat cooldowns, realtime bus) |
| Integrations | Google OAuth 2.0 (sign-in) · exchangerate-api.com (currency rates) |
| Deploy | Docker Compose (dev) · Kubernetes with Gateway API, HPA and NetworkPolicies (prod) |

## Quick start

```bash
cp .env.example .env            # set DB_PASSWORD, REDIS_PASSWORD, SEED_DEMO_PASSWORD
                                # optional: EXCHANGE_RATE_API_KEY, GOOGLE_CLIENT_ID/SECRET
docker compose up -d --build    # migrates and seeds demo data
# open http://localhost:8080
```

Demo accounts: `admin@shop.test`, `operator@shop.test` and `user@shop.test`. The password is
`SEED_DEMO_PASSWORD` from `.env`.

Load 100k test users: `docker compose run --rm seed users:bulk-seed 100000`

### Upgrading an existing install

The new features come with four database migrations (OAuth identities and user preferences,
currencies and exchange rates, global chat, support conversations). They run automatically when
the API starts:

```bash
docker compose up -d --build api nginx   # api: migrations + new code; nginx: WebSocket route
```

## Configuration

Everything is configured in `.env` (see `.env.example`). The new settings are all optional. The
app runs without them, with only EUR and without the Google button.

| Variable | Default | Purpose |
|---|---|---|
| `APP_URL` | `http://localhost:${HTTP_HOST_PORT}` | Public address of the app. Google redirects back to it. Required (https) in production. |
| `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET` | empty | Google sign-in. Set both, or neither. |
| `GOOGLE_REDIRECT_URI` | `<APP_URL>/api/v1/auth/google/callback` | Only if your redirect URI differs. |
| `EXCHANGE_RATE_API_KEY` | empty | Key from [exchangerate-api.com](https://www.exchangerate-api.com). Empty: only EUR is offered. |
| `EXCHANGE_RATE_API_URL` | `https://v6.exchangerate-api.com/v6` | Provider endpoint (https only, the key travels in it). |
| `EXCHANGE_RATE_REFRESH_MINUTES` | `720` | How often rates are refreshed (30 to 10080). |
| `EXCHANGE_RATE_MAX_AGE_HOURS` | `48` | A currency whose rate is older than this is hidden until the next refresh. |
| `CHAT_COOLDOWN_SECONDS` | `10` | Minimum time between two messages of the same user in the community chat. |

### Google sign-in setup

1. In Google Cloud console, go to *APIs & Services*, then *Credentials*, then *Create OAuth
   client ID*, and choose the type *Web application*.
2. Add the authorised redirect URI `http://localhost:8080/api/v1/auth/google/callback`. In
   production, use `<APP_URL>/api/v1/auth/google/callback`.
3. Put the client ID and secret into `.env`, then run `docker compose up -d api`.

A Google login whose email already belongs to a password account is refused rather than merged,
which protects against account takeover. Those users sign in with their password and link Google
from *My account*.

## Languages, currencies and live chat at a glance

- **Language**: the EN / ΕΛ selector in the header. The choice is remembered in the browser and,
  when signed in, on the account. The API reads `Accept-Language` and returns every message,
  including errors, in English or Greek.
- **Currency**: the currency selector in the header and at checkout. Prices are converted with
  exactly the same rounding the server uses, so the displayed price is the charged price. Each
  order stores its currency, rate and amounts. The back office (*Currencies*) lets admins turn
  currencies on or off and refresh rates.
- **Community chat** (`/chat`): every signed-in user can post one message every
  `CHAT_COOLDOWN_SECONDS`. Moderators mute people from a message and unmute them in *Chat
  moderation*.
- **Order support** (`/support`, or *Get help with this order* on an order page): the customer
  enters the order number and a message. Operators see the request in the *Support desk* queue,
  with a badge, a toast and optional desktop notifications. One operator accepts it, then both
  chat live until either side closes the conversation.

| Who | Community chat | Support | Currencies |
|---|---|---|---|
| user | post | open conversations about own orders | choose display / payment currency |
| operator | post, mute / unmute customers | queue, accept, answer, close | choose |
| admin | post, mute / unmute everyone except admins | queue, accept, answer, close any | choose, enable / disable, refresh rates |

## Testing

```bash
python3 scripts/smoke_test.py          # REST API end-to-end checks against :8080
node scripts/realtime_test.mjs         # WebSockets, chat cooldown and moderation, support
                                       # queue races, checkout locking, currencies, i18n (Node 22+)
cd rust-api && cargo test              # API unit tests (incl. en/el catalog parity)
cd vue3-frontend && npm run build      # type check (translations included) + production bundle
```

## Project layout

```
rust-api/        REST API: routes, middleware, controllers, requests, policies, models, services
  lang/          API messages in English and Greek (en.json, el.json)
  migrations/    SQL migrations (users, catalog, orders, OAuth, currencies, chat, support)
vue3-frontend/   Vue 3 SPA: storefront + role-aware back office
  src/i18n/      UI translations (en.ts is the source, el.ts is type-checked against it)
  src/realtime/  WebSocket client (tickets, reconnect, request/ack)
configuration/   dev nginx gateway (/api, /api/v1/ws WebSocket, / Vite)
deploy/docker/   production images (distroless API ~52 MB, unprivileged nginx frontend)
deploy/k8s/      Kubernetes manifests (Kustomize overlays: local kind cluster, production)
scripts/         end-to-end tests: smoke_test.py (REST), realtime_test.mjs (WebSockets, currency)
```

## Documentation

- [docs/GUIDE.md](docs/GUIDE.md): API endpoints, roles and permissions, security, languages,
  multi-currency, Google sign-in, the WebSocket protocol, locking and error handling, and
  development
- [deploy/k8s/README.md](deploy/k8s/README.md): Kubernetes architecture, deployment and capacity

> Payments are not integrated: orders start as `pending` and staff confirm them.

> Used Opus 5.5
