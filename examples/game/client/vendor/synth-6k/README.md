# Synth-6K v6.1.0 (vendored)

This directory vendors the browser-safe Synth-6K runtime from
[IanCadle/synth-6k](https://github.com/IanCadle/synth-6k) at tag `v6.1.0`
(`959fcae8a9074bac2b2986a31163eb270ded05ca`).

- Runtime (`src/`, `types/`, `FORMAT.md`): MIT, Copyright (c) 2026 Ian Cadle.
  See [LICENSE](LICENSE).
- Curated `.s6k` presets: trained from public CC0-1.0 photogrammetry scans
  listed in Synth-6K `datasets/pbr-bench/manifest.json`.

`dawn-device.js` is omitted: it imports `node:url` and is only used by the
upstream Node Dawn helper. The browser bundle uses `gelatin-synth6k.js`,
`s6k-baker.js`, `s6k-codec.js` and the compiled WGSL in `compiled-wgsl.js`.
No WASM, no ML runtime, and no `node:*` imports are required.

Each vendored `src/*.js` file starts with `// @ts-nocheck`. The SvelteKit
demo runs `svelte-check` with `checkJs`, and the upstream runtime is not
annotated for that checker. Mob Pit types the baker through
`src/mobpit/synth6k-vendor.d.ts`.

## Presets used by Mob Pit

| Role | File | Tier | Size |
|---|---|---|---|
| Terrain turf | `presets/ultra/grass_turf.s6k` | Ultra NCA | 11.5 KiB |
| Terrain sand | `presets/classic/sand_dry.s6k` | Classic NCA | 5.3 KiB |
| Terrain mud | `presets/classic/cracked_mud.s6k` | Classic NCA | 5.4 KiB |
| Terrain moss | `presets/classic/moss_rock.s6k` | Classic NCA | 5.3 KiB |
| Terrain rock | `presets/classic/basalt_rock.s6k` | Classic NCA | 5.3 KiB |
| Terrain cliff | `presets/classic/volc_cliff.s6k` | Classic NCA | 5.3 KiB |
| Terrain snow | `presets/classic/snow.s6k` | Classic NCA | 5.3 KiB |
| Terrain pebbles | `presets/classic/pebbles.s6k` | Classic NCA | 5.4 KiB |
| Cobble floor | `presets/blueprint/pebbles.s6k` | Blueprint | 126 KiB |
| Breakable masonry | `presets/ntc/pebbles.s6k` | NTC | 1.09 MiB |
| Structural brick | `presets/blueprint/red_brick.s6k` | Blueprint | 151 KiB |
| Cobble (NCA fallback) | `presets/classic/cobblestone.s6k` | Classic NCA | 5.3 KiB |

The cliff preset is packed with basalt in the rock layer mix on the client.
