#!/usr/bin/env sh
# Creates the app-secrets input for an overlay: overlays/<name>/secrets/app.env (git-ignored).
#   deploy/k8s/scripts/generate-secrets.sh local
# An existing file is kept, so rerunning never rotates credentials of a running cluster.
set -eu
overlay=${1:?usage: generate-secrets.sh <overlay>}
dir="$(cd "$(dirname "$0")/.." && pwd)/overlays/$overlay/secrets"
mkdir -p "$dir"
chmod 700 "$dir"

if [ ! -f "$dir/app.env" ]; then
  umask 077
  cat > "$dir/app.env" <<ENV
DB_PASSWORD=$(openssl rand -hex 24)
REDIS_PASSWORD=$(openssl rand -hex 24)
SEED_DEMO_PASSWORD=Demo-$(openssl rand -hex 6)
ENV
  echo "wrote $dir/app.env"
fi
