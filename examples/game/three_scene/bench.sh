#!/usr/bin/env bash
# One command: build the shared character demo, print the GPU adapter, and
# report frame times for 1, 20 and 100 animated Foxes with shadows off and on.
# Software adapters are labelled; those numbers are not real GPU performance.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
CLIENT="$ROOT/examples/game/client"

"$ROOT/examples/game/three_scene/build.sh"

if [[ ! -d "$ROOT/js/node_modules" ]]; then
	(cd "$ROOT/js" && npm ci --no-audit --no-fund)
fi
if [[ ! -f "$ROOT/js/dist/game/vite.js" ]]; then
	(cd "$ROOT/js" && npm run build)
fi
if [[ ! -d "$CLIENT/node_modules" ]]; then
	(cd "$CLIENT" && npm ci --no-audit --no-fund)
fi

cd "$CLIENT"
exec node tests/character-bench.mjs
