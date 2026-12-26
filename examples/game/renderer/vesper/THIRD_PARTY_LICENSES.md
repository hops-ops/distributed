# Mob Pit animation credits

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
