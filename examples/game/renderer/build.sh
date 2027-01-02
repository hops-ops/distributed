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

# The authenticated host loads the same renderer module as the standalone page.
dest=../sveltekit/static/mobpit-renderer
mkdir -p "$dest"
cp ../client/public/mobpit-renderer/mobpit_renderer{.js,_bg.wasm} "$dest/"

# Node ships the encoder. Neither the studio nor a texture baker is needed.
# A model wears its photographed skin and fabric sets in the bundle, the only
# form that is published. The checked-in GLBs are its sources.
models=()
for name in kael lyra; do
	model=vesper/$name.glb
	sets=()
	[[ -f vesper/skin/$name/albedo.jpg ]] && sets+=("skin=vesper/skin/$name")
	for set in vesper/fabric/"$name"/*/; do
		[[ -f ${set}albedo.jpg ]] && sets+=("$(basename "$set")=$set")
	done
	if ((${#sets[@]})); then
		node vesper/attach.mjs "$model" "target/$name.glb" "${sets[@]}"
		model=target/$name.glb
	fi
	models+=("$model")
done
node vesper/bundle.mjs target/vesper-v3.zst "${models[@]}" ../client/public/mobpit-renderer

# The world generator includes MIT-licensed algorithms ported to Rust/WGSL.
for dir in ../client/public/mobpit-renderer "$dest"; do
	cp LICENSE FPS-LAB-LICENSE.txt ../../../distributed_game_world/THIRD_PARTY_NOTICES.md "$dir/"
	cp ../../../distributed_game_denoiser/LICENSE-DENOISER "$dir/"
	cp ../../../distributed_game_denoiser/NOTICE "$dir/DENOISER-NOTICE"
	cp audio/sound-worklet.js "${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/mobpit_audio.wasm" "$dir/"
	cp "$packs/garden.png" "$dir/"
	mkdir -p "$dir/materials" "$dir/vesper"
	cp target/vesper-v3.zst "$dir/vesper/"
	rm -f "$dir"/vesper/{kael,lyra}.glb # published by earlier builds
	cp vesper/{VESPER-LICENSE.txt,GNM-LICENSE.txt,MESHOPT-LICENSE.txt,THIRD_PARTY_LICENSES.md,README.md} "$dir/vesper/"
	mkdir -p "$dir/vesper/motion/sparring"
	cp vesper/motion/sources.json "$dir/vesper/motion/"
	cp vesper/motion/sparring/{inputs,sources}.json "$dir/vesper/motion/sparring/"
	cp "$packs"/{*.rgba,manifest.json} "$dir/materials/"
done

# Ambient wildlife: animaJS and three.js at pinned revisions, fetched once
# into a cache outside the checkout.
node fauna/bundle.mjs ../client/public/mobpit-renderer "$dest"
