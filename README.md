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
- **Multi-currency**: prices are stored in EUR (the base) and shown and charged in any of the
  world's ten most traded currencies: EUR, USD, JPY, GBP, CNY, AUD, CAD, CHF, HKD and SGD. Each
  currency keeps its own decimals (2 for most, 0 for JPY), and the rate in use is shown next to
  converted prices. Rates come from [exchangerate-api.com](https://www.exchangerate-api.com)
  against EUR, are locked into each order, and a circuit breaker holds back any implausible rate
  jump.
- **Hourly exchange-rate job**: fetches the rates every hour (configurable), updates the database and the Redis
  cache, and re-prices open pages over WebSocket. A failed fetch is retried after 1 minute,
  1 hour, 2 hours and 1 day, and the previous rates stay in use meanwhile. If the rate changes
  between showing a total and placing the order, the order is refused and the customer confirms
  the new total. Nobody is charged at a rate they did not see.
- **Google sign-in** (OAuth 2.0 with PKCE), plus linking Google to an existing account.
- **Email verification**: new accounts confirm their address through a themed, bilingual email
  (light and dark mode) before they can sign in. Delivery uses Gmail SMTP or any provider, through
  a retrying outbox. Unverified sign-ins get a translated notification with a resend button.
- **Live chat over WebSockets**: a community chat (one message every 10 s, mute/unmute
  moderation) and order support, where a customer opens a conversation about an order and an
  operator accepts it from a live queue with notifications.
- **Who is online**: beside the community chat, a live panel lists everyone signed in with the
  app open, grouped into **Administrators**, **Operators** and **Members**, with avatars, counts
  and a filter. Correct across API replicas (Redis heartbeats), names and roles only.
- **Live order updates**: any status change (staff, another tab, or an unpaid order expiring)
  refreshes the customer's open order page at once.
- **Online payments**: Stripe (cards, 3-D Secure, wallets through the Payment Element) behind a
  pluggable provider interface, with a `fake` provider for development. Signed webhooks, no
  double charges (database-enforced), automatic refunds when a paid order is cancelled, and a
  reconciler that catches up on missed webhooks. With Stripe, checkout opens the payment form
  straight away.
- **Payment deadline**: an unpaid order holds its stock for `ORDER_PAYMENT_TIMEOUT_MINUTES`
  (default 2 hours, shown at checkout and on the order page), then is cancelled and its stock goes
  back on sale. A customer mid-payment is never cut off, and money that arrives late is refunded.
- **Safe checkout**: row locks in a fixed order, automatic retries on lock conflicts, idempotency
  keys (guaranteed by the database, cached in Redis), optimistic locking for admin edits, and every
  error returned to the UI with a message.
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
| Integrations | Google OAuth 2.0 (sign-in) · exchangerate-api.com (currency rates) · SMTP via Gmail or any provider (lettre, rustls) |
| Dev tools | Mailpit (catches every email locally, web UI on :8025) |
| Deploy | Docker Compose (dev) · Kubernetes with Gateway API, HPA and NetworkPolicies (prod) |

## Quick start

```bash
cp .env.example .env            # set DB_PASSWORD, REDIS_PASSWORD, SEED_DEMO_PASSWORD
                                # optional: EXCHANGE_RATE_API_KEY, GOOGLE_CLIENT_ID/SECRET
docker compose up -d --build    # migrates and seeds demo data
# open http://localhost:8080
# open http://localhost:8025      # Mailpit: verification emails of new registrations
```

Demo accounts: `admin@shop.test`, `operator@shop.test` and `user@shop.test`. The password is
`SEED_DEMO_PASSWORD` from `.env`. They are verified already. A new registration has to click the
link in its email first. In development, that email lands in Mailpit, not a real inbox.

Load 100k test users: `docker compose run --rm seed users:bulk-seed 100000`

### Upgrading an existing install

The new features come with nine database migrations: OAuth identities and user preferences,
currencies and exchange rates, global chat, support conversations, email verification with the
email outbox, the curated list of ten currencies, the state of the exchange-rate job, online
payments (payments, webhook events, the Stripe customer id on users, checkout idempotency keys on
orders), and order payment deadlines. They run automatically when the API starts. Accounts that
already exist are marked verified, so nobody is locked out. Users whose saved currency is no
longer offered are switched to EUR. Orders placed before payment deadlines existed get none, so
turning online payment on never cancels them:

```bash
docker compose up -d --build api nginx mailpit   # api: migrations + new code; nginx: WebSocket route
```

**Update the API before (or together with) the frontend.** The API rejects request fields it does
not know. A newer SPA in front of an older API therefore fails, e.g. registration answers
`unknown field currency`. In development the Vite server serves new frontend code at once, so
rebuild the `api` container after every pull. In Kubernetes, roll out the API first.

## Configuration

Everything is configured in `.env` (see `.env.example`). The new settings are all optional. The
app runs without them, with only EUR, without the Google button, and with every email caught by
Mailpit.

| Variable | Default | Purpose |
|---|---|---|
| `APP_URL` | `http://localhost:${HTTP_HOST_PORT}` | Public address of the app. Google redirects back to it. Required (https) in production. |
| `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET` | empty | Google sign-in. Set both, or neither. |
| `GOOGLE_REDIRECT_URI` | `<APP_URL>/api/v1/auth/google/callback` | Only if your redirect URI differs. |
| `EXCHANGE_RATE_API_KEY` | empty | Key from [exchangerate-api.com](https://www.exchangerate-api.com). Empty: only EUR is offered. |
| `EXCHANGE_RATE_API_URL` | `https://v6.exchangerate-api.com/v6` | Provider endpoint (https only, the key travels in it). |
| `EXCHANGE_RATE_REFRESH_MINUTES` | `60` | How often the rate job fetches rates (15 to 10080). Hourly uses 720 of the free plan's 1,500 requests a month. A failed fetch is retried after 1 minute, 1 hour, 2 hours and 1 day (then daily); the previous rates stay in use meanwhile. |
| `EXCHANGE_RATE_MAX_AGE_HOURS` | `48` | A currency whose rate is older than this is hidden until the next refresh. Must be longer than the interval plus the whole retry ladder (about 28 hours with the defaults); startup refuses otherwise. |
| `CHAT_COOLDOWN_SECONDS` | `10` | Minimum time between two messages of the same user in the community chat. |
| `PAYMENT_PROVIDER` | `fake` (Compose), `none` (otherwise) | `stripe`, `fake` (every payment succeeds, no money moves; refused in production) or `none`. |
| `STRIPE_SECRET_KEY`, `STRIPE_PUBLISHABLE_KEY` | empty | Required with `stripe`. Test keys outside production, live keys in production (startup refuses otherwise). |
| `STRIPE_WEBHOOK_SECRET` | empty | Required with `stripe`: the `whsec_...` secret of the webhook endpoint `<APP_URL>/api/v1/payments/webhooks/stripe` (locally: from `stripe listen`). |
| `STRIPE_API_VERSION` | account default | Optional pinned Stripe API version, e.g. `2025-03-31.basil`. |
| `ORDER_PAYMENT_TIMEOUT_MINUTES` | `120` | With online payment on: minutes an order may stay unpaid before it is cancelled and its stock released (15 to 10080, or `0` for never). Stamped on each order at checkout. |
| `MAIL_HOST` | `mailpit` | SMTP server. Gmail: `smtp.gmail.com`. Required in production. |
| `MAIL_USERNAME`, `MAIL_PASSWORD` | empty | SMTP login. Gmail: the address and a Google App Password. Set both, or neither. |
| `MAIL_PORT`, `MAIL_ENCRYPTION` | `587`, `starttls` (`1025`, `none` for Mailpit) | `starttls`, `tls` (port 465) or `none`. `none` is only allowed in development. |
| `MAIL_FROM_ADDRESS`, `MAIL_FROM_NAME` | `MAIL_USERNAME`, `APP_NAME` | Sender. With Gmail, the account or a verified alias. |
| `MAIL_BRAND_COLOR` | `#4f46e5` | Accent colour of the email theme. Text colours adapt for contrast. |
| `EMAIL_VERIFICATION_TTL_MINUTES` | `1440` | How long a verification link works (15 to 10080). |
| `MAIL_MAILER` | `smtp` | `log` writes emails to the API log instead (development only). |
| `MAIL_FALLBACK_HOST`, `MAIL_FALLBACK_PORT` | `mailpit`, `1025` (Compose) | If the email provider fails (wrong Gmail App Password, provider down), the email goes to Mailpit instead, so it shows up at <http://localhost:8025>. Set the host empty to turn it off. Development only: the API refuses to start with it in production. |

### Google sign-in setup

1. In Google Cloud console, go to *APIs & Services*, then *Credentials*, then *Create OAuth
   client ID*, and choose the type *Web application*.
2. Add the authorised redirect URI `http://localhost:8080/api/v1/auth/google/callback`. In
   production, use `<APP_URL>/api/v1/auth/google/callback`.
3. Put the client ID and secret into `.env`, then run `docker compose up -d api`.

A Google login whose email already belongs to a verified password account is refused rather
than merged, which protects against account takeover. Those users sign in with their password
and link Google from *My account*.

### Gmail setup (sending real emails)

1. Turn on 2-Step Verification for the Google account, then create an App Password at
   <https://myaccount.google.com/apppasswords>.
2. Add to `.env`:

   ```env
   MAIL_HOST=smtp.gmail.com
   MAIL_USERNAME=you@gmail.com
   MAIL_PASSWORD=abcd efgh ijkl mnop
   MAIL_FROM_ADDRESS=you@gmail.com
   ```

3. Run `docker compose up -d api`. The API log shows `SMTP server reachable` when the login works.
   Until it does, every email is delivered to Mailpit (<http://localhost:8025>) instead, and the
   log says `email provider failed; delivered to the development mail catcher instead` with
   Gmail's reason.

Port 587 with STARTTLS is the default (`MAIL_PORT=465` + `MAIL_ENCRYPTION=tls` also works). A free
Gmail account sends to about 500 recipients a day.

## Languages, currencies, payments and live chat at a glance

- **Language**: the EN / ΕΛ selector in the header. The choice is remembered in the browser and,
  when signed in, on the account. The API reads `Accept-Language` and returns every message,
  including errors, in English or Greek.
- **Currency**: the currency selector in the header, on *My account* and at checkout. It lists
  the ten currencies in order of importance, with names in the selected language. In the header,
  hovering an option shows its live rate; *My account* shows it under the selector. The choice is remembered in the browser and, when signed in, on
  the account. A guest's choice carries over when they register.
  - Prices are converted with exactly the same rounding the server uses, and amounts use each
    currency's own decimals, amount first and symbol after (`959.08 $`, `154,164 JP¥`, `739,09 £` in Greek).
  - The cart, product and checkout pages show the rate behind the prices both ways, with its
    time: `1 EUR = 1.0825 USD (1 USD = 0.9238 EUR)`. Rates get 4 decimals from 1 upwards and more
    below 1 (`1 JPY = 0.005747 EUR`).
  - Checkout sends the rate it displayed. If the hourly job changed it meanwhile, the API answers
    409 `currency.rate_changed`. The page then loads the new rates and asks the customer to
    confirm the new total.
  - Each order stores its currency, rate and amounts.
  - The back office (*Currencies*) lets admins turn currencies on or off and refresh rates. It
    also shows the job's state: last success, next run, failures in a row and the last error.
- **Community chat** (`/chat`): every signed-in user can post one message every
  `CHAT_COOLDOWN_SECONDS`. Moderators mute people from a message and unmute them in *Chat
  moderation*. The *Online now* panel beside the room shows who is here, live, in three groups:
  Administrators, Operators and Members, each person with their name and an avatar (you are
  highlighted). Past 12 people a filter box appears; on narrow screens the panel moves under the
  room.
- **Paying** (`PAYMENT_PROVIDER=stripe` or `fake`): after *Place order* the order page shows the
  payment card (with Stripe, its form is already open) and the deadline to pay by. Unpaid past it,
  the order is cancelled by itself and the page updates live. Cancelling a paid order refunds it.
- **Order support** (`/support`, or *Get help with this order* on an order page): the customer
  enters the order number and a message. Operators see the request in the *Support desk* queue,
  with a badge, a toast and optional desktop notifications. One operator accepts it, then both
  chat live until either side closes the conversation.

| Who | Community chat | Support | Currencies |
|---|---|---|---|
| user | post | open conversations about own orders | choose display / payment currency |
| operator | post, mute / unmute customers | queue, accept, answer, close | choose |
| admin | post, mute / unmute everyone except admins | queue, accept, answer, close any | choose, enable / disable, refresh rates, see the rate job's state |

## Testing

```bash
python3 scripts/smoke_test.py          # REST API end-to-end checks against :8080, incl. the
                                       # email verification flow (reads Mailpit on :8025)
node scripts/realtime_test.mjs         # WebSockets, chat cooldown and moderation, support
                                       # queue races, checkout locking, currencies, i18n (Node 22+)
python3 scripts/payments_test.py       # checkout idempotency, payments, refunds, deadlines and the
                                       # expiry sweep, DB invariants (fake provider, ~1.5 min)
node scripts/presence_test.mjs         # who is online: joins, leaves, tabs, role groups; live
                                       # order updates (Node 22+)
cd rust-api && cargo test              # API unit tests (en/el catalog parity, email templates,
                                       # rate retry schedule, rate comparison)
cd vue3-frontend && npm run build      # type check (translations included) + production bundle
```

## Project layout

```
rust-api/        REST API: routes, middleware, controllers, requests, policies, models, services
  lang/          API messages in English and Greek (en.json, el.json)
  migrations/    SQL migrations (users, catalog, orders, OAuth, currencies, chat, support,
                 email verification + outbox, exchange-rate job state, payments,
                 payment deadlines)
  src/services/  business logic, incl. exchange_rates.rs (hourly job, retries, Redis cache),
                 payments/ (providers, reconciler, unpaid order expiry), realtime/presence.rs
vue3-frontend/   Vue 3 SPA: storefront + role-aware back office
  src/i18n/      UI translations (en.ts is the source, el.ts is type-checked against it)
  src/stores/    Pinia stores, the app's state: auth, cart, currency, preferences (theme,
                 language, account sync), realtime (live connection), chat, presence (who
                 is online), support, toast
  src/realtime/  WebSocket client (tickets, reconnect, request/ack)
configuration/   dev nginx gateway (/api, /api/v1/ws WebSocket, / Vite)
deploy/docker/   production images (distroless API ~52 MB, unprivileged nginx frontend)
deploy/k8s/      Kubernetes manifests (Kustomize overlays: local kind cluster, production)
scripts/         end-to-end tests: smoke_test.py (REST), realtime_test.mjs (WebSockets, currency),
                 payments_test.py (checkout + payments), presence_test.mjs (who is online)
```

## Documentation

- [docs/GUIDE.md](docs/GUIDE.md): API endpoints, roles and permissions, security, languages,
  multi-currency and the exchange-rate job, Google sign-in, email verification and delivery,
  online payments and payment deadlines, the WebSocket protocol and online presence, locking and
  error handling, and development
- [deploy/k8s/README.md](deploy/k8s/README.md): Kubernetes architecture, deployment and capacity

> Used Opus 5.5
