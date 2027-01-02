#!/usr/bin/env bash
#   ./run.sh mobpit         Signed-in Mob Pit on WebGPU, http://localhost:5573/
#                           Requires REDIS_URL. Builds the renderer, starts
#                           celld, game services, and the SvelteKit app.
#   ./run.sh street         Same signed-in game with a Coppercross link
#                           (also accepts the older sparring shortcut)
#   ./run.sh leaderboard    Standalone board demo
#   ./run.sh gen            generate client/src/generated/<surface>/ from the
#                           Rust surfaces (`distributed game-manifest` +
#                           `distributed game-client`) and compile each
#                           surface's `#[predict]` step and `#[game_pure]`
#                           functions to <surface>/wasm/<surface>.wasm
#                           (`distributed game-wasm`, stamped so an unchanged
#                           module is not rebuilt). Generated clients are
#                           build outputs, gitignored, never checked in;
#                           `gen --check` generates, then verifies a fresh
#                           generation matches it (determinism)
#   ./run.sh build          build what Mob Pit on Hops local loads from this
#                           checkout (JS SDK, WebAssembly, cells worker);
#                           the Environment's setup runs it (.gitops/local)
#   ./run.sh replay         local WebGPU viewer without a server or cells
#                           builds the renderer on first use, then reuses it
#                           (./run.sh replay --build refreshes it)
#   ./run.sh test-render    build and check lighting, motion, visibility and
#                           a live recording through the headless viewer
#   ./run.sh test-streaming  build local SDK and run the headless Mob Pit
#                            three-rs-wasm WebGPU doorway and arrival tests
#   ./run.sh smoke          every demo's smoke tests (Rust bots + headless JS,
#                           generated clients checked, SvelteKit headless)
#   ./run.sh list           demos this script knows
#
# REDIS_URL is required for Mob Pit and smoke. Local ports are
# GAME_DEMOS_PORT (2967), SVELTEKIT_PORT (5573), MOBPIT_SERVICE_PORT
# (game port + 2) and CELLD_PORT (game port + 3). Use the pinned celld
# and worker-build 0.8.7. MOBPIT_DATA_DIR sets the base for local state.
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO="$(cd "$HERE/../.." && pwd)"
SERVER="$HERE/server"
CLIENT="$HERE/client"
SVELTEKIT="$HERE/sveltekit"
BIN="$SERVER/target/debug/game-demos"
SERVICE_BIN="$SERVER/target/debug/mobpit-service"
CELLS="$HERE/cells"
DEMOS=(mobpit leaderboard)
export MOBPIT_DATA_DIR="${MOBPIT_DATA_DIR:-$HERE/.data/mobpit}"
# Game surfaces with a generated client (`game_demos::<surface>::game_surface`);
# the leaderboard page uses Mob Pit's.
SURFACES=(mobpit)
CLI="$REPO/target/debug/distributed"

log() { printf '\033[1;36m[demos]\033[0m %s\n' "$*"; }

ensure_sdk() {
	# The client depends on the local SDK build (file:../../../js).
	if [[ ! -d "$REPO/js/node_modules" ]]; then
		log "installing js SDK dependencies"
		(cd "$REPO/js" && npm ci --no-audit --no-fund)
	fi
	local marker="$REPO/js/dist/game/index.js"
	if [[ ! -f "$marker" ]] || [[ -n "$(find "$REPO/js/src" -newer "$marker" -name '*.ts' -print -quit)" ]]; then
		log "building js SDK"
		(cd "$REPO/js" && npm run build >/dev/null)
	fi
}

ensure_client() {
	local stamp="$CLIENT/node_modules/.package-lock.json"
	if [[ ! -f "$stamp" ]] || [[ "$CLIENT/package-lock.json" -nt "$stamp" ]]; then
		log "installing client dependencies (npm ci)"
		(cd "$CLIENT" && npm ci --no-audit --no-fund)
	fi
}

ensure_sveltekit() {
	local stamp="$SVELTEKIT/node_modules/.package-lock.json"
	if [[ ! -f "$stamp" ]] || [[ "$SVELTEKIT/package-lock.json" -nt "$stamp" ]]; then
		log "installing SvelteKit demo dependencies (npm ci)"
		(cd "$SVELTEKIT" && npm ci --no-audit --no-fund)
	fi
}

