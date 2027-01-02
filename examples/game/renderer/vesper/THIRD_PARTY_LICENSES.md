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

## Skin shading

The light inside skin ([`scatter.rs`](../src/render/avatar/scatter.rs) and the
shaders beside it) follows the method of
[SkinPlugin of threepipe](https://github.com/repalash/threepipe/pull/468),
copyright 2026 repalash,
[Apache License 2.0](https://github.com/repalash/threepipe/blob/eae9c8c425a2626529f2b5829dbdf78af584cfdf/plugins/human/LICENSE):
light drawn into the atlas, three blurs, and two highlights. We wrote it anew
for WebGPU, with other widths and shares. Threepipe measures its blurs on a map
of rest positions, ours on the skin as it is posed.

The pores in [`surface.wgsl`](../src/render/avatar/surface.wgsl) are adapted
from its `faceSkin.frag.glsl`, which has them from two others. We changed both
to give the slope of the relief instead of its height:

- `vesper_hash4` is [Hash without Sine](https://www.shadertoy.com/view/4djSRW),
  copyright (c) 2014 David Hoskins, MIT License
- `vesper_cells` and `vesper_pits` are from
  [nobody](https://github.com/EddizEge/nobody), copyright (c) 2026 Ediz Ege
  Mercan, MIT License, and so is the share of each color that an ear lets
  through, by its thickness, how far each color gets in skin (`sacilmaD` of its
  `temel.wgsl`) and the idea to blur the shortest way in the pixel, with a
  smoother normal

Both are under these terms:

> Permission is hereby granted, free of charge, to any person obtaining a copy
> of this software and associated documentation files (the "Software"), to deal
> in the Software without restriction, including without limitation the rights
> to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
> copies of the Software, and to permit persons to whom the Software is
> furnished to do so, subject to the following conditions:
>
> The above copyright notice and this permission notice shall be included in all
> copies or substantial portions of the Software.
>
> THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
> IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
> FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
> AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
> LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
> OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
> SOFTWARE.

## Generated skin

The photographed skins in `vesper/skin` show no real person. An
image model painted them over depth renders of the Vesper mesh
([`paint.py`](paint.py)), and [`bake.py`](bake.py) projected the pictures
onto the GNM skin atlas. Nobody's photograph was an input. Each folder holds
the prompts as `.txt` files and one `.json` record per shoot of how it was
painted: model revision, seed, settings and every view in order.

Kael's beard comes from a second shoot with the same models ([`footage`](footage)):
the prompts are there and `kael.json` is its record.

The photographed denim of his jacket in `vesper/fabric/kael/coat_4` and of the jeans in
`vesper/fabric/kael/jeans` was made the same way, with the same components, and each
folder holds the same record.

| Used for | Component | License |
|---|---|---|
| Image model | [Z-Image-Turbo](https://huggingface.co/Tongyi-MAI/Z-Image-Turbo), Tongyi-MAI | Apache-2.0 |
| Depth and inpainting control | [Z-Image-Turbo-Fun-Controlnet-Union-2.1](https://huggingface.co/alibaba-pai/Z-Image-Turbo-Fun-Controlnet-Union-2.1), Alibaba PAI | Apache-2.0 |
| 8-bit MLX weights of both | [mflux-community/z-image-turbo-controlnet-union-2-1-mflux-q8](https://huggingface.co/mflux-community/z-image-turbo-controlnet-union-2-1-mflux-q8), revision `22d15619d158aaf35725dabb8c1998852d444a75` | Apache-2.0 |
| Runner | [mflux](https://github.com/filipstrand/mflux) 0.25.0 | MIT |

The licenses were read from each model's Hugging Face record and from PyPI
on 2026-12-29. None of these components is distributed with the game: only
the baked pictures are. They are part of our Vesper work under the
[MIT license](VESPER-LICENSE.txt).

The photographs of the part swap ([`swap`](swap)) are painted with the same components.
They stay on the machine that makes them.

## Shapes of heads

[`shape/fit.py`](shape/fit.py) mixes the 170 head shapes of
[Google GNM v4](https://huggingface.co/google/gnm-v4/tree/8d61589a34a9d2edbaf29a36bf280421f3aab632/v4_0),
Apache License 2.0, of which [`GNM-LICENSE.txt`](GNM-LICENSE.txt) holds a copy. We
remove what moves, turns or scales a whole head, start from the mean head, continue both
into our neck and add moves of our own. The code is ours, and the shapes are not in this
repository: a `shape/<name>.bin` holds how far each vertex of one head moves. The portraits
show no real person: they are painted as those of the part swap.

## Movements of faces

`expressions.bin` holds 25 movements of a face made of 42 of the 68 named expressions of the same
[GNM v4](https://huggingface.co/google/gnm-v4/tree/8d61589a34a9d2edbaf29a36bf280421f3aab632/v4_0),
under the same license. [`expressions.py`](expressions.py) changed them: it joins left and
right where a game needs no more, numbers the vertices as in the body and rounds to
four micrometres. The code is ours.

## The question for judges

What a judge is asked in [`swap/question.txt`](swap/question.txt), and that the reasons
matter more than the score, follow `scripts/blind.py` of
[PhotoSkin](https://github.com/EddizEge/photoskin), copyright (c) 2026 Ediz Ege Mercan,
MIT License: the terms are those under "Skin shading". The parts, the compositor, the
layout and the statistics are ours.

## Eyes

`vesper/eyes.mjs` and `src/render/avatar/eye.wgsl` adapt methods and parts of the
code of [threepipe](https://github.com/repalash/threepipe/pull/468)'s human
plugin, copyright 2026 repalash,
[Apache License 2.0](https://www.apache.org/licenses/LICENSE-2.0): how fibres of
an iris flow around its pits, how veins grow and part, where lids touch the ball,
their shade and the line of tears. We wrote them again for WGSL and one flat map,
with other sizes, colors and amounts. No data, picture or model was taken.

Its notice says that the shape of the eye, the way the iris is found through
the cornea and the maps of the iris and the white come from
["nobody"](https://github.com/EddizEge/nobody), copyright (c) 2026 Ediz Ege
Mercan, MIT License: the terms are those under "Skin shading".

## The hanging T-shirt

[`drape.mjs`](drape.mjs) is our own code after published methods: Miles Macklin, Matthias
Müller and Nuttapong Chentanez, *XPBD: Position-Based Simulation of Compliant Constrained
Dynamics* (2016), Macklin and others, *Small Steps in Physics Simulation* (2019), and
Miklós Bergou and others, *A Quadratic Bending Model for Inextensible Surfaces* (2006).
That a garment should be cut flat, sewn and draped, and its lifted arms kept as shape keys,
we learned from reading [Humanoit](https://github.com/azakhary/humanoit). No code, pattern,
model or other data of it is used.

## The camera of the fitting room

The tone curve, the sharpening and the grain in
[`develop.wgsl`](../src/render/develop.wgsl) and the sampling of the lens and of
the sky in [`fitting/lens.rs`](../src/render/fitting/lens.rs) are adapted from
[threepipe](https://github.com/repalash/threepipe): the `PortraitCameraPlugin` and
the `AreaLightShadowPlugin` of its `webgi-plugins`, read at commit
`eae9c8c425a2626529f2b5829dbdf78af584cfdf`. Its notice:

> Copyright 2023 Palash Bansal <palash@shaders.app>

It is licensed under the Apache License, Version 2.0, of which
[`GNM-LICENSE.txt`](GNM-LICENSE.txt) holds a copy. We changed it: GLSL and
TypeScript became WGSL and Rust, the curve works on an average of frames, the
corners get less light, and one sequence of points serves the pixel, the lens,
the lamps and the sky. No model, texture or other data of threepipe is used.

The colour of the light in a fold of skin (`stage.wgsl`) is the fit published by
Jorge Jimenez, Xian-Chun Wu, Angelo Pesce and Adrian Jarabo in *Practical
Real-Time Strategies for Accurate Indirect Occlusion* (2016). The noise of the
grain is `pcg3d` from Mark Jarzynski and Marc Olano, *Hash Functions for GPU
Rendering* (JCGT 2020), as threepipe has it.

## Movement reference

[Booca All Sports](https://booca.org) by Booca, Inc. ·
[Football export](https://github.com/marcohildebrandmh-ops/booca-all-sports/tree/4ec5f4f528a3f688fd6c84f0b18520c9e5e98cc6/export) ·
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) ·
[Source credits](https://github.com/marcohildebrandmh-ops/booca-all-sports/blob/4ec5f4f528a3f688fd6c84f0b18520c9e5e98cc6/THIRD_PARTY.md)

We studied starts, stops, cuts and lateral movement in the football
export to guide Vesper's weight shifts and arm swing. Mob Pit computes
these poses from player movement. This locomotion layer uses no Booca clips or code.

## Open Mat practice

Motions and muscle data: Booca All Sports, booca.org, CC BY 4.0

Copyright 2026 Booca, Inc. · [Website](https://booca.org) ·
[Source and terms](https://github.com/marcohildebrandmh-ops/booca-all-sports/blob/cc7cbb06bbf3ae15de3834ac2d9be50521ec8110/README.md) ·
[Notice](https://github.com/marcohildebrandmh-ops/booca-all-sports/blob/cc7cbb06bbf3ae15de3834ac2d9be50521ec8110/NOTICE) ·
[Third parties](https://github.com/marcohildebrandmh-ops/booca-all-sports/blob/cc7cbb06bbf3ae15de3834ac2d9be50521ec8110/THIRD_PARTY.md) ·
[Publisher warnings](https://github.com/marcohildebrandmh-ops/booca-all-sports/blob/cc7cbb06bbf3ae15de3834ac2d9be50521ec8110/FLAGGED.md) ·
[Data license](https://github.com/marcohildebrandmh-ops/booca-all-sports/blob/cc7cbb06bbf3ae15de3834ac2d9be50521ec8110/LICENSE-DATA) ·
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)

The optional sparring bank shared by Open Mat and Mob Pit street combat
adapts fifteen reconstructed motions, including both partners in twelve
exchanges. We sampled sections of the original data,
retargeted rotations and root displacement to Vesper, aligned partners and
wrists and quantized the result. Gameplay adjusts timing, stance, contacts
and transitions. The game fits contacts to each character's proportions
and blends body slam and reap landings into the ground exchange.
Street combat uses parts of the reap and sprawl to animate falls after
a running strike and an Irish whip, including new foot and hand contacts.
These adaptations remain under CC BY 4.0. Retain credit,
the license and notice links, and indicate further changes when sharing.
There is no endorsement by the authors. No upstream software, models,
branding, film or audio is bundled.

The recovery uses Mesh2Motion’s [LayToIdle](https://github.com/Mesh2Motion/mesh2motion-app/blob/342da14956893dab0d2a4687588c2ce09f423e01/static/assets/human/animations/laytoidle.glb)
under the CC0 terms above. See vesper/motion/sparring/inputs.json and
vesper/motion/sparring/sources.json for input digests, roles, cuts and licenses.
