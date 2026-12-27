#!/usr/bin/env bash
# Starts a Mob Pit preview: what `examples/game/run.sh mobpit` starts, from
# what the image already built. Three processes, one container:
#
#   celld dev  :2570  the rooms and cells (one node, state in $MOBPIT_DATA_DIR)
#   game-demos :2567  the services' gateway in dev mode; `/zones/{room}` goes
#                     on to celld
#   vite       :5173  the page; proxies game traffic to the gateway
#
# Only :5173 is meant to be reached from outside. The container stops when
# any of the three does, so the pod restarts as a whole.
set -euo pipefail

GAME=/src/examples/game
DATA="${MOBPIT_DATA_DIR:-/data}"
PORT=2567
CELLD_PORT=2570
CLIENT_PORT=5173
CELLD_URL="http://127.0.0.1:$CELLD_PORT"

log() { printf '[preview] %s\n' "$*"; }

# secret <name>: a secret of this preview, made on first start.
secret() {
	local file="$DATA/$1"
	if [[ ! -s "$file" ]]; then
		(umask 077 && od -An -N32 -tx1 /dev/urandom | tr -d ' \n' >"$file")
	fi
	cat "$file"
}

# wait_for <url> <pid> <what>: until the URL answers; fails if the process ends.
wait_for() {
	local url="$1" pid="$2" what="$3"
	for _ in $(seq 1 600); do
		curl -fsS -o /dev/null "$url" 2>/dev/null && return 0
		kill -0 "$pid" 2>/dev/null || { echo "$what stopped while starting" >&2; exit 1; }
		sleep 0.2
	done
	echo "$what did not answer at $url" >&2
	exit 1
}

mkdir -p "$DATA"
ticket="$(secret dev-ticket-secret)"
admin="$(secret admin-secret)"
# The worker relays its outbox to the gateway over loopback only.
internal="test-only-$(secret internal-secret)"

project="$DATA/celld"
mkdir -p "$project"
rm -rf "$project/build"
cp -R "$GAME/cells/build" "$project/build"
cp "$GAME/cells/wrangler.jsonc" "$project/wrangler.jsonc"
printf 'DISTRIBUTED_INTERNAL_SECRET=%s\nCELLD_QUEUE_RELAY_URL=http://127.0.0.1:%s/internal/celld-queue/relay\nGAME_TICKET_SECRET=%s\nCELLD_ZONE_NODE=celld-dev\n' \
	"$internal" "$PORT" "$ticket" >"$project/.dev.vars"

log "starting celld dev on :$CELLD_PORT ($(celld --version 2>/dev/null | grep '^celld ' | head -1))"
CELLD_ESBUILD="$GAME/client/node_modules/.bin/esbuild" CELLD_REBALANCE_INTERVAL_MS=0 RUST_LOG=warn \
	celld dev "$project" --host 127.0.0.1 --port "$CELLD_PORT" --no-watch --logs &
celld_pid=$!
wait_for "$CELLD_URL/health" "$celld_pid" "celld dev"

log "starting the gateway on :$PORT"
DISTRIBUTED_INTERNAL_SECRET="$internal" DISTRIBUTED_GAME_SECRET="$ticket" DG_DEMO_ADMIN_SECRET="$admin" \
	game-demos mobpit --dev --port "$PORT" --data-dir "$DATA" --celld-url "$CELLD_URL" --zones-origin "$CELLD_URL" &
server_pid=$!
for _ in $(seq 1 600); do
	(exec 3<>"/dev/tcp/127.0.0.1/$PORT") 2>/dev/null && break
	kill -0 "$server_pid" 2>/dev/null || { echo "the gateway stopped while starting" >&2; exit 1; }
	sleep 0.2
done

log "starting Vite on :$CLIENT_PORT"
cd "$GAME/client"
# The image generated the typed client; the page host is the preview's
# (MOBPIT_PREVIEW_HOST), which Vite must be told to answer for.
# `::` takes IPv4 and IPv6: the cluster's pods have IPv6 addresses only.
GAME_CODEGEN=external GAME_DEMOS_SERVER="http://127.0.0.1:$PORT" GAME_DEMOS_CLIENT_PORT="$CLIENT_PORT" \
	__VITE_ADDITIONAL_SERVER_ALLOWED_HOSTS="${MOBPIT_PREVIEW_HOST:-}" \
	npx vite --host :: &
vite_pid=$!

trap 'kill "$celld_pid" "$server_pid" "$vite_pid" 2>/dev/null || true' EXIT INT TERM
wait -n "$celld_pid" "$server_pid" "$vite_pid"
echo "a preview process stopped; stopping the container" >&2
exit 1