# ensure_celld: resolve CELLD_BIN (the pinned celld, `.celld-version`) and
# CELLD_ESBUILD. scripts/celld.sh prints the upgrade command on a mismatch.
ensure_celld() {
	CELLD_BIN="$("$REPO/scripts/celld.sh" check "${CELLD_BIN:-}")" || exit 1
	if [[ -z "${CELLD_ESBUILD:-}" ]]; then
		ensure_client
		CELLD_ESBUILD="$CLIENT/node_modules/.bin/esbuild"
	fi
	export CELLD_BIN CELLD_ESBUILD
}

# ensure_cells: build the demos' cells worker (examples/game/cells) when its
# sources changed.
ensure_cells() {
	local marker="$CELLS/build/worker/shim.mjs"
	if [[ ! -f "$marker" ]] || [[ -n "$(find "$CELLS/src" "$CELLS/Cargo.toml" "$SERVER/crawler" "$SERVER/rooms" "$SERVER/sim" "$SERVER/tiers" "$REPO/src" "$REPO/distributed_game/src" "$REPO/distributed_game_world/src" -newer "$marker" -name '*.rs' -print -quit 2>/dev/null)" ]] ||
		[[ "$CELLS/Cargo.toml" -nt "$marker" ]]; then
		command -v worker-build >/dev/null || {
			echo "worker-build not found: cargo install worker-build --version 0.8.7 --locked" >&2
			exit 1
		}
		log "building the demos' cells worker (worker-build)"
		(cd "$CELLS" && worker-build --release >/dev/null)
	fi
}

