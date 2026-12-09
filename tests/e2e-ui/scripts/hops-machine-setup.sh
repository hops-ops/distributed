#!/usr/bin/env bash
# Setup for the e2e-ui Environment on the hops machine Cluster
# (.gitops/local/machine.yaml). Hops runs it on the host, from tests/e2e-ui,
# before the charts, with HOPS_ENVIRONMENT_NAMESPACE and HOPS_LOCAL_CONTEXT.
#
# - builds the generated application assets from this checkout (what CI's
#   `distributed build` step does; the pod mounts the checkout);
# - hops-local-ca: the CA of the shared Gateway's certificate, so the pod
#   trusts https://auth.hops.localhost (Zitadel's issuer);
# - e2e-ui-oidc: the Auth.js session key (made once) and AuthStack's
#   login-client PAT (refreshed each run). Local runtime state, never in Git.
set -euo pipefail

CONTEXT="${HOPS_LOCAL_CONTEXT:-orbstack}"
if [[ "$CONTEXT" != orbstack ]]; then
	echo "e2e-ui setup: refusing kube context '$CONTEXT' (machine cluster only: orbstack)" >&2
	exit 1
fi
NAMESPACE="${HOPS_ENVIRONMENT_NAMESPACE:?run by Hops (HOPS_ENVIRONMENT_NAMESPACE)}"
FIXTURE="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CA="$HOME/.hops/local/tls/ca.crt"

k() { kubectl --context "$CONTEXT" "$@"; }
log() { printf '[e2e-ui setup] %s\n' "$*"; }

log "building generated application assets"
cargo run --quiet --manifest-path "$FIXTURE/../../Cargo.toml" \
	--package distributed_cli --bin distributed -- \
	build "$FIXTURE" --output json >/dev/null

if [[ ! -s "$CA" ]]; then
	echo "e2e-ui setup: $CA missing; hops issues it with the Gateway certificate (hops local up)" >&2
	exit 1
fi
k -n "$NAMESPACE" create configmap hops-local-ca --from-file=ca.crt="$CA" \
	--dry-run=client -o yaml | k apply -f - >/dev/null

login_pat="$(k -n auth get secret login-client -o jsonpath='{.data.pat}')"
if [[ -z "$login_pat" ]]; then
	echo "e2e-ui setup: auth/login-client has no PAT; is the AuthStack ready? (hops local status)" >&2
	exit 1
fi
auth_secret="$(k -n "$NAMESPACE" get secret e2e-ui-oidc -o jsonpath='{.data.AUTH_SECRET}' 2>/dev/null || true)"
if [[ -z "$auth_secret" ]]; then
	auth_secret="$(od -An -N32 -tx1 /dev/urandom | tr -d ' \n' | base64 | tr -d '\n')"
fi
k -n "$NAMESPACE" apply -f - >/dev/null <<EOF
apiVersion: v1
kind: Secret
metadata:
  name: e2e-ui-oidc
type: Opaque
data:
  AUTH_SECRET: $auth_secret
  ZITADEL_SERVICE_USER_TOKEN: $login_pat
EOF
log "secrets ready in namespace $NAMESPACE"
