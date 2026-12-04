#!/usr/bin/env bash
# Whole stack on a local kind cluster, behind Envoy Gateway, on http://localhost:8088
#   deploy/k8s/scripts/kind-up.sh       create / update
#   kind delete cluster --name shop     tear down
# Requires docker, kind (>= 0.24, for NetworkPolicy enforcement) and kubectl.
set -euo pipefail

CLUSTER=${CLUSTER:-shop}
ENVOY_GATEWAY_VERSION=${ENVOY_GATEWAY_VERSION:-v1.10.0}
LOCAL_PORT=${LOCAL_PORT:-8088}
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
K8S="$ROOT/deploy/k8s"

log() { printf '\n\033[1m==> %s\033[0m\n' "$*"; }

log "kind cluster '$CLUSTER'"
kind get clusters | grep -qx "$CLUSTER" || kind create cluster --name "$CLUSTER" --wait 120s
kubectl config use-context "kind-$CLUSTER" > /dev/null

log "Envoy Gateway $ENVOY_GATEWAY_VERSION (Gateway API CRDs included)"
kubectl apply --server-side --force-conflicts -f "https://github.com/envoyproxy/gateway/releases/download/${ENVOY_GATEWAY_VERSION}/install.yaml" > /dev/null
kubectl -n envoy-gateway-system wait --for=condition=Available deployment/envoy-gateway --timeout=300s
kubectl apply -f - <<'YAML'
apiVersion: gateway.networking.k8s.io/v1
kind: GatewayClass
metadata:
  name: eg
spec:
  controllerName: gateway.envoyproxy.io/gatewayclass-controller
YAML

log "Images"
docker build -f "$ROOT/deploy/docker/api.Dockerfile" -t shop/api:local "$ROOT"
docker build -f "$ROOT/deploy/docker/frontend.Dockerfile" -t shop/frontend:local "$ROOT"
kind load docker-image --name "$CLUSTER" shop/api:local shop/frontend:local

log "Secrets + manifests"
"$K8S/scripts/generate-secrets.sh" local
# A Job's pod template is immutable: replace the finished seed Job on every run
kubectl -n shop delete job seed --ignore-not-found > /dev/null 2>&1 || true
kubectl apply -k "$K8S/overlays/local"
# New image content under the same tag: restart so pods pick it up
kubectl -n shop rollout restart deployment/api deployment/frontend > /dev/null

log "Waiting for rollouts"
kubectl -n shop rollout status statefulset/postgres --timeout=300s
kubectl -n shop rollout status deployment/redis --timeout=300s
kubectl -n shop wait --for=condition=complete job/seed --timeout=600s
for d in api frontend; do
  kubectl -n shop rollout status "deployment/$d" --timeout=600s
done
kubectl -n shop wait --for=condition=Programmed gateway/shop --timeout=300s

ENVOY_SVC=$(kubectl -n envoy-gateway-system get svc \
  -l gateway.envoyproxy.io/owning-gateway-namespace=shop,gateway.envoyproxy.io/owning-gateway-name=shop \
  -o jsonpath='{.items[0].metadata.name}')
DEMO_PASSWORD=$(sed -n 's/^SEED_DEMO_PASSWORD=//p' "$K8S/overlays/local/secrets/app.env")
log "Ready. Open the gateway with:"
echo "  kubectl -n envoy-gateway-system port-forward svc/$ENVOY_SVC $LOCAL_PORT:80"
echo "  → http://localhost:$LOCAL_PORT"
echo "  accounts: admin@shop.test, operator@shop.test, user@shop.test  password: $DEMO_PASSWORD"
echo "  100k users: kubectl -n shop exec deploy/api -- /app/api users:bulk-seed 100000"