# kill_tree <pid>: stop a process and every descendant (celld dev starts its
# node in a session of its own, so collect the tree while the root is stopped).
kill_tree() {
	local root="$1" pids=() frontier=("$1") next pid
	kill -STOP "$root" 2>/dev/null || return 0
	while ((${#frontier[@]})); do
		next=()
		for pid in "${frontier[@]}"; do
			pids+=("$pid")
			while read -r child; do next+=("$child"); done < <(pgrep -P "$pid" 2>/dev/null || true)
		done
		frontier=("${next[@]+"${next[@]}"}")
	done
	kill -KILL "${pids[@]}" 2>/dev/null || true
}

# warn_celld_state <state dir>: a `celld dev` state only grows (celld keeps
# every write; epoch GC stalls rooms while it runs). Past a few hundred
# cells or ~100 MB, rooms drop ticks and a restart takes minutes (a
# 255-cell, 216 MB state never became ready) to answer (client/tests/mobpit-soak-headless.test.mjs). Say so and how
# to reset; never reset on its own.
warn_celld_state() {
	local state="$1" cells=0 mb=0
	[[ -d "$state/runtime" ]] && cells=$(find "$state/runtime" -mindepth 1 -maxdepth 1 | wc -l | tr -d ' ')
	[[ -f "$state/objects.sqlite3" ]] && mb=$(($(wc -c <"$state/objects.sqlite3") / 1048576))
	if ((cells > ${CELLD_STATE_WARN_CELLS:-500} || mb > ${CELLD_STATE_WARN_MB:-100})); then
		printf '\033[1;33m[demos]\033[0m celld dev state is large (%s cells, %s MB): rooms may stutter and a restart\n' "$cells" "$mb"
		printf '        can take minutes. Reset it (local rooms, players and progress on celld are lost):\n'
		printf '        rm -rf %q\n' "$state"
	fi
}

# start_celld <project> <port> <relay port>: `celld dev` with the cells
# worker in <project> (its state persists in <project>/.celld/dev), relaying
# the outbox Queue to the game server on <relay port>. Sets CELLD_PID,
# CELLD_URL and DISTRIBUTED_INTERNAL_SECRET (persisted in the project).
# CELLD_EXTRA_VARS (newline-terminated `KEY=value` lines) adds worker vars.
start_celld() {
	local project="$1" port="$2" relay_port="$3"
	ensure_celld
	ensure_cells
	warn_celld_state "$project/.celld/dev"
	mkdir -p "$project"
	rm -rf "$project/build"
	cp -R "$CELLS/build" "$project/build"
	cp "$CELLS/wrangler.jsonc" "$project/wrangler.jsonc"
	if [[ ! -s "$project/internal-secret" ]]; then
		(umask 077 && printf 'test-only-%s' "$(od -An -N24 -tx1 /dev/urandom | tr -d ' \n')" >"$project/internal-secret")
	fi
	DISTRIBUTED_INTERNAL_SECRET="$(cat "$project/internal-secret")"
	printf 'DISTRIBUTED_INTERNAL_SECRET=%s\nCELLD_QUEUE_RELAY_URL=http://127.0.0.1:%s/internal/celld-queue/relay\n%s' \
		"$DISTRIBUTED_INTERNAL_SECRET" "$relay_port" "${CELLD_EXTRA_VARS:-}" >"$project/.dev.vars"
	log "starting celld dev on :$port ($("$CELLD_BIN" --version 2>/dev/null | grep '^celld ' | head -1); state in $project/.celld/dev)"
	# One node: no ownership balancing (its sampler walks every cell).
	CELLD_REBALANCE_INTERVAL_MS="${CELLD_REBALANCE_INTERVAL_MS:-0}" RUST_LOG=warn "$CELLD_BIN" dev "$project" --host 127.0.0.1 --port "$port" --no-watch --logs >"$project/celld.log" 2>&1 &
	CELLD_PID=$!
	CELLD_URL="http://127.0.0.1:$port"
	for _ in $(seq 1 300); do
		curl -fsS "$CELLD_URL/health" >/dev/null 2>&1 && break
		if ! kill -0 "$CELLD_PID" 2>/dev/null; then
			tail -20 "$project/celld.log"
			echo "celld dev failed to start" >&2
			exit 1
		fi
		sleep 0.2
	done
	curl -fsS "$CELLD_URL/health" >/dev/null || { tail -20 "$project/celld.log"; echo "celld dev not ready" >&2; exit 1; }
	export CELLD_URL DISTRIBUTED_INTERNAL_SECRET
}

ensure_server() {
	log "building game-demos server"
	cargo build --quiet --manifest-path "$SERVER/Cargo.toml"
}

ensure_cli() {
	log "building distributed CLI"
	cargo build --quiet --manifest-path "$REPO/Cargo.toml" -p distributed_cli --bin distributed
}

# gen [--check]: GameSurface JSON from each Rust surface export → typed
# TypeScript in client/src/generated/<surface>/, then the surface's predicted
# step and pure functions → <surface>/wasm/<surface>.wasm. All of it is a
# build output (gitignored), so it cannot drift from the Rust. `--check`
# then re-runs `game-client --check` against what was just written: a
# determinism check, never a comparison with git.
gen() {
	local check="${1:-}"
	ensure_cli
	local tmp status=0
	tmp="$(mktemp -d "${TMPDIR:-/tmp}/game-surfaces.XXXXXX")"
	for surface in "${SURFACES[@]}"; do
		"$CLI" game-manifest --manifest-path "$SERVER/Cargo.toml" \
			--entrypoint "game_demos::$surface::game_surface" --out "$tmp/$surface.json" &&
			"$CLI" game-client --manifest "$tmp/$surface.json" \
				--out "$CLIENT/src/generated/$surface" &&
			{ [[ "$check" != --check ]] || "$CLI" game-client --manifest "$tmp/$surface.json" \
				--out "$CLIENT/src/generated/$surface" --check; } &&
			wasm_for "$tmp/$surface.json" "$surface" ||
			status=1
	done
	rm -rf "$tmp"
	return "$status"
}

# wasm_for <surface.json> <surface>: compile the surface's `#[predict]` step
# and `#[game_pure]` functions (if it declares any) next to its generated
# client.
wasm_for() {
	grep -q -e '"predict"' -e '"pures"' "$1" || return 0
	"$CLI" game-wasm --manifest "$1" --manifest-path "$SERVER/Cargo.toml" \
		--out "$CLIENT/src/generated/$2" >/dev/null
}

# ensure_generated: the typed game clients and every WASM module the pages
# load, from the Rust surfaces (build outputs; the stamps make this quick when
# nothing changed).
ensure_generated() {
	log "generating game clients; compiling predicted steps and pure functions to WebAssembly"
	gen
}

# dev_secret <dir> [name]: a dev secret persisted in <dir>/<name> (default
# dev-ticket-secret: the ticket secret; Mob Pit's services read the same
# file). Persisted so a returning browser is the same player after a
# restart: its guest token (or session cookie) still verifies.
dev_secret() {
	local file="$1/${2:-dev-ticket-secret}"
	mkdir -p "$1"
	if [[ ! -s "$file" ]]; then
		(umask 077 && od -An -N32 -tx1 /dev/urandom | tr -d ' \n' >"$file")
	fi
	cat "$file"
}

# These resources live for the script, not just the launcher function.
# Arm cleanup before starting celld so startup failures also release it.
arm_demo_cleanup() {
	DEMO_SERVER_PID=""
	DEMO_LOG_FILE=""
	CELLD_PID=""
	trap cleanup_demo EXIT
	trap 'exit 130' INT
	trap 'exit 143' TERM
}

cleanup_demo() {
	trap - EXIT
	trap '' INT TERM
	if [[ -n "$DEMO_SERVER_PID" ]]; then
		kill "$DEMO_SERVER_PID" 2>/dev/null || true
		wait "$DEMO_SERVER_PID" 2>/dev/null || true
	fi
	if [[ -n "$CELLD_PID" ]]; then
		kill_tree "$CELLD_PID" || true
	fi
	if [[ -n "$DEMO_LOG_FILE" ]]; then
		rm -f "$DEMO_LOG_FILE" || true
	fi
}

run_leaderboard() {
	local port="${GAME_DEMOS_PORT:-2567}"
	local client_port="${GAME_DEMOS_CLIENT_PORT:-5173}"
	ensure_sdk
	ensure_client
	ensure_server
	ensure_generated
	local secret
	secret="$(dev_secret "$MOBPIT_DATA_DIR")"
	arm_demo_cleanup
	CELLD_EXTRA_VARS="GAME_TICKET_SECRET=$secret"$'\n'"CELLD_ZONE_NODE=celld-dev"$'\n'
	start_celld "$MOBPIT_DATA_DIR/celld" "${CELLD_PORT:-$((port + 3))}" "$port"
	ROOMS_URLS="$CELLD_URL"
	DEMO_LOG_FILE="$(mktemp -t game-demos.XXXXXX)"
	local admin
	admin="$(dev_secret "$MOBPIT_DATA_DIR" admin-secret)"
	# The services' gateway routes `/zones/{room}` to celld; Vite proxies game traffic to it only.
	DISTRIBUTED_GAME_SECRET="$secret" DG_DEMO_ADMIN_SECRET="$admin" "$BIN" mobpit --dev --port "$port" \
		--data-dir "$MOBPIT_DATA_DIR" --celld-url "$CELLD_URL" --zones-origin "$ROOMS_URLS" >"$DEMO_LOG_FILE" 2>&1 &
	DEMO_SERVER_PID=$!
	wait_listening "$DEMO_LOG_FILE" "$DEMO_SERVER_PID" "game-demos mobpit"
	sed -n '2p' "$DEMO_LOG_FILE"
	echo
	log "open  http://localhost:$client_port/leaderboard/   (gateway + services :$port, rooms on celld ${ROOMS_URLS}; dev routes ON — local only)"
	echo
	cd "$CLIENT"
	GAME_DEMOS_SERVER="http://127.0.0.1:$port" GAME_DEMOS_CLIENT_PORT="$client_port" npx vite
}

wait_listening() {
	local log_file="$1" pid="$2" what="$3"
	for _ in $(seq 1 100); do
		grep -q '^LISTENING' "$log_file" && return 0
		if ! kill -0 "$pid" 2>/dev/null; then
			cat "$log_file"
			echo "$what failed to start" >&2
			exit 1
		fi
		sleep 0.1
	done
}

# api_keys: an ES256 key pair for the SvelteKit server's read-model Bearer
# tokens — sets API_SIGNING_JWK (private, for the UI) and API_JWKS (public,
# for mobpit-service). Fresh per run; nothing is written to disk.
api_keys() {
	local keys
	keys="$(node -e '
		const { generateKeyPairSync, randomBytes } = require("node:crypto");
		const { privateKey, publicKey } = generateKeyPairSync("ec", { namedCurve: "P-256" });
		const kid = randomBytes(8).toString("hex");
		const priv = { ...privateKey.export({ format: "jwk" }), kid, alg: "ES256" };
		const pub = { ...publicKey.export({ format: "jwk" }), kid, alg: "ES256", use: "sig" };
		process.stdout.write(JSON.stringify(priv) + "\n" + JSON.stringify({ keys: [pub] }));
	')"
	API_SIGNING_JWK="$(sed -n 1p <<<"$keys")"
	API_JWKS="$(sed -n 2p <<<"$keys")"
}

# require_redis: the SvelteKit demo's leaderboard is the Redis board the
# zone server writes and mobpit-service serves (REDIS_URL).
require_redis() {
	if [[ -z "${REDIS_URL:-}" ]]; then
		echo "REDIS_URL is required: the SvelteKit leaderboard is the Redis board" >&2
		echo "  (docker compose up -d redis at the repo root, then REDIS_URL=redis://127.0.0.1:6379)" >&2
		exit 1
	fi
}

# The SvelteKit demo: the Mob Pit zone server (publishing Crawler domain
# events and board change notices to a SQLite bus, kills into the Redis
# boards), then `distributed dev server/`, which generates the
# `$distributed` GraphQL client, runs mobpit-service (the player_stats read
# model and the Redis boards, GraphQL @live) and `vite dev` (the Vite plugin
# also generates src/lib/generated/mobpit and its WASM on start and on Rust
# changes).
run_mobpit() {
	require_redis
	local port="${GAME_DEMOS_PORT:-2967}"
	local ui_port="${SVELTEKIT_PORT:-5573}"
	local service_port="${MOBPIT_SERVICE_PORT:-$((port + 2))}"
	local data="${MOBPIT_DATA_DIR%/}-sveltekit"
	ensure_sdk
	ensure_sveltekit
	ensure_client
	"$HERE/renderer/build.sh"
	ensure_server
	ensure_cli
	# Build and stamp the generated game client before the Vite readiness clock.
	# Match the Vite plugin's incremental release default for development WASM.
	log "generating SvelteKit game client and WASM"
	(
		cd "$SVELTEKIT"
		if [[ -z "${CARGO_INCREMENTAL+x}" && -z "${CARGO_PROFILE_RELEASE_INCREMENTAL+x}" ]]; then
			export CARGO_PROFILE_RELEASE_INCREMENTAL=true
		fi
		# Use the same CLI directly as distributed dev. Nesting the manifest
		# build under cargo run changes CARGO_MANIFEST_DIR and invalidates
		# native dependencies again during the UI readiness check.
		npm run games -- --cli "$CLI"
	)
	mkdir -p "$data"
	local secret
	secret="$(dev_secret "$data")"
	arm_demo_cleanup
	CELLD_EXTRA_VARS="GAME_TICKET_SECRET=$secret"$'\n'"CELLD_ZONE_NODE=celld-dev"$'\n'
	start_celld "$data/celld" "${CELLD_PORT:-$((port + 3))}" "$port"
	ROOMS_URLS="$CELLD_URL"
	DEMO_LOG_FILE="$(mktemp -t game-demos-sveltekit.XXXXXX)"
	DISTRIBUTED_GAME_SECRET="$secret" "$BIN" mobpit --port "$port" --celld-url "$CELLD_URL" \
		--data-dir "$data" --projection-bus "sqlite:$data/bus.db" \
		--redis-url "$REDIS_URL" >"$DEMO_LOG_FILE" 2>&1 &
	DEMO_SERVER_PID=$!
	wait_listening "$DEMO_LOG_FILE" "$DEMO_SERVER_PID" "game-demos mobpit"
	api_keys
	echo
	log "open  http://localhost:$ui_port/${1:-}   (sign in with any username; rooms on celld ${ROOMS_URLS}, services :$port, read model :$service_port; dev sign-in — local only)"
	echo
	# mobpit-service (the lifecycle's runtime) and the UI share these.
	BIND="127.0.0.1:$service_port" UI_PORT="$ui_port" \
		DATABASE_URL="sqlite:$data/service.db?mode=rwc" MOBPIT_BUS_URL="sqlite:$data/bus.db" \
		MOBPIT_API_ISSUER=mobpit-sveltekit MOBPIT_API_AUDIENCE=mobpit-service \
		MOBPIT_API_JWKS="$API_JWKS" MOBPIT_API_SIGNING_JWK="$API_SIGNING_JWK" \
		MOBPIT_PROTOCOL_KEY="$(od -An -N32 -tx1 /dev/urandom | tr -d ' \n')" \
		MOBPIT_UI_ORIGINS="http://localhost:$ui_port,http://127.0.0.1:$ui_port" \
		MOBPIT_GRAPHQL_URL="http://127.0.0.1:$service_port/graphql" \
		GAME_DEV_AUTH=1 AUTH_SECRET="${AUTH_SECRET:-$(dev_secret "$data" auth-secret)}" \
		GAME_TICKET_SECRET="$secret" GAME_ZONES_URL="$(echo "$ROOMS_URLS" | sed 's#http://#ws://#g')" \
		"$CLI" dev "$SERVER"
}

# Run "$@" (a test step). With GAME_DIAG_DIR set (CI), its output is also
# appended to $GAME_DIAG_DIR/<name>.log, which the workflow uploads only
# when the job fails; unset, the output is left alone (a TTY keeps its
# reporter).
keep_output() {
	local name="$1"
	shift
	if [[ -z "${GAME_DIAG_DIR:-}" ]]; then
		"$@"
		return
	fi
	mkdir -p "$GAME_DIAG_DIR"
	"$@" 2>&1 | tee -a "$GAME_DIAG_DIR/$name.log"
}

smoke() {
	ensure_sdk
	ensure_client
	# The celld-backed tests start their own `celld dev` (CELLD_BIN) on
	# the cells worker.
	ensure_celld
	ensure_cells
	# The SvelteKit test's leaderboard is the Redis board. Only that test gets
	# REDIS_URL: the other demos' tests expect their in-memory boards.
	require_redis
	local sveltekit_redis="$REDIS_URL"
	unset REDIS_URL
	log "generating game clients (deterministic); predicted steps and pure functions compiled to WASM"
	gen --check
	log "checking Mob Pit water passages against the generated prediction and terrain"
	(cd "$CLIENT" && npm run --silent test:water)
	log "server: fmt, clippy, tests (bots smoke)"
	cargo fmt --manifest-path "$SERVER/Cargo.toml" --check -p game_demos -p game_sim -p mobpit_crawler -p mobpit_service -p mobpit_rooms -p mobpit_tiers
	cargo fmt --manifest-path "$CELLS/Cargo.toml" --check
	cargo clippy --quiet --manifest-path "$SERVER/Cargo.toml" --workspace --all-targets -- -D warnings
	cargo clippy --quiet --manifest-path "$CELLS/Cargo.toml" --target wasm32-unknown-unknown -- -D warnings
	cargo test --quiet --manifest-path "$SERVER/Cargo.toml" --workspace
	cargo build --quiet --manifest-path "$SERVER/Cargo.toml" --workspace --bins
	local pkg="$REPO/distributed_game_babylon"
	local renderer_stamp="$pkg/node_modules/.package-lock.json"
	if [[ ! -f "$renderer_stamp" || "$pkg/package-lock.json" -nt "$renderer_stamp" ]]; then
		log "installing Babylon renderer dependencies (npm ci)"
		(cd "$pkg" && npm ci --no-audit --no-fund)
	fi
	log "Babylon renderer: type-check and unit tests"
	(cd "$REPO/distributed_game_babylon" && npm run --silent quality)
	log "client: type-check, build, tests (WASM steps + pure functions exact match, headless SDK)"
	(cd "$CLIENT" && npm run --silent check && npx vite build --logLevel warn)
	client_tests() (cd "$CLIENT" && GAME_DEMOS_BIN="$BIN" npm test --silent)
	keep_output client-tests client_tests
	# Both browser suites use the same Playwright version. Install before
	# the first launch, including on a fresh local checkout.
	(cd "$CLIENT" && npx playwright install chromium >/dev/null)
	log "Mob Pit: build three-rs-wasm for the WebGPU doorway tests and signed-in host"
	"$HERE/renderer/build.sh"
	arrival_tests() (cd "$CLIENT" && GAME_DEMOS_BIN="$BIN" npm run --silent test:arrival)
	keep_output arrival-tests arrival_tests
	log "sveltekit: game client generated (deterministic); distributed build (GraphQL client, svelte-check, vite build + game codegen/WASM); headless Playwright"
	ensure_sveltekit
	ensure_client
	ensure_cli
	(cd "$SVELTEKIT" && node scripts/games.mjs --check)
	local build_log
	build_log="$(mktemp -t game-demos-build.XXXXXX)"
	"$CLI" build "$SERVER" >"$build_log" 2>&1 || { cat "$build_log"; rm -f "$build_log"; exit 1; }
	rm -f "$build_log"
	sveltekit_tests() (cd "$SVELTEKIT" && REDIS_URL="$sveltekit_redis" GAME_DEMOS_BIN="$BIN" MOBPIT_SERVICE_BIN="$SERVICE_BIN" npm test --silent)
	keep_output sveltekit-tests sveltekit_tests
	log "smoke OK"
}

case "${1:-}" in
	build)
		ensure_sdk
		ensure_client
		ensure_generated
		ensure_cells
		"$HERE/renderer/build.sh"
		;;
	replay)
		ensure_sdk
		ensure_client
		# Replays load only the renderer and SDK. No game bindings,
		# worker-build, gateway, Redis or local credentials are needed.
		assets="$CLIENT/public/mobpit-renderer"
		if [[ "${2:-}" == --build || ! -s "$assets/vesper/vesper-v3.zst" ||
			! -s "$assets/materials/manifest.json" || ! -s "$assets/garden.png" ||
			! -s "$assets/mobpit_renderer.js" || ! -s "$assets/mobpit_renderer_bg.wasm" ]]; then
			"$HERE/renderer/build.sh"
		else
			log "using the existing WebGPU build (run.sh replay --build to refresh)"
		fi
		cd "$CLIENT"
		log "open  http://localhost:${GAME_DEMOS_CLIENT_PORT:-5173}/mobpit/replay/"
		GAME_DEMOS_REPLAY=1 GAME_CODEGEN=external exec ./node_modules/.bin/vite
		;;
	test-streaming | test-render)
		# Use the same checkout as the game client. Each browser test starts
		# its own celld and gateway with temporary data and an in-memory board.
		unset REDIS_URL
		ensure_sdk
		ensure_client
		ensure_celld
		ensure_cells
		ensure_server
		ensure_generated
		(cd "$CLIENT" && npm run build:renderer && GAME_DEMOS_BIN="$BIN" npm run "test:${1#test-}")
		;;
	smoke) smoke ;;
	gen) gen "${2:-}" ;;
	street | sparring)
		if (( $# != 1 )); then echo "usage: ./run.sh $1" >&2; exit 2; fi
		run_mobpit 'pit?fight=street'
		;;
	mobpit | leaderboard)
		if (( $# != 1 )); then echo "usage: ./run.sh $1" >&2; exit 2; fi
		"run_$1"
		;;
	list) printf '%s\n' "${DEMOS[@]}" ;;
	"" | -h | --help | help) awk 'NR > 1 && /^#/ { sub(/^# ?/, ""); print; next } NR > 1 { exit }' "$0" ;;
	*) echo "unknown demo '$1' (known: ${DEMOS[*]})" >&2; exit 2 ;;
esac
