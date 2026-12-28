#!/usr/bin/env bash
# Mob Pit Environment setup (runs on the host before the chart):
# - builds what the pods load from this checkout: JS SDK, WebAssembly, the
#   cells worker (`./run.sh build`; incremental);
# - builds the workerd app image (FROM docker.io/cloudflare/workerd) that
#   this Environment's WorkerdStack serves from /app;
# - mobpit: this Environment's ticket, internal and admin secrets (made once);
# - workerd-rustfs-credentials: this Environment's WorkerdStack RustFS keys.
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
GAME="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
REPO="$(cd "$GAME/../.." && pwd)"

"$GAME/run.sh" build

if ! has_secret "$NAMESPACE" mobpit; then
	log "creating the Environment's secrets"
	# Not test-only: the worker relays to a cluster Service, not loopback.
	k -n "$NAMESPACE" create secret generic mobpit \
		--from-literal=GAME_TICKET_SECRET="$(hex 32)" \
		--from-literal=DISTRIBUTED_INTERNAL_SECRET="$(hex 32)" \
		--from-literal=DG_DEMO_ADMIN_SECRET="$(hex 24)"
fi

if ! has_secret "$NAMESPACE" workerd-rustfs-credentials; then
	log "creating WorkerdStack RustFS credentials"
	k -n "$NAMESPACE" create secret generic workerd-rustfs-credentials \
		--from-literal=RUSTFS_ACCESS_KEY="$(hex 12)" \
		--from-literal=RUSTFS_SECRET_KEY="$(hex 24)"
fi

if command -v docker >/dev/null; then
	ctx="$(mktemp -d)"
	trap 'rm -rf "$ctx"' EXIT
	cp "$GAME/cells/wrangler.jsonc" "$ctx/"
	cp -a "$GAME/cells/build" "$ctx/build"
	cp "$REPO/deploy/workerd-wrangler.mjs" "$ctx/"
	cp "$REPO/deploy/workerd.Dockerfile" "$ctx/Dockerfile"
	log "building mobpit-cells:local"
	docker build \
		--build-arg ZONE_DEV_SETTINGS=1 \
		--build-arg CELLD_QUEUE_RELAY_MESH=1 \
		-t mobpit-cells:local "$ctx"
	if k get namespace "${NAMESPACE}-workerd" >/dev/null 2>&1; then
		internal="$(k -n "$NAMESPACE" get secret mobpit -o jsonpath='{.data.DISTRIBUTED_INTERNAL_SECRET}')"
		ticket="$(k -n "$NAMESPACE" get secret mobpit -o jsonpath='{.data.GAME_TICKET_SECRET}')"
		k -n "${NAMESPACE}-workerd" create secret generic mobpit \
			--from-literal=DISTRIBUTED_INTERNAL_SECRET="$(printf '%s' "$internal" | base64 -d)" \
			--from-literal=GAME_TICKET_SECRET="$(printf '%s' "$ticket" | base64 -d)" \
			--dry-run=client -o yaml | k apply -f - >/dev/null
		k -n "${NAMESPACE}-workerd" rollout restart deployment/workerd >/dev/null 2>&1 || true
	fi
else
	echo "mobpit setup: docker is required to build mobpit-cells:local for WorkerdStack" >&2
	exit 1
fi
