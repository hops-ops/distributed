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

# The audio guest is import-free. The worklet can instantiate it without
# WebGPU, wasm-bindgen or a JS environment on the audio thread.
cargo build --locked --release --target wasm32-unknown-unknown -p mobpit_audio

# Bake the native material library once. No image decoder or unselected
# material maps need to travel in the WebAssembly renderer.
packs="$PWD/target/materials"
cargo run --release --locked --manifest-path ../../../Cargo.toml \
	-p distributed_game_world --features bake --example bake_materials -- \
	--gpu --size 192 --out "$packs"
cargo run --release --locked --manifest-path ../../../Cargo.toml \
	-p distributed_game_world --features bake --example bake_garden -- "$packs/garden.png"

# Developer-only shared Fox. The live habitats path never fetches this file.
mkdir -p ../client/public/characters
cp ../../../distributed_game_three/assets/fox.glb ../client/public/characters/fox.glb
cp ../../../distributed_game_three/assets/FOX.md ../client/public/characters/FOX.md

# The authenticated host loads the same renderer module as the standalone page.
dest=../sveltekit/static/mobpit-renderer
mkdir -p "$dest"
cp ../client/public/mobpit-renderer/mobpit_renderer{.js,_bg.wasm} "$dest/"

# Node ships the encoder. Neither the studio nor a texture baker is needed.
node vesper/bundle.mjs target/vesper-v3.zst ../client/public/mobpit-renderer

# The world generator includes MIT-licensed algorithms ported to Rust/WGSL.
for dir in ../client/public/mobpit-renderer "$dest"; do
	cp LICENSE FPS-LAB-LICENSE.txt ../../../distributed_game_world/THIRD_PARTY_NOTICES.md "$dir/"
	cp audio/sound-worklet.js "${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/mobpit_audio.wasm" "$dir/"
	cp "$packs/garden.png" "$dir/"
	mkdir -p "$dir/materials" "$dir/vesper"
	cp target/vesper-v3.zst "$dir/vesper/"
	cp vesper/{kael.glb,lyra.glb,VESPER-LICENSE.txt,GNM-LICENSE.txt,MESHOPT-LICENSE.txt,THIRD_PARTY_LICENSES.md,README.md} "$dir/vesper/"
	mkdir -p "$dir/vesper/motion"
	cp vesper/motion/sources.json "$dir/vesper/motion/"
	cp "$packs"/{*.rgba,manifest.json} "$dir/materials/"
done
# Synth-6K presets live in the Vite public tree; keep the authenticated host aligned.
mkdir -p ../client/public/synth6k ../sveltekit/static/synth6k
cp -a ../client/vendor/synth-6k/presets ../client/public/synth6k/
cp ../client/vendor/synth-6k/LICENSE ../client/public/synth6k/
cp -a ../client/public/synth6k/. ../sveltekit/static/synth6k/
