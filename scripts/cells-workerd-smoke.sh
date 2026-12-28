#!/usr/bin/env bash
# Start the built tests/celld/worker on workerd and prove /health plus one
# Todo command. Leaves celld paths untouched; this is the workerd live smoke.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
WORKER="$ROOT/tests/celld/worker"
SECRET="${DISTRIBUTED_INTERNAL_SECRET:-test-only-internal-secret-change-me-2026}"
PORT="${WORKERD_HTTP_PORT:-18881}"
PROJECT="$(mktemp -d)"
LOG="$PROJECT/workerd.log"

cleanup() {
	if [[ -n "${pid:-}" ]]; then
		kill "$pid" 2>/dev/null || true
		wait "$pid" 2>/dev/null || true
	fi
	rm -rf "$PROJECT"
}
trap cleanup EXIT

"$ROOT/scripts/workerd.sh" check "${WORKERD_BIN:-}" >/dev/null
test -f "$WORKER/build/worker/shim.mjs" || {
	echo "build tests/celld/worker first: worker-build --release" >&2
	exit 1
}

cp -a "$WORKER/build" "$PROJECT/build"
cp "$WORKER/wrangler.jsonc" "$PROJECT/wrangler.jsonc"
printf 'DISTRIBUTED_INTERNAL_SECRET=%s\nOUTBOX_DRAIN_INTERVAL_MS=5000\n' "$SECRET" >"$PROJECT/.dev.vars"

CELLS_RUNTIME=workerd "$ROOT/scripts/cells-serve.sh" "$PROJECT" 127.0.0.1 "$PORT" "$PROJECT/state" >"$LOG" 2>&1 &
pid=$!

ok=0
for _ in $(seq 1 80); do
	if curl -fsS "http://127.0.0.1:$PORT/health" >/dev/null 2>&1; then
		ok=1
		break
	fi
	if ! kill -0 "$pid" 2>/dev/null; then
		echo "workerd exited before becoming healthy" >&2
		tail -40 "$LOG" >&2
		exit 1
	fi
	sleep 0.25
done
if [[ "$ok" != "1" ]]; then
	echo "workerd not healthy at http://127.0.0.1:$PORT/health" >&2
	tail -40 "$LOG" >&2
	exit 1
fi

CELLS_URL="http://127.0.0.1:$PORT" \
CELLD_URL="http://127.0.0.1:$PORT" \
DISTRIBUTED_INTERNAL_SECRET="$SECRET" \
	"$ROOT/scripts/expect-tests-passed.sh" 4 \
	cargo test --manifest-path "$ROOT/Cargo.toml" --test services celld:: -- --ignored --nocapture

echo "workerd cells smoke passed"
