# Kubernetes deployment

Kustomize manifests that run the shop horizontally scaled behind a Gateway API load balancer.

```
deploy/
├── docker/
│   ├── api.Dockerfile         Rust API: one static binary on distroless (~52 MB, uid 65532)
│   └── frontend.Dockerfile    Vue SPA on unprivileged nginx (uid 101)
└── k8s/
    ├── base/                  the app (portable: any Gateway API implementation)
    ├── components/
    │   ├── datastores/        in-cluster PostgreSQL + Redis (local / staging only)
    │   └── envoy-gateway/     edge hardening for Envoy Gateway
    ├── overlays/
    │   ├── local/             kind: everything in the cluster + demo seed Job, http://localhost:8088
    │   └── production/        TLS, managed datastores, registry images (template)
    └── scripts/
        ├── kind-up.sh         one command: cluster, Envoy Gateway, images, deploy, seed
        └── generate-secrets.sh
```

## Architecture

```mermaid
flowchart LR
    U["Browsers / apps"] -->|HTTPS| LB["Cloud load balancer<br/>(Service type LoadBalancer)"]
    LB --> GW["Envoy Gateway<br/>Gateway API"]
    GW -->|"/api"| API["api ×2..10<br/>Rust (axum)"]
    GW -->|"/"| FE["frontend ×2<br/>static SPA"]
    API --> PG[("PostgreSQL<br/>source of truth")]
    API --> R[("Redis<br/>cache · token cache · rate limits")]
```

