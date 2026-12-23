# Caldera material authoring in Rust

`distributed_game_world::caldera` ports the material equations and both numerical baking passes of the MIT-licensed Caldera library to native Rust. The default library samples materials independently of graphics APIs and image decoders. The optional `bake` feature adds PNG output and the offline authoring example with PNG/JPEG input.

## Ports

- `caldera/catalog.rs` contains the complete original 24-material `source/catalog.json` metadata, including id, tag, slug, human-readable name and kind, concept-atlas crop, center, repeat, relief amplitude, swatches and notes. `Material::from_key` accepts an id, tag or slug.
- `caldera/core.rs` reproduces `scripts/hash.glsl`, `lattice.glsl`, `color.glsl` and `core.glsl`, including exact wrapping integer PCG hashes, periodic gradient noise, five-band fBm, jittered wrapped Voronoi cells, exact sRGB transfer functions and linear-light pigment mixing.
- `caldera/forms.rs` contains the 24 original material functions from `scripts/forms.glsl`. The Rust equations retain the original pigment, relief, roughness and metalness controls.
- `caldera/patch.rs` ports the photometric detail extraction in `core.glsl` and crop preparation in `sample.py`. It accepts arbitrary tightly packed RGB8 images and an optional top-left crop, constructs the repeat-wrapped mip chain, reads the low-frequency ground at LOD 3.55 and computes the opposed-layout cosine crossfade at three scales. `None` in the sampling APIs is equivalent to a uniform reference patch.
- `caldera/bake.rs` reproduces the first pass's signal clamps, the derivative blend and eight-direction/six-scale horizon approximation in `relief.frag`, and the bit depth/channel conventions in `bake.py`. Height mips retain unquantized floating-point data until the normal and AO pass is complete. The CPU bake partitions independent texels across native threads.

