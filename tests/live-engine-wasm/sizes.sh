#!/usr/bin/env bash
# Build each variant of the spike and print its size in bytes: as rustc links
# it, after wasm-opt, and what gzip and brotli make of that.
#
#   WASM_OPT=/path/to/wasm-opt tests/live-engine-wasm/sizes.sh [profile...]
#
# wasm-pack downloads a wasm-opt into its cache; that one is used if none is
# given. Everything is written under target/live-engine-wasm.
set -euo pipefail
cd "$(dirname "$0")"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/../../target/live-engine-wasm}"
cache="${XDG_CACHE_HOME:-$HOME/.cache}/.wasm-pack"
[ -d "$HOME/Library/Caches/.wasm-pack" ] && cache="$HOME/Library/Caches/.wasm-pack"
wasm_opt="${WASM_OPT:-$(command -v wasm-opt || ls "$cache"/wasm-opt-*/bin/wasm-opt 2>/dev/null | head -1)}"
out="$CARGO_TARGET_DIR/sizes"
mkdir -p "$out"

bytes() { wc -c | tr -d ' '; }

variant() { # name, features, opt-level
	CARGO_PROFILE_RELEASE_OPT_LEVEL="$3" cargo build --quiet --release \
		--target wasm32-unknown-unknown --no-default-features --features "$2"
	local linked="$out/$1.linked.wasm" shipped="$out/$1.wasm"
	cp "$CARGO_TARGET_DIR/wasm32-unknown-unknown/release/live_engine_wasm.wasm" "$linked"
	"$wasm_opt" -Oz --strip-debug --strip-producers --enable-bulk-memory \
		--enable-sign-ext --enable-mutable-globals --enable-nontrapping-float-to-int \
		--enable-reference-types --enable-multivalue "$linked" -o "$shipped"
	printf '%-28s %9s %9s %9s %9s\n' "$1" \
		"$("$wasm_opt" --strip-debug --strip-producers --all-features "$linked" -o - | bytes)" \
		"$(bytes <"$shipped")" \
		"$(gzip -9 -c "$shipped" | bytes)" "$(brotli -q 11 -c "$shipped" | bytes)"
}

printf '%-28s %9s %9s %9s %9s\n' variant linked wasm-opt gzip brotli
for level in "${@:-z}"; do
	variant "json-filter-$level" json "$level"
	variant "json-routing-$level" json,routing "$level"
	variant "json-all-$level" json,routing,lists "$level"
	variant "compact-filter-$level" "" "$level"
	variant "compact-routing-$level" routing "$level"
	variant "compact-lists-$level" lists "$level"
	variant "compact-all-$level" routing,lists "$level"
done