| Concern | Decision |
|---|---|
| Load balancer | Gateway API + **Envoy Gateway**. One origin serves `/api` and `/`, so the SPA needs no CORS and shares the page's TLS. |
| Stateless API | Tokens live in PostgreSQL (SHA-256 hashes only); identities, cache, rate limits and idempotency keys live in Redis. Any pod can serve any request: no sticky sessions. |
| Migrations with N replicas | Every API pod has an init container `api migrate`. sqlx takes a Postgres advisory lock, so one pod migrates and the others find nothing to do. The server itself runs with `RUN_MIGRATIONS=false`. |
| Background work | Only the hourly expired-token cleanup, run inside the API and elected through a Redis lock (one replica per hour). No worker or scheduler deployments needed. |
| Probes | `/api/health` (process only) for liveness, `/api/ready` (PostgreSQL + Redis reachable) for readiness. A database blip takes pods out of rotation but does not restart them. |
| Graceful rollout | `maxUnavailable: 0`, `preStop` sleep (the kubelet's native action: distroless has no shell), then SIGTERM drains in-flight requests. |
| Client IP | Envoy appends the client address to `X-Forwarded-For`; the API trusts exactly that one hop (`TRUSTED_PROXY_HOPS=1`). Otherwise every user would share the load balancer's IP in the per-IP login limits. Behind a CDN, raise both `numTrustedHops` and `TRUSTED_PROXY_HOPS`. |
| Redis | No persistence, `volatile-lru`: everything in it is disposable or short-lived and carries a TTL. A restart only costs cache misses. |

## Security

- **Pod Security `restricted`** enforced on the namespace: non-root, no privilege escalation, all
  capabilities dropped, `RuntimeDefault` seccomp, **read-only root filesystems** (the API writes
  nothing to disk at all). No service account tokens are mounted.
- **NetworkPolicies**: default-deny ingress. Only the gateway reaches the api (8000) and frontend
  (8080), and only pods labelled `shop.app/db-client` / `shop.app/redis-client` reach PostgreSQL
  and Redis.
- **Edge** (Envoy): headers with underscores rejected (smuggling), escaped-slash normalisation,
  10s to send a request (slowloris), connection cap. In production: TLS, HTTP→HTTPS redirect, HSTS.
- **API**: bearer tokens, role permissions enforced per route group, Redis rate limits (global
  per IP, plus stricter login / register limits), 64 KB body limit, request timeout, strict
  security headers. **SPA**: strict CSP (`script-src 'self'`), `frame-ancestors 'none'`, nosniff.
- **Secrets** never live in git: `generate-secrets.sh` writes git-ignored files for local; in
  production the `app-secrets` Secret comes from your secret manager (e.g. External Secrets).

## Local cluster (kind)

Requires docker, [kind](https://kind.sigs.k8s.io/) ≥ 0.24 and kubectl.

```bash
deploy/k8s/scripts/kind-up.sh        # prints the port-forward command and the demo password
kubectl -n envoy-gateway-system port-forward svc/<printed name> 8088:80
# http://localhost:8088 — admin@shop.test / operator@shop.test / user@shop.test

# 100k users for load tests (idempotent)
kubectl -n shop exec deploy/api -- /app/api users:bulk-seed 100000
```

HPAs need [metrics-server](https://github.com/kubernetes-sigs/metrics-server). Without it they
keep the minimum replicas.

## Production

1. Build and push the images (CI):
   ```bash
   docker build -f deploy/docker/api.Dockerfile -t registry.example.com/shop/api:1.0.0 .
   docker build -f deploy/docker/frontend.Dockerfile -t registry.example.com/shop/frontend:1.0.0 .
   ```
2. Edit `overlays/production/kustomization.yaml` and `gateway-tls.yaml` / `route-https.yaml` /
   `https-redirect.yaml`: host name, image names, DB / Redis endpoints.
3. Provide the `app-secrets` Secret with `DB_PASSWORD` and `REDIS_PASSWORD`.
4. `kubectl apply -k deploy/k8s/overlays/production`

**Migrations** run before new pods serve traffic, while old pods still do. Keep migrations
backwards compatible (expand, deploy, then contract in a later release).

### First administrator

The demo seed is refused in production. Create the first admin once with a one-off Job (the
password is read from `ADMIN_PASSWORD`, never from argv):

```bash
kubectl -n shop create secret generic first-admin --from-literal=ADMIN_PASSWORD='<strong password>'
kubectl -n shop apply -f - <<'YAML'
apiVersion: batch/v1
kind: Job
metadata: { name: create-admin }
spec:
  backoffLimit: 0
  ttlSecondsAfterFinished: 600
  template:
    metadata: { labels: { shop.app/db-client: "true" } }
    spec:
      restartPolicy: Never
      automountServiceAccountToken: false
      securityContext: { runAsNonRoot: true, runAsUser: 65532, seccompProfile: { type: RuntimeDefault } }
      containers:
        - name: create-admin
          image: registry.example.com/shop/api:1.0.0
          args: ["users:create-admin", "you@example.com", "Your Name"]
          envFrom:
            - configMapRef: { name: <app-config-xxxxx, see kubectl -n shop get cm> }
            - secretRef: { name: app-secrets }
            - secretRef: { name: first-admin }
          securityContext:
            { allowPrivilegeEscalation: false, readOnlyRootFilesystem: true, capabilities: { drop: ["ALL"] } }
YAML
kubectl -n shop logs -f job/create-admin
kubectl -n shop delete job/create-admin secret/first-admin
```

Admins can then promote other users to `operator` or `admin` from the back office.

## Capacity notes

- **PostgreSQL connections**: each API pod holds up to `DB_MAX_CONNECTIONS` (20). At the HPA
  maximum that is 10 × 20 = 200, under the in-cluster `max_connections=250`. Raise replicas beyond
  that only with a pooler (PgBouncer, or RDS Proxy).
- **CPU**: requests are cheap (a cached catalog page is a Redis GET). The expensive call is login:
  Argon2id runs on a bounded blocking pool (`AUTH_HASH_CONCURRENCY`, ~19 MiB each), so a login
  burst queues instead of exhausting memory, and the HPA adds pods on CPU.
- **Redis**: one instance, 768 MB `maxmemory`. The catalog cache is versioned: a product change
  bumps one counter and orphans every cached listing page at once; the orphans expire by TTL.
- **100k users**: the users table is indexed for login (unique lower-case e-mail) and for the
  back-office search (trigram GIN index), so both stay index lookups at that size.
