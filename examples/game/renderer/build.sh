#!/usr/bin/env bash
# Build the Mob Pit WebGPU renderer into the Vite client's public folder.
# The default `npm run check` / `vite build` do not run this. Smoke builds
# it before the doorway tests. Rust 1.100.1 comes from rust-toolchain.toml in this directory.
set -euo pipefail
cd "$(dirname "$0")"

if ! command -v wasm-pack >/dev/null 2>&1; then
	cargo install wasm-pack --locked
fi
rustup target add wasm32-unknown-unknown --toolchain 1.100.1

wasm-pack build --release --target web \
	--out-dir ../client/public/mobpit-renderer \
	--out-name mobpit_renderer

# The authenticated host loads the same renderer module as the standalone page.
dest=../sveltekit/static/mobpit-renderer
mkdir -p "$dest"
cp ../client/public/mobpit-renderer/mobpit_renderer{.js,_bg.wasm} "$dest/"