The full source references are available upstream at [Caldera at fdb4531883a0b3e6bc83e0d16bfedba756676626](https://github.com/gokayfem/caldera/tree/fdb4531883a0b3e6bc83e0d16bfedba756676626), with component license notices in `distributed_game_world/THIRD_PARTY_NOTICES.md`. The original reference crops, example textures, Blender studio scene, test-sphere mesh, HTML viewer and film remain upstream. The Rust port covers surface generation and metadata. Image selection and physical depth/material estimates are author-controlled, as in the original. Numerical baking runs on the CPU from the selected image and authored material controls.

## CLI

Create all six maps for selected surfaces with neutral patch conditioning.

```bash
cargo run -p distributed_game_world --release --features bake --example bake_materials -- \
  --material tile --material slate --size 512 --out ./caldera-materials
```

Condition a copper material with an arbitrary concept image and a top-left crop rectangle.

```bash
cargo run -p distributed_game_world --release --features bake --example bake_materials -- \
  --material 2 --concept my-concept.jpg --crop 120,80,256,256 \
  --size 2048 --out ./caldera-materials
```

Use `--list` to print the catalog. Omit the material selection or supply `--all` to bake all 24. Omit `--crop` to use the entire concept image. `--atlas --concept` selects the original catalog rectangles from a matching source atlas. `--depth` optionally replaces the catalog relief amplitude. The default resolution is 2048 × 2048.

The CLI creates a directory per slug containing the six PNGs and `material.json` metadata. All image rows are top-down. BaseColor is RGB8 in sRGB, Normal is RGB16 with OpenGL +Y tangent convention, Height is grayscale16, and Roughness, Metallic and AO are grayscale8. Normal and the four scalar maps are linear data.

## Reusable API

```rust,ignore
use distributed_game_world::caldera::{bake, sample, Material};

let surface = sample(Material::Tile, [0.21, 0.64], None);
let maps = bake(Material::Tile, 512, None)?;
// `maps.write_pngs(...)` is available with the `bake` feature.
```

Supply `Some(&ConceptPatch::from_rgb8(width, height, rgb, crop)?)` to either function to use a concept image. UVs wrap on the unit torus and the texture signal is deterministic. `Material::info()` gives the original relief amplitude and repeat. `sample` returns the clamped floating-point sRGB pigment and scalar signals. `bake` returns packed interleaved `Vec<u8>`/`Vec<u16>` map channels. `bake_with_depth` selects a custom tangent relief amplitude.

## Validation

Native tests cover all catalog entries and equations, periodic samples, finite in-range channels, concept crop validation, patch-response wrapping and influence, all six map dimensions, encoded unit normals, metalness classification, zero-depth relief, row orientation, deterministic output, and PNG bit depths. The planished copper example was reproduced from its tracked 703×351 source chip and compared with all six original 2048² PNGs. The upstream input and six maps are `source/chips/02-hammer.png` and `materials/02-hammer/` at the pinned revision. The comparison used their original 2048² resolution and catalog depth.

| Map | Mean absolute error (normalized) | Maximum absolute error | Correlation |
|---|---:|---:|---:|
| BaseColor | 0.000206 | 0.003922 | 0.999993 |
| Roughness | 0.000040 | 0.003922 | 0.999952 |
| Height | 0.000068 | 0.000473 | 1.000000 |
| Metallic | 0.000017 | 0.003922 | 0.999983 |
| Normal | 0.000040 | 0.000412 | 1.000000 |
| AO | 0.000050 | 0.003922 | 0.999937 |

The RGB8 maximum errors are a single encoded step. The small remaining differences are consistent with CPU/GPU interpolation, mip quantization, floating-point arithmetic and 8/16-bit encoding. Arbitrary non-power-of-two patches use bilinear downsampling with repeat wrapping and quantized RGB8 mips, matching the original sampler's conditioning model. An independent native OpenGL mip comparison confirmed that algorithm closely reproduces the reference crop's mip chain.

## Default WebGPU surfaces

The build also bakes eleven 64² surface layers. Highlands use slate, steppe
uses plaster, forest blends moss over cast stone, and meadow uses cast
stone. Basalt, cedar, tile, brass, leaf, linen and celadon cover the other
surface roles. The first texture array holds sRGB pigment and linear height.
The second holds the tangent normal's X and Y, roughness and occlusion.
The shader reconstructs normal Z and derives metalness from the surface
role. The two mip chains cost 240,284 bytes each before compression.
Independent filtering keeps adjacent roof, masonry and trim details separate.

The larger optional finish replaces masonry alone. Other surfaces keep
their regional colors, texture, and response to rain or snow. A shared
batch carries per-face tags, avoiding a separate draw per material.

## Renderer-ready packs

```bash
cargo run -p distributed_game_world --release --features bake --example bake_materials -- \
  --gpu --size 192 --out ./mobpit-materials
```

GPU mode writes one `<tag>.rgba` file per selected material and a root `manifest.json`, using the same material, concept crop and depth parameters as PNG mode. `Maps::gpu_pack()` returns a `GpuPack` with its square size and raw bytes. `GPU_PACK_REVISION` identifies the binary layout (currently 1).

Each file contains three contiguous, top-down RGBA8 planes with no headers or row padding. A plane occupies `4 * size * size` bytes. Each pack occupies three plane lengths. The first plane's RGB channels use sRGB encoding with linear alpha. The other two planes use linear data formats.

| Plane | R | G | B | A |
|---|---|---|---|---|
| 0 | BaseColor R | BaseColor G | BaseColor B | Normalized height |
| 1 | OpenGL tangent normal X | Normal Y | Normal Z | 255 |
| 2 | Ambient occlusion | Roughness | Metallic | 255 |

The GPU mode quantizes the authored 16-bit height and tangent normal to the nearest 8-bit codes. The original six PNG exports retain their full precision. The manifest records `revision`, `size`, plane formats, colour spaces, byte offsets and channel definitions, with safe catalog tags as unique material IDs. Each material entry includes its file name, display label, original numeric ID and slug, repeat, depth, byte length and optional source crop. A full-catalog 192² export was verified to produce 24 independently usable packs of 442,368 bytes each, with the correct plane boundaries and opaque alpha in the normal and ORM planes. A cropped copper export also retained its concept crop metadata. The packing unit test checks exact channel ordering and quantization against known values.

The renderer build script bakes the 24 packs at 192² and publishes the manifest and packs for the standalone and authenticated WebGPU clients. The WebGPU World panel downloads only its selected finish. The native renderer validates the material ID and all three planes, overrides the masonry channels, and preserves the geometric mesh and original inlay colours. The previous successful finish survives failed downloads and is restored on renderer remount or URL reload. The Babylon fallback uses its regional material.

```bash
cargo test -p distributed_game_world --lib --features bake caldera::
```

The browser coverage is in `examples/game/client/tests/mobpit-habitat-controls-browser.mjs`.
