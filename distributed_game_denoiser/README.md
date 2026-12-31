# distributed_game_denoiser

Real-time shadow and reflection denoisers for wgpu, including browser
WebGPU. The crate turns one-ray-per-pixel shadows or glossy reflections
into a stabler image using depth, world normals, motion vectors and
roughness.

The WGSL is the [`@pmndrs/denoiser-ffx`](https://github.com/pmndrs/denoiser)
port of AMD FidelityFX Denoiser SDK v1.1.4 (commit
`be1b32941e768510d1c9e3d45c4eaa7b86d91728`), with local fixes for tile
rounding, previous-projection history, sky visibility, and non-glossy
history. This crate is the Rust host.
It pins wgpu 26.0.1, the same version as `distributed_game_three`. It does
not depend on three-rs-wasm, so any wgpu renderer can call it.

`sp-fidelity` was the other candidate. It is a Rust port of FidelityFX,
but it only ships the reflections denoiser, pins wgpu 30, and exposes
AMD's `FfxInterface` rather than a small wgpu API. The TypeScript project
already has both shadow and reflection shaders written for core WebGPU,
which is what a browser game needs.

## Inputs

Every texture is the configured size.

| Input | Shadows | Reflections |
|---|---|---|
| Signal | visibility, 1 = lit | linear HDR radiance + hit distance (`0` = miss) |
| Depth | hardware depth or `R32Float` | same |
| Normals | world-space, `[-1, 1]` | same |
| Motion | NDC delta, current − previous | same |
| Roughness | unused | required, perceptual by default |
| Camera | view, projection, previous view | same, plus far plane |

Call `configure` before the first `dispatch`, and `reset_history` on a
camera cut. The returned texture is `Rgba16Float`. For shadows, `.r` is
visibility. For reflections, RGB is radiance.

```rust,ignore
let mut shadows = ShadowDenoiser::new(device, queue, ShadowOptions::default());
shadows.configure(Size { width, height })?;
let mask = shadows.dispatch(
    ShadowInputs { visibility: &visibility },
    FrameGuides { depth: &depth, normal: &normal, motion: &motion, roughness: None },
    camera,
)?;
```

## Limits

- Shadows expect a binary one-ray mask. Values at or above 0.5 count as lit.
- Reflection radiance must be finite. The resolve treats near-black as no
  reflection unless that behaviour is changed in a later revision.
- History is screen-sized. A resize drops it.
- Each `encode` uploads its own camera uniforms, so several frames can be
  recorded before one submit. History still advances in encode order.
- Shadow output writes visibility 1 for sky and other non-receivers.
- The demo scene needs eight storage textures per stage. The denoisers
  themselves stay within the default of four.
- GPU times from SwiftShader, llvmpipe or another CPU adapter are not
  real-GPU measurements.

## Demo and checks

```sh
examples/denoiser/run.sh serve    # http://localhost:8788/web/
examples/denoiser/run.sh test     # headless Chrome: PSNR and flicker
examples/denoiser/run.sh bench    # 1080p native timing; names the adapter
```

On a MacBook, `run.sh bench` uses Metal. This cloud machine's Chrome
adapter is SwiftShader, so its timings are software.

## Licence

MIT. The WGSL and the host pass order follow AMD FidelityFX and
`@pmndrs/denoiser-ffx`. See `NOTICE` and `LICENSE-DENOISER`.
