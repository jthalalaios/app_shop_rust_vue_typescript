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
- **Security**: revocable bearer tokens (only hashes stored), Argon2id passwords, Redis rate
  limiting, strict input validation, CSP and other security headers, non-root read-only containers.
- **Performance**: Redis-cached catalog with instant invalidation, and indexed search and
  pagination that stay fast at 100k users. The stateless API scales horizontally.

## Stack

| Layer | Technology |
|---|---|
| API | Rust · axum · sqlx · tokio |
| Frontend | Vue 3 · TypeScript · Vite · Pinia · Vue Router |
| Data | PostgreSQL (source of truth) · Redis (cache, tokens, rate limits) |
| Deploy | Docker Compose (dev) · Kubernetes with Gateway API, HPA and NetworkPolicies (prod) |

## Quick start

```bash
cp .env.example .env            # set DB_PASSWORD, REDIS_PASSWORD, SEED_DEMO_PASSWORD
docker compose up -d --build    # migrates and seeds demo data
# open http://localhost:8080
```

Demo accounts: `admin@shop.test`, `operator@shop.test` and `user@shop.test`. The password is
`SEED_DEMO_PASSWORD` from `.env`.

Load 100k test users: `docker compose run --rm seed users:bulk-seed 100000`

## Project layout

```
rust-api/        REST API: routes, middleware, controllers, requests, policies, models, services
vue3-frontend/   Vue 3 SPA: storefront + role-aware back office
deploy/docker/   production images (distroless API ~52 MB, unprivileged nginx frontend)
deploy/k8s/      Kubernetes manifests (Kustomize overlays: local kind cluster, production)
scripts/         end-to-end API smoke test
```

## Documentation

- [docs/GUIDE.md](docs/GUIDE.md): API endpoints, roles and permissions, security, and development
- [deploy/k8s/README.md](deploy/k8s/README.md): Kubernetes architecture, deployment and capacity

> Payments are not integrated: orders start as `pending` and staff confirm them.
>
> Used Opus 5.5

