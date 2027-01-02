#!/usr/bin/env bash
# Serve a built cells Wrangler project on celld or workerd.
#
#   CELLS_RUNTIME=celld|workerd   default celld
#   scripts/cells-serve.sh <project-dir> <host> <port> [data-dir]
#
# celld: `celld dev` (reads .dev.vars). workerd: `workerd serve` with a
# generated wrangler.json (no_bundle) and --env-file .dev.vars when present.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
project="${1:?project dir}"
host="${2:?host}"
port="${3:?port}"
data="${4:-$project/.cells-state}"
runtime="${CELLS_RUNTIME:-celld}"

case "$runtime" in
celld)
	bin="$("$ROOT/scripts/celld.sh" check "${CELLD_BIN:-}")"
	exec "$bin" dev "$project" --host "$host" --port "$port" --no-watch --logs
	;;
workerd)
	bin="$("$ROOT/scripts/workerd.sh" check "${WORKERD_BIN:-}")"
	node "$ROOT/scripts/cells-wrangler.mjs" "$project/wrangler.jsonc" "$project/wrangler.json"
	mkdir -p "$data"
	# Queue bindings are experimental in this workerd pin.
	args=(serve "$project" --experimental --socket-addr "http=${host}:${port}" --data-dir "$data")
	if [[ -f "$project/.dev.vars" ]]; then
		args+=(--env-file "$project/.dev.vars")
	fi
	exec "$bin" "${args[@]}"
	;;
*)
	echo "CELLS_RUNTIME must be celld or workerd, not '$runtime'" >&2
	exit 1
	;;
esac
