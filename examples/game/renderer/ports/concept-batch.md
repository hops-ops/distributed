# Native concept image batch export

Build reusable building assets from local concept images without a game session, browser or GPU. The example uses the same Rust facade analysis, Caldera PBR synthesis, authored house geometry and glTF 2.0 binary exporter as the live concept tools.

From the renderer directory, run the following command with your own image paths.

```sh
cd examples/game/renderer
cargo run --locked --release --example concept_batch -- \
  --out /tmp/my-building-batch --radius 4 --resolution 256 \
  '/path/to/house.png' '/path/to/tower.jpg'
```

For an automatic material selection, leave `--material` at its default of `auto`. A Caldera recipe key such as `slate` or `plaster` overrides the material recipe while retaining the image-derived facade and palette. Run with `--help` to see the options. The default 2.4 metre footprint radius and 192 pixel texture resolution match the browser export. Supply a radius from 1.6 to 12 metres and a resolution from 16 to 512 pixels. Optionally set `--roof-rise 0.45` to request a roof rise of 45% of the fitted wall height. The supported range is 0.03–1.50 and the native roof grammar constrains it to the footprint. Terraced roofs retain their flat profile. The radius bounds the generated building footprint and the geometry generator limits wall height to suit it. Dimensions use metres with Y up and the ground-level pivot at the footprint centre. Import the GLB into Blender or any glTF 2.0 host.

## Inputs and outputs

- PNG, JPEG and WebP still images are decoded locally by content signature. EXIF orientation is applied and alpha is composited over the same neutral background as in the browser. Use a clear, roughly frontal building with a visible roofline, glazing and masonry. The result is a procedural reconstruction from inferred facade evidence, with depth and unseen elevations furnished by the architecture grammar.
- Each image must be a regular file no larger than 32 MiB. Dimensions must be 16–8192 pixels per side, with at most 16 Mi pixels and an aspect ratio of at most 32 to 1. Working images are reduced to at most 512 pixels on the longer side. Completely transparent images and invalid formats are rejected. The sequential batch keeps image decoding and texture baking bounded to one image at a time.
- Use a new output directory with an existing parent. Assets are numbered in input order to distinguish identical basenames. Every GLB contains mesh positions, normals, UVs, vertex pigments and embedded base colour, tangent normal and packed occlusion/roughness/metalness PNG textures. The building node extras record the requested footprint radius, authored facade parameters, fitted wall height and built storey count, plus measured vertex bounds and dimensions in metres.
- `manifest.json` records schema version 1, batch settings and one result per input. Exported entries contain a relative `glb` file name, `bytes`, original oriented `sourceSize` and full `analysis` metadata with material recipe, inferred facade parameters, confidence, roofline, window and column evidence. `authoredStyle` includes any roof-rise override, while `geometry` contains the actual fitted wall height, storey count and measured mesh bounds from the GLB. `boundsMetres` is `[min, max]` in X/Y/Z coordinates and `dimensionsMetres` is the size along each axis. Rejected entries contain an `error` and no GLB file. The exit code is 0 when every item exports, 1 when any item is rejected and 2 for command, output-directory or manifest errors. Existing output directories are protected from overwriting.

The native suite exercises distinct gabled and terraced input silhouettes, PNG/JPEG/WebP decoding, radius overrides, glazing bays, rejection and continuation, and an independent PNG decoder for the GLB texture payloads.

```sh
cargo test --locked --example concept_batch
```
