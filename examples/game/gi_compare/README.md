# Bounced-light comparison

Isolated experiment for `distributed_game_three`. One Mob Pit-style room,
one camera path, three lighting modes on the same canvas:

- **Baseline** — hemisphere fill and one changing point light. No bounced light.
- **Light probes** — `three-rs-wasm` `light_probe_grid` at
  `e66d38c3fa8d4dfd39464ef38f2b98a950c52f1e`, baked on the GPU.
- **SSGI** — screen-space gather with the gallery demo's two slices and
  eight steps, rebound to this crate's colour, depth and normal targets.

Solstice is a labelled fallback. Its GI volume voxelises that renderer's
own cluster buffers and pins wgpu 30. This crate does not compile Solstice.

The shipping Mob Pit renderer is unchanged.

## Run

```sh
./build.sh
./serve.sh
# open http://127.0.0.1:8765/
```

On a MacBook, or any machine with a real GPU:

```sh
./bench.sh
```

That writes `results/bench.json` and matched viewpoint images. Every timing
names the adapter. Software adapters are labelled and are not real GPU
performance.

## Checks

```sh
cargo test
cargo clippy --all-targets -- -D warnings
cargo clippy --target wasm32-unknown-unknown -- -D warnings
cargo check --target wasm32-unknown-unknown
```

See [RESULTS.md](RESULTS.md) and [third_party/NOTICE.md](third_party/NOTICE.md).
