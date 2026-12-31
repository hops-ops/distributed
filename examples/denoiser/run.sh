#!/usr/bin/env bash
# Build the demo, serve it, and optionally run the browser checks.
set -euo pipefail
cd "$(dirname "$0")"

cmd=${1:-serve}

build() {
  if ! command -v wasm-pack >/dev/null 2>&1; then
    cargo install wasm-pack --locked
  fi
  rustup target add wasm32-unknown-unknown >/dev/null
  wasm-pack build --release --target web --out-dir web/pkg --out-name denoiser_demo
}

serve() {
  build
  echo "Open http://localhost:8788/web/"
  python3 -m http.server 8788
}

case "$cmd" in
  build) build ;;
  serve) serve ;;
  test)
    build
    node test.mjs
    ;;
  bench)
    # Native 1080p timing. On a MacBook this is Metal. Software adapters are labelled.
    cargo run --release --bin denoiser-bench -- --shadows
    cargo run --release --bin denoiser-bench -- --reflections
    ;;
  *)
    echo "usage: $0 [build|serve|test|bench]" >&2
    exit 2
    ;;
esac
