#!/usr/bin/env bash
# Render the Mob Pit Helm charts. No cluster required.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"

need() {
  local haystack="$1" needle="$2" label="$3"
  if ! grep -Fq "$needle" <<<"$haystack"; then
    echo "missing $label: $needle" >&2
    exit 1
  fi
}

local_out="$(helm template mobpit-local "$ROOT/examples/game/.gitops/local" \
  --namespace distributed-mobpit-world \
  --set-string environment.name=distributed-mobpit-world \
  --set-string environment.namespace=distributed-mobpit-world \
  --set-string source.localPath="$ROOT/examples/game" \
  --set-string localDomain=gitkb.localhost)"
need "$local_out" "kind: WorkerdStack" "local WorkerdStack"
need "$local_out" "http://workerd.distributed-mobpit-world-workerd.svc.cluster.local:8787" "local workerd URL"
need "$local_out" "CELLD_QUEUE_RELAY_URL" "local relay env"
need "$local_out" "name: workerd-rustfs-credentials" "local rustfs credentials"
if grep -Fq "celld.mobpit-celld.svc.cluster.local:8080" <<<"$local_out"; then
  echo "local chart still points CELLD_URL at the CelldStack listener" >&2
  exit 1
fi

deploy_out="$(helm template mobpit "$ROOT/examples/game/.gitops/deploy" \
  --set-string image.tag=sha-test \
  --set-string programSequence=1)"
need "$deploy_out" "http://workerd.mobpit-workerd.svc.cluster.local:8787" "production workerd URL"

cells_out="$(helm template mobpit-cells "$ROOT/deploy/cells" \
  --set-string image.tag=sha-test)"
need "$cells_out" "kind: WorkerdStack" "production WorkerdStack"
need "$cells_out" "hops-mobpit-workerd-855126226571" "production workerd bucket"
need "$cells_out" "CELLD_QUEUE_RELAY_URL" "production relay env"
if grep -Fq "kind: Job" <<<"$cells_out"; then
  echo "cells chart still renders a celld deploy Job" >&2
  exit 1
fi
if grep -Fq "hops-mobpit-celld-855126226571" <<<"$cells_out"; then
  echo "cells chart still targets the CelldStack bucket" >&2
  exit 1
fi

promote_out="$(helm template mobpit-cells "$ROOT/.gitops/promote" \
  --set-string app=mobpit-cells \
  --set-string revision=abc \
  --set-string imageTag=sha-test)"
need "$promote_out" "path: deploy/cells" "promote cells path"

echo "helm contract: Mob Pit WorkerdStack charts render"
