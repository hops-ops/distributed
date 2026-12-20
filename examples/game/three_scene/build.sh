#!/usr/bin/env bash
# Build the second-consumer scene into the Vite client's public folder.
set -euo pipefail
cd "$(dirname "$0")"

if ! command -v wasm-pack >/dev/null 2>&1; then
	cargo install wasm-pack --locked
fi
rustup target add wasm32-unknown-unknown --toolchain 1.100.1

wasm-pack build --release --target web \
	--out-dir ../client/public/three-scene \
	--out-name three_scene
