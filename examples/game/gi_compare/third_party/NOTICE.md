# Third-party notices

This experiment links or derives from the following MIT-licensed work.

## three-rs-wasm

- Project: https://github.com/takahirox/three-rs-wasm
- Revision: `e66d38c3fa8d4dfd39464ef38f2b98a950c52f1e`
- Licence: MIT, copyright 2026 three-rs-wasm contributors
- Use: library renderer, `light_probe_grid` bake, MeshStandard / MeshNormal
  materials. The SSGI pass follows the gallery demo
  `gallery/src/browser/ssgi.rs` (two slices, eight steps, temporal blend)
  and rebinds it to this crate's beauty, depth and normal targets.

The MIT licence text is in `LICENSE-three-rs-wasm`.

## Solstice

- Project: https://github.com/SamG-Coder/solstice
- Licence: MIT, copyright 2026 SamG-Coder
- Use: studied for a possible GI slice. No Solstice source is compiled into
  this crate. The fallback comparison uses Solstice's own viewer.

The MIT licence text is in `LICENSE-solstice`.
