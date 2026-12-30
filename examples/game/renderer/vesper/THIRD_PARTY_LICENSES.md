# Mob Pit animation and skin credits

## 100STYLE Dataset (2022)

Ian Mason, Sebastian Starke and Taku Komura

[Original recordings and dataset](https://zenodo.org/records/8127870) ·
[Author's project page](https://www.ianxmason.com/100style/) ·
[Creative Commons Attribution 4.0 International](https://creativecommons.org/licenses/by/4.0/)

Mob Pit adapts the Neutral ID, FW, FR, BW, BR, SW and SR BVH takes. We
selected short sections, removed root travel, aligned contacts, mirrored
side steps, retargeted the skeleton to Vesper, adjusted gaze and equipment
poses, blended the loop seams and quantized motion for WebGPU playback.
The derived motion data retains the CC BY 4.0 license. Credit the authors,
link to the dataset and license, retain supplied notices and describe changes
when sharing or adapting the data. The authors do not endorse this project.

## Mesh2Motion and Quaternius

[Mesh2Motion animations](https://github.com/Mesh2Motion/mesh2motion-app/blob/342da14956893dab0d2a4687588c2ce09f423e01/static/assets/manifest.json)
are released under the project's [CC0 dedication](https://github.com/Mesh2Motion/mesh2motion-app/blob/342da14956893dab0d2a4687588c2ce09f423e01/LICENSE-CC0.MD).
Mob Pit retargets Death B and eight motions from the
[archived Quaternius Universal Animation Library import](https://github.com/Mesh2Motion/mesh2motion-assets/commit/6a6bd24f450fcc2e068e9e2238f17deffae85841).
These specific recordings carry [CC0 1.0 Universal](https://creativecommons.org/publicdomain/zero/1.0/).
The adaptations include motion cuts, foot alignment, weapon clearance and
body proportion adjustments. No Mesh2Motion application code is bundled.

The data is embedded in the WebGPU renderer. The accompanying sources.json
records each input file, license, SHA-256, frame range and baked sample count.
The source tree stores the record in vesper/motion/sources.json.
The body's GNM and mesh processing notices are supplied separately in
GNM-LICENSE.txt and MESHOPT-LICENSE.txt.

## Light in hair

`vesper_strand` in [`surface.wgsl`](../src/render/avatar/surface.wgsl) is
adapted from `plugins/human/src/hair/shaders/hair.brdf.glsl` of
[@threepipe/plugin-human](https://github.com/repalash/threepipe/tree/eae9c8c425a2626529f2b5829dbdf78af584cfdf/plugins/human),
Copyright 2026 repalash, licensed under the Apache License, Version 2.0. The
text of that license is in GNM-LICENSE.txt. We rewrote it in WGSL, took the
color from the hair dye instead of from melanin, widened the lobes for ribbons
that stand for many hairs, and left out its tufts and its depth map.

## Generated skin

The photographed skin of Kael in `vesper/skin/kael` shows no real person. An
image model painted it over depth renders of the Vesper mesh
([`paint.py`](paint.py)), and [`bake.py`](bake.py) projected the pictures
onto the GNM skin atlas. Nobody's photograph was an input. That folder holds
the prompts as `.txt` files and one `.json` record per shoot of how it was
painted: model revision, seed, settings and every view in order.

The photographed denim of his jacket in `vesper/fabric/kael/coat_4` was made
the same way, with the same components, and its folder holds the same record.

| Used for | Component | License |
|---|---|---|
| Image model | [Z-Image-Turbo](https://huggingface.co/Tongyi-MAI/Z-Image-Turbo), Tongyi-MAI | Apache-2.0 |
| Depth and inpainting control | [Z-Image-Turbo-Fun-Controlnet-Union-2.1](https://huggingface.co/alibaba-pai/Z-Image-Turbo-Fun-Controlnet-Union-2.1), Alibaba PAI | Apache-2.0 |
| 8-bit MLX weights of both | [mflux-community/z-image-turbo-controlnet-union-2-1-mflux-q8](https://huggingface.co/mflux-community/z-image-turbo-controlnet-union-2-1-mflux-q8), revision `22d15619d158aaf35725dabb8c1998852d444a75` | Apache-2.0 |
| Runner | [mflux](https://github.com/filipstrand/mflux) 0.25.0 | MIT |

The licenses were read from each model's Hugging Face record and from PyPI
on 2026-12-29. None of these components is distributed with the game: only
the baked skin is. It is part of our Vesper work under the
[MIT license](VESPER-LICENSE.txt).
