# Vesper players

These self-contained gameplay models use metres, +Y up, +Z forward
and a ground plane at Y = 0. Each GLB contains an 88-joint skin,
15 attachment nodes, [25 movements of the face](#faces-that-move) and two additive
rest-shape controls for the jaw and nose. The 27 scenes share meshes,
rig and clips. A viewer opens Everyday. Scene extras include the gear,
haircut and beard settings needed to reproduce the visible pieces.
Each file embeds `Idle`, `Walk`, `Combo`, `Flight` and `Slash`.

| Model | Everyday triangles | Rider triangles | Sentinel triangles | All triangles in file | Bytes |
| --- | ---: | ---: | ---: | ---: | ---: |
| `kael.glb` | 101,509 | 82,661 | 101,513 | 542,246 | 47,983,920 |
| `lyra.glb` | 100,696 | 73,299 | 91,984 | 546,020 | 47,664,332 |

The last two columns include alternate outfits, hairstyles and hidden
body regions. `Everyday in the pit` wears the coarser of the two drapes of its
T-shirt: 82,293 triangles for Kael and 72,692 for Lyra. Mob Pit draws the
selected layers and adapts close details to camera distance.

## Loading in WebGPU

The build [packs both complete GLBs](bundle.mjs) in order into a single
Zstandard frame, `vesper-v3.zst`. For each numeric buffer view the packer
groups the byte lanes of successive vertices and stores their differences.
Images, JSON and padding stay verbatim. The build runs the actual Wasm
decoder and compares both GLBs byte for byte before publishing. Serve
the file as binary data without a Zstandard HTTP content encoding.
The browser downloads about 23.5 MB once per page, 3.0 MB of it the photographed skin
and hair of both faces and 70 kB the wear of photographed denim. The checked-in
GLBs are the sources of the bundle and serve the asset tools. The build does
not publish them.

The [loader](../src/render/avatar/package.rs) yields between decompression
steps, checks the GLB lengths and decodes distinct images through the
browser without premultiplication or color conversion. A page keeps one
device-independent library through renderer replacement. Each mounted
player gets independent pose, animation and material state.

## Photographed skin

A skin set in `vesper/skin/<model>/` replaces the painted skin of that model
in the bundle. The checked-in GLBs stay as they are. `albedo.jpg` lies on the
atlas in `TEXCOORD_0`: sRGB color with no skin tone of its own. Bare skin is
sRGB 188, linear 0.5. The shader doubles it and multiplies by the tone.
`growth.jpg` is the [hair that grows on the head](#photographed-layers).

The [shader](../src/render/avatar/surface.wgsl) reads relief and roughness off
the same photograph. Fine dark detail becomes pits and hair, redder skin
becomes smoother. Neither was measured, so a map of them would only cost
download and GPU memory.

[`build.sh`](../build.sh) attaches the sets it finds. To do it by hand and
check the result with the studio's Khronos validator:

```sh
node vesper/attach.mjs vesper/kael.glb target/kael.glb skin=vesper/skin/kael coat_4=vesper/fabric/kael/coat_4 jeans=vesper/fabric/kael/jeans /path/to/gnm-studio
node vesper/attach.mjs vesper/lyra.glb target/lyra.glb skin=vesper/skin/lyra coat_4=vesper/fabric/lyra/coat_4 jeans=vesper/fabric/lyra/jeans /path/to/gnm-studio
node vesper/bundle.mjs target/vesper-v3.zst target/kael.glb target/lyra.glb
```

[Attaching](attach.mjs) also takes the painted blush and lips out of the
face's vertex colors. Their occlusion stays, and so do the maps of pores,
thickness and folds. The photograph fills the emissive slot as well, which is
how the shader knows the skin is photographed. It then skips the beard shadow,
the shaved scalp tint, blush, freckles and mottling, and the painted roughness.

From `examples/game/client`, `node tests/mobpit-skin-compare.mjs` renders the
painted and the photographed Kael in the fitting room and saves a sheet of
close-ups.

### Making a skin set

No person is photographed. An image model paints one, view by view, over
renders of the mesh, and every pixel of those renders knows its place on the
atlas:

```sh
node vesper/capture.mjs head kael deps shoots
uv run vesper/paint.py shoots/kael/head footage/head vesper/skin/kael/head.txt --until 5
uv run vesper/bake.py vesper/skin/kael shoots/kael/head=footage/head
```

- [`capture.mjs`](capture.mjs) renders a shoot of the model: per frame a
  depth pass, a normal pass and a pass holding each pixel's atlas coordinate,
  the part of the body and how squarely the camera sees it. The same command
  gives the same bytes. `deps` holds `three` and `playwright`. A `head` shoot
  claims the head alone: the frame cuts its shoulders off, and a body shoot
  paints them better.
- [`paint.py`](paint.py) generates a flat-lit person who follows the depth
  pass, one view at a time, with Z-Image Turbo and its ControlNet on Apple
  silicon. Skin an earlier view saw well is held fixed. Skin it saw poorly is
  painted again and keeps its broad colours, so the actor stays one person
  with one haircut all the way round. `--atlas` continues from an earlier
  shoot: paint the head first, then the whole body, then the closer `torso`,
  `legs` and arm shoots, which repaint what the wider one left coarse.
- [`bake.py`](bake.py) projects the footage onto the atlas, divides the
  actor's own tone out and writes `albedo.jpg` with `bake.json`. Give it every
  shoot at once. `--check <shoot>` films a known pattern instead and reports
  how well the atlas recovers it.

The prompts and the record of each shoot (model, revision, seed, settings and
views) sit beside the set. The footage itself is not checked in. See the
[credits](THIRD_PARTY_LICENSES.md#generated-skin) for the models' licenses.

## Photographed fabric

A fabric set in `vesper/fabric/<model>/<garment>/` puts a photograph on the
shell of one garment, named as its meshes are: `coat_4` is the denim jacket
and `coat_4_Shell_Textile` its shell: every piece cut from the garment's own
cloth. Buttons and buckles stay as they are. The set is again one
`albedo.jpg` with the dye divided out: linear 0.5 leaves the dye alone and
paler is wear. It holds nothing finer than a few millimetres, which is as
much as the footage resolves. The [cloth shader](../src/render/avatar/cloth.wgsl)
adds what is finer when the camera is near: unevenly spun warp, thread, and
the white cotton on rubbed edges and roped seams. The dye stays in the vertex
colours and the weave in its tile, so every colour of the garment wears the
same photograph. In the garment's own dye (the first choice in the creator,
`SHELL_BASE` in [`wardrobe.rs`](../src/wardrobe.rs)) the photograph's hues
count too: indigo fades toward grey, not toward white. Another dye takes only
its light and dark, since the blue in it was the indigo's, and the paler the
dye the less of that, since it has less to lose.

Garments have no atlas. The photograph lies on a chart worked out from the
rest position each vertex already carries: the trunk unrolls about the spine
and opens at the front, each sleeve unrolls about the line from shoulder to
elbow to wrist and opens under the arm. [`capture.mjs`](capture.mjs) and the
[cloth shader](../src/render/avatar/cloth.wgsl) hold the same few lines, and
a change to one is a change to the other.

Both models' denim jackets are cut from one pattern and lie on that chart at
nearly the same places, so one photograph fits both, seams included. Lyra's
set is a link to Kael's, and the bundle's long window stores the picture once.

A set is made like a skin set, from a shoot whose `wear` lists the outfit in
frame, the garment first:

```sh
node vesper/capture.mjs jacket kael deps shoots
uv run vesper/paint.py shoots/kael/jacket footage/jacket vesper/fabric/kael/coat_4/jacket.txt --until 7 --relief 12
uv run vesper/bake.py vesper/fabric/kael/coat_4 shoots/kael/jacket=footage/jacket --size 1024 --wear
```

`--relief 12` raises seams and folds in the depth pass. They stand a few
millimetres proud and eight bits of depth lose them, so without it the model
sews its own jacket over the mesh's.

`--wear` is for denim. A fold darkens blue cloth and leaves it blue, while
rubbing lets white cotton through. So the bake reads how blue each pixel is
and ignores how bright it is, and the footage's folds and lamps, which would
look like stains on a moving arm, stay out. Pixels in deep shade count for
little, and cloth that no view saw well stays plain. A median over 50 mm of
cloth then takes out the painted seams, which the mesh and the shader draw,
and leaves the fade that runs on across them. For any other cloth,
`--bare 50` takes the median as the dye, and `--grey` keeps the lightness
alone, for a garment with no dye of its own.

Look at every view beside its normal pass before baking. The painter may sew
a seam where it expects one and not where the mesh has it, and the shader's
thread then runs beside a painted seam. If all views agree, move the mesh's
seam to theirs. If one view is wrong, make that part of its image transparent
and the bake takes it from the neighbours: `used` in `jacket.json` says where
that was done.

## Photographed layers

A player chooses beard, hair colour, complexion and dyes one by one, so footage of a
person is taken apart into layers, and none of them holds a colour that a player picks:

| Layer | File | Serves |
| --- | --- | --- |
| Skin | `skin/<model>/albedo.jpg` | every complexion |
| Beard, brows, shaved scalp | `skin/<model>/growth.jpg` | every hair colour, beard on or off |
| Wear of the jeans | `fabric/kael/jeans` | every dye, above every shoe |

**Growth** lies on the head's quarter of the skin atlas. Red is how much of the skin
brows and scalp stubble hide, green the same for the beard, and blue how light each hair
is. The [shader](../src/render/avatar/shade.wgsl) dyes it, and the strands of the mesh
stand in it. The jaw's own stubble is in neither, so a face without a beard is shaved clean.
Close up a painted beard is clouds, so the creator
[grows one](#materials-and-secondary-motion) and does not show this layer, except on a
software adapter, which does not grow hair. Of the scalp along the hairline it only shows the
tone, without the clouds.

**Jeans** are made like the denim jacket and hold their wear alone. Each leg unrolls
about the line from hip to knee to ankle and opens at the inseam. Folds painted into the
colour look like stains, so the folds are the mesh's and the shader's. Lyra's jeans are
cut from the same pattern, and her set is a link to Kael's.

All of it shows at any distance, so nothing changes where close detail enters.

**Complexions** in the menu are the colours the skin has in even light. Those before them
were up to 3.1 times as red as green. Skin on a ColorChecker and on the
[Monk scale](https://en.wikipedia.org/wiki/Monk_Skin_Tone_Scale) is at most 2.2 times.

The skin comes from the shoots above. The beard comes from one of a dressed man, whose
shoots show everything he wears and have no atlas of their own. Each layer is one
command, from the mesh to the files here:

```sh
bash vesper/footage/make.sh skin kael <work> deps
bash vesper/footage/make.sh skin lyra <work> deps
bash vesper/footage/make.sh beard kael <work> deps
bash vesper/footage/make.sh jeans kael <work> deps
```

[`make.sh`](footage/make.sh) paints the views that the records list, with their settings
and in their order, so run it again whenever the shape of a face or a leg has changed, with
an empty `<work>`. A stopped run goes on where it was. On an M5 Max skin takes about an
hour and a half a figure, half of one for a head alone, the beard as long as a head and
the jeans a quarter of an hour. Run one at a time. The beard is baked by `kael.glb`, so
generate the models before it.

When only the face has changed, the body need not be painted again: keep `<work>` and
take both folders `head` out of it, the passes and what was painted on them.

Both models have one atlas, so Lyra gets Kael's beard, for whoever wants one, and her brows
are her own. `brow` in `bake.json` is the ridge of each brow as photographed: across, up and
half its width, in the head's quarter of the atlas. [The strands](strands.mjs) grow along
it, so generate the models again after every bake or the brows are double. The colour painted
under them shows between the hairs. `bare` in `eyes.json` is how much of it goes at the inner
and at the outer end, for a brow that would have a dark block there.

- [`shoot.py`](footage/shoot.py) is `paint.py` for what has no atlas. A view starts
  from what earlier views saw of the same places, found by depth.
- [`fuse.py`](footage/fuse.py) takes the light out first. The views disagree about
  places they share, and the light of each, nine numbers a colour, is what
  explains most of it. Then every view says how neighbouring texels differ, the best
  one loudest, and the skin is what fits these differences and a wide blend of all
  tones. So no seam shows where one view ends just as the next begins, as beside the nose.
- [`grow.py`](footage/grow.py) parts a head into skin and hair. A pixel's colour lies
  between the two, and how far along is how much hair there is. It also takes out most
  of the shade that the photograph has in the sockets and beside the nose, and gives both
  lips one colour with their creases left, where the game's own light puts shade and shine
  again. The light that the edge of a lip and the corners of a mouth catch goes too.
- **A painter's eye is not where the mesh has it**: Lyra's was 3 to 4 mm too low and the inner
  ends of the brows as much, so the painted lid with its lashes lay on the cheek as a red
  strip. `skin/<model>/eyes.json` pairs places on the lids and brows of the front picture with
  the same places on the mesh, both read off by eye. `grow.py` takes that region from this one
  picture, bent so that they meet, and nothing of the eyeball. The crease of the upper lid
  is the photograph's. Its lashes are not. The painted upper lid is half as high as ours,
  and the roots would be drawn out over all of it; the lower ones lay across those that grow
  there, and judges saw specks. Nor is the black line that they make on the edge of that
  lid: on the mesh the edge is a flat rim, and has the colour of flesh in the shade. What is
  behind it no picture shows, and it is flesh too. Outside the outer corner the picture has
  the tips of its lashes, and ours has bare skin.
- **Nor its mouth**: painted lips that reach past those of the mesh are stripes on the skin
  above it. The `mouth` of `eyes.json` pairs both edges of both lips in the same way, and says
  for the rest of `grow.py` where the lips are. What a closed mouth hides has their colour.
  Mark eyes and mouth again after a new shoot or a new fit.

The `views` in each `bake.json` are those it was baked from, and
[`kael.json`](footage/kael.json) records how the dressed ones were painted.

## A garment that hangs

[The T-shirt](tee.mjs) is sewn and hung on the body, because nobody can draw where a
jersey folds. `cuts` holds its pattern in metres: front, back, two sleeves and a neck
band. [The drape](drape.mjs) fills them with threads, draws the seams together around the
resting figure and lets the cloth fall. Then the arms go up and come down again, and what
friction holds back are the folds of a worn shirt. All of it runs in the baker, in about
two minutes, and comes out the same every time.

It is hung twice (`GRAINS`). `Crew neck T-shirt fine` has threads 6 mm apart, and a
[portrait](#portraits-in-the-pit) wears it. `Crew neck T-shirt` has them 12.5 mm apart, and
all others wear it. A mesh of the fine one thinned as far tears along its
folds. `Outfit::fine` picks one, and with it the chest prints that lie on its folds.

- The folds come from the cut. Its shoulders are flatter than the wearer's and end 2.5 cm
  past the shoulder point, so the front hangs from there in a long fold beside the armhole.
  With a lower `tip` the chest is smooth. Slack in the cloth itself (`worn`) stands on the
  chest in short slashes that look painted: keep it low.
- A fold needs some six threads across. On fewer it is a low ridge in its own soft shadow,
  and that looks painted too.
- `ironed` takes out what is narrower than that. It weighs neighbours by the angles between
  them on the pattern (`woven`), or the points would slide and the knit run in zigzags.
- A seam and a hem bend in long waves, and the band is one smooth curve round the neck.
  They are several layers of cloth, and the points of the drape would leave teeth in them.
- Two relative shape keys, `Left arm` and `Right arm`, are the same shirt hung again on
  arms held in a guard. They are held forward with the collarbones, as the game moves
  them. A shirt hung on arms that go straight up lets skin through in every punch.
  [`lifted`](../src/render/avatar/travel.rs) weighs them by how far an arm is off the
  body. They fade from 7 to 9 m, and past that the shirt follows its joints alone.
- Under the shirt the body and the arm down to 6 cm above the cuff are not drawn
  (`LOOSE` in [the baker](wardrobe.mjs)). Below that the skin is drawn inside the sleeve,
  and `cleared` holds the cloth off it at seven steps of the lift: a sleeve off the arm,
  the rest off the trunk. Beside and under an arm it leaves 7 mm, because the game takes
  the arm up other ways than the drape did. On top of the shoulder it leaves 2.5 mm: more
  would lift the seam and square the shoulders.
- The shirt is drawn from both sides. In a fold under a raised arm it turns its back.
- A placket and a chest print take the joints and the shape keys of the cloth right
  behind them (`follow`), or they would sink into it when an arm goes up.

The mesh carries its pattern in place of a chart: TEXCOORD_0 is metres across the piece,
plus 0 on the front, 1 on the back, 2 and 3 on the sleeves and 4 on the band, and metres
up from its hem. The second half of TEXCOORD_2 is the distance to the band, or one less
the distance to another seam. `vesper_jersey` in the [cloth
shader](../src/render/avatar/cloth.wgsl) knits it from there, loop by loop, so nothing
repeats: wales 0.9 mm apart that fade before they get finer than the pixels, uneven yarn
where they are gone, the lapped seams, the ribs of the band and the two rows of stitches
of a hem. All of that is relief and is drawn on a portrait only. Any other shirt keeps
its shape and a darker line in its seams and along its hems, up to 10 m away.

What shades a fold in a white shirt is white cloth in the light of the lamps, and throws
some of it back. `thrown_in` adds that in the creator, where little of the sky is seen
([stage.wgsl](../src/render/stage.wgsl)). Without it a fold is a gray smear.

The fine drape has 29,000 triangles on Kael and 28,400 on Lyra, the other 9,700 and
9,600, and the two put 1.6 MB and 0.7 MB into the download. After a change, look at both
with the arms down, up and in a guard, from the back as well.

## Jackets

What is worn over a shirt is sewn and hung like [the T-shirt](#a-garment-that-hangs), on the body
that wears that shirt and jeans. [`cuts`](coat.mjs) holds the pattern of each in metres: fronts,
back, sleeves and the strip a collar stands on. It has the ease of a real garment of its kind and
no more. The weight lies on the shoulders and the upper chest, and below them the cloth falls.

- Each cloth has its own weight and stiffness (`DENIM`, `LEATHER`, `FLEECE`, `WOOL`, `MELTON`). A
  waistband, a cuff, a front edge and a welt are several layers, so `stiff` holds them flat.
- A sleeve is as wide as the arm and some 5 cm at the upper arm and the elbow, narrows to the
  cuff, and is long enough for one or two soft breaks above it.
- `open` ties the edges of an open front, at the neck and at the hem. Without it the arms push the
  fronts aside on their way up, and there they stay.
- `take` is the cloth that the two seams of a front take in below a bust. Without it the front
  falls straight from there, and one looks into the hollow behind it.
- The tunic is narrowest where a belt goes (`skirt`) and lies on the body there, so that each of
  the three belts goes round the outside of it.
- An open jacket ends 3 to 7 cm below the top of the jeans and a closed one on their waistband, so
  that no shirt shows under it when the player bends into a guard.
- Over the vest's armhole an arm slides almost without friction. Otherwise it catches the edge as
  it rises, and lifts the whole front.
- `dressed` in [lining](lining.mjs) presses the shirt to the skin where the jacket covers it, tucks
  it into the trousers and lets it span the chest in the opening. Under a vest it adds the sleeves
  of the T-shirt. They end inside the armhole: further in they would come through the front of the
  vest in a jab.
- `tucked` does the same for a thermal and a sports top. The thermal's sleeves reach under the
  vest, and there and below the armpit they sink into the shirt (`long`): a raised arm would push
  them out through the vest. It lays the collars of the thermal and of the polo on the shirt.
  There are two of each collar. The one with `_Light` in its name stands up and is worn without a
  jacket. The other lies on the neck, under the jacket's own.
- The two shape keys of the T-shirt are here too. A jab lifts one arm, so there are two.

[A tailor's tools](sewing.mjs) then lay the pieces that one sees on that cloth. A panel is a
map from the unit square onto the pattern, so whatever is sewn on follows the folds:

- A side of a panel is a `lap`, raised by the seam allowance under it, a
  `free` edge that turns around and shows its inside, or goes `under` the
  neighbour's lap. That gives cloth its thickness without a second shell.
- The panels carry the distance to the nearest seam, exported in the second
  half of TEXCOORD_2. [The cloth shader](../src/render/avatar/cloth.wgsl)
  draws the topstitching, puckers and worn edges of denim from it, in the creator and up
  close only. Thread is added after the dye, so it stays copper on every
  colour. The inside of denim is pale: only the warp is dyed.
- `bound` thins the panels to what the game may draw. Where cloth turns round an edge a thinned
  triangle would be shaded from its other side, and black: `creased` gives it points of its own.
- Collars, lapels and hoods are not hung. A `leaf` is drawn from the neckline of the hung
  cloth, folds at a height and lies on what is there. Hung, a collar goes round.
- A collar that stands (`upright`) leans to the neck. A neckline is wide and a neck is round, so
  ribbing leans most at the sides. Upright it would stand clear of the neck, up to the jaw.

[The trucker jacket](trucker.mjs) is denim, [the rest](jackets.mjs) are the hoodie, the varsity
jacket, the biker jacket, the vest and the tunic. The sleeves of the denim jacket fold with the
arms in the [cloth shader](../src/render/avatar/cloth.wgsl) as well
(`vesper_folds`): at the elbow as it bends, down from the shoulder point while
the arm hangs, and at the armpit when it lifts. `Travel::sleeves` reads the
joints once a frame. Those folds are relief and the shade in it, and an armpit is
dark only while the arm hangs. The outline does not move. Folds stay where they
are in the cloth and deepen with the joint, so nothing pops. They fade where a
pixel covers 10 to 20 mm, which is 10 to 20 m away on a 900-pixel screen.

There is one mesh of each, for the creator and the pit, with no more triangles than before it
was hung.

How far the inside of each is from what is under it, on a standing player in everyday clothes, as
the shell fitted round the body that it was before and as it hangs now: the median and the 95th
percentile, in millimeters. Cloth that hangs touches where it is carried and stands off where it
falls free, so the first is small and the second is not. The last column is the girth of the sleeve
less the girth of the arm at the upper arm, the elbow and above the cuff, in centimeters.

| Garment | Chest | Back | Shoulders | Upper arm | Forearm | Sleeve over the arm |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Hoodie, Kael | 38/55 → 10/37 | 34/48 → 12/55 | 17/44 → 7/14 | 17/32 → 6/29 | 16/19 → 7/30 | +10.1 +13.5 +8.0 → +6.0 +8.0 +5.2 |
| Varsity jacket, Kael | 34/55 → 6/20 | 31/46 → 9/60 | 22/54 → 6/11 | 13/27 → 6/28 | 12/15 → 7/31 | +9.2 +11.1 +6.1 → +5.2 +8.0 +4.7 |
| Biker jacket, Kael | 34/57 → 6/25 | 29/45 → 9/37 | 22/54 → 6/12 | 13/27 → 5/18 | 12/15 → 6/23 | +9.0 +11.3 +6.9 → +5.4 +6.6 +9.4 |
| Vest, Kael | 35/56 → 6/40 | 27/44 → 10/61 | 22/54 → 6/10 |  |  |  |
| Denim jacket, Kael | 11/45 → 7/34 | 25/78 → 7/57 | 4/13 → 6/13 | 17/30 → 6/18 | 16/20 → 6/18 | +12.0 +11.6 +11.2 → +4.4 +6.2 +7.4 |
| Tunic, Kael | 21/34 → 5/21 | 13/30 → 9/37 | 19/35 → 5/6 | 20/48 → 5/50 |  | +16.1 → +4.1 |
| Hoodie, Lyra | 38/56 → 10/52 | 35/46 → 10/55 | 28/56 → 7/15 | 17/33 → 6/28 | 16/19 → 8/29 | +10.3 +13.2 +7.7 → +6.3 +7.9 +5.0 |
| Varsity jacket, Lyra | 34/52 → 6/30 | 33/44 → 8/64 | 31/62 → 6/20 | 13/27 → 6/32 | 12/15 → 9/29 | +9.4 +10.8 +5.8 → +6.0 +7.6 +4.6 |
| Biker jacket, Lyra | 33/52 → 6/37 | 31/43 → 9/47 | 31/62 → 6/21 | 13/27 → 6/23 | 12/15 → 7/22 | +9.3 +11.1 +6.8 → +6.4 +6.5 +8.9 |
| Vest, Lyra | 35/51 → 7/34 | 29/41 → 8/66 | 29/61 → 6/12 |  |  |  |
| Denim jacket, Lyra | 11/63 → 7/37 | 24/89 → 8/63 | 6/13 → 6/18 | 16/37 → 6/20 | 16/20 → 6/17 | +9.3 +11.3 +10.9 → +4.9 +5.4 +8.0 |
| Tunic, Lyra | 22/32 → 5/41 | 15/28 → 6/30 | 15/37 → 5/7 | 26/42 → 6/60 |  | +19.5 → +4.9 |

## Materials and secondary motion

The baker authors all added surface detail deterministically. [Complexion](complexion.mjs)
generates a 2048² face color map, 1024² tissue, oil and fold data and a tiled
pore normal. The [WebGPU material](../src/render/avatar/surface.wgsl)
approximates light through thin skin. Skin tone affects diffuse color
separately from surface reflections.
[Textiles](textiles.mjs) give rib knit, twill and wool distinct weaves, with
threads 1.2 to 1.7 mm apart: seen in a portrait, gone from across a room. Denim
is woven thread by thread, dyed warp over white weft, 62 by 44 to an inch. Its
ribs rise to the right, 1.3 mm apart, on mirrored panels too. Extra UVs track
the rest surface while the rig moves.

[Eyes](eyes.mjs) puts back the cornea that the studio leaves off and paints one
512² map for both eyes: fibres, crypts and collarette of the iris, the white and
its veins, with the nose at u = 0. `TANGENT` carries the frame of the eye, and
`TEXCOORD_1` the millimetres to the upper and the lower lid, measured on the
finished face. The [eye shader](../src/render/avatar/eye.wgsl) bends the view at
the cornea and finds it again on the iris 2.6 mm behind, opens the pupil in the
dark, draws a dark ring where the iris ends, shades the ball under the lids and
lays a line of tears on the lower one.
Its lengths are those of `eyes.mjs`: change both together. `LIDS` in
[face.rs](../src/face.rs) holds how far each movement takes the lids, so their shade follows a
blink, and stays with them when the eyes look around: measure it again if the face changes. Beyond ten metres only the map and
the shade of the lids remain.

What makes eyes stare is not how wide they are open. Ours were as open as in the
portraits, but looked 2.5° lower, so white showed over the iris. `UP` lifts the gaze in
every clip. `TONES` has the colour of each person's iris, ring by ring, and `IRIS` in
[wardrobe.rs](../src/wardrobe.rs) the eight of the menu, the fourth of which leaves it as
it is. All are duller than their names: an iris returns a third of the light that the
white beside it does. The lids get no painted shade. The studio darkens them by how little
sky they see, down to a tenth, and `lighten` takes that away: the brow shades them enough.
Beside a photograph two hollows were still more than a stop too dark, between the nose and
the brow and beside the outer corner, and it gives them light that no lamp of ours does.

A white is not a hard ball: light spreads in it. Lit as one, it was more than a stop too dark
on the side of the nose, which looks like grey paint. In a portrait it is almost flat to the
lamps, and what darkens it are the upper lid and, at the outer corner of the eye whose lamp
hangs across the nose, `vesper_across`.

All of that is for a portrait. On the other figures of the pit it made two dim smudges
of the eyes at 3 m: lids without their shade are bands of orange, and a white that is as grey
as a photograph's is no brighter than the skin. So the face's `COLOR_0` has the studio's shade
in red, green and blue, and in alpha what `lighten` makes of red. A portrait gets a face with
that one ([template.rs](../src/render/avatar/template.rs)). And `EYE_TONE` in the shader takes
the light from the ball of a portrait only. Look at any change to a face in the pit as well,
from 3 m, in the sun and in the shade.

Under the eye the other figures do without the studio's shade too. The sun and the sky leave that
skin darker than the cheek by themselves, and with the shade on top there was a dark ring:
half as bright as the cheek under Kael's eye, where the portraits have 0.67 to 0.83. So
`lighten` takes it out of red, green and blue as well, up to the middle of the eye, and
leaves it above, where the brow is.

An eye shows every lamp once. In the fitting room the film of tears mirrors the
[lamps](#the-fitting-rooms-light-and-camera) themselves, so a glint moves with the
lamp, the head and the gaze, and a lamp that hangs high goes behind the upper lid.
Its size matters. As large as our lamps are, it is a pale disc over half of the pupil, and
people see a grey pupil. Much smaller and white, it is a pinpoint, and they see glass. That
of the photographs is two thirds of a pupil wide and no brighter than paper. So the film
sees each lamp from 1.15 times as far away and lower than it hangs. And the film is uneven,
or both eyes have the same round dot at the same place, which judges called a rendered eye.
What lies behind the film has no highlight of its own. In the pit the sun's is that of the
renderer. All of the sky above is a pale film over a dark eye, and a portrait mirrors a third of it.

In the fitting room someone who comes to rest looks at the camera, if it is before their face,
and both eyes turn to that one point (`regard` in [travel.rs](../src/render/avatar/travel.rs)).
Until then the clip has them look around.

A character shades itself. In the pit the sun's two shadow maps do it; in the
[fitting room](#the-fitting-rooms-light-and-camera) every lamp has a map of its
own. Cloth and hair stay grey under the edge of a shadow, and skin turns warm.

Light that enters skin comes out a little way off, the red farthest. In the
fitting room [a pass of its own](../src/render/avatar/scatter.rs) draws the
light of the lamps on the face and body into their atlas, 1024² texels, with
the same shadows as everything else, and blurs it there by 0.6, 1.2 and 2.5 mm.
The skin reads each color from its own mix of the three and of two that are finer
than a texel: the light that falls on the place itself, and the light around it,
which sees less than a third of the pores (`vesper_nearby`). So shadows get a
soft red edge, and relief shows in the highlights more than in the light. The
fill light is as good as the same 2 mm further on, and falls on skin as it does
on cloth. A lamp that joins the fitting room after `Scatter::new` has to be on
layer 1 as well, or it does not reach the skin. The pass takes 29 MB of textures. In the pit
all portraits share one such atlas, and the sun is their lamp: the nearest has a quarter of it
and twelve others a sixteenth each. All other figures have none, and neither has software
WebGPU: there the shader only warms the edge of a shadow on skin.

Close skin has two highlights, one off the pores and a broad one off the skin
as a whole. The pores are cells in space, in millimetres of the body at rest,
so no atlas stretches them. They fade before a pixel is too large for them.
The loader measures how thick the ears are, and a light behind one shines
through, red.

A nose needs four things more in a portrait:

- The studio's shade is black under a nose, with nothing below to throw light up. `underNose`
  in [eyes.mjs](eyes.mjs) takes it out of alpha there and leaves it in the holes.
- A nostril is a hole that lets a little light through flesh. It has no shine of its own, which
  was grey, and is a dark red.
  From the side one looks into Lyra's. `underNose` keeps it a hole only from the rim up, or it
  is a notch twice as high as that of her portrait. Kael's rim is lower, and his does not need it.
- The cheek lights the side of the nose that faces it. That side had a third to a half of the
  light it has in the portraits. The skin there reads the widest of the three blurs 12 mm further
  out (`vesper_beside`).
- The mesh is too coarse for the fold behind the wing. `vesper_fold` draws it in the atlas,
  because in the chart the side of the wing has hardly any width and the line smears over it.
  [`grow.py`](footage/grow.py) takes out the painter's own where it is a hard line, or there are
  two side by side.

The tip has fewer pores than the cheeks, not more, and more gloss.

[Hair](fibre.mjs) is made of opaque locks with a masked ribbon on each, and of
hairs drawn [one by one](strands.mjs): the brows, the lashes and the short beard.
Such a hair is a ribbon three times as wide as itself, marked by a `u` below
zero. The shader works out how much of each pixel the hair in the middle covers,
so it gets faint instead of flickering, and it is gone where a pixel is wider
than 2 mm. The lower lashes hang: when they pointed at whoever stands there, they were a row
of dots. Locks fray by their height above the skin.

For a portrait the ribbons on the locks are only guides. The renderer [grows a
full head of hair](../src/hair.rs) along them the first time it shows a haircut, and
draws no locks but those of locs. It is made of 5,000 to 20,000 ribbons, most of them one to
four millimetres wide with three to twelve hairs each, which turn to face the camera. This
takes at most 180,000 triangles a haircut and 17 MB of memory, and nothing of the download:
a guide says how long the hair on it gets, and how tightly it curls. The
software renderer never grows it. Contrast between hairs fades where they are thinner than a pixel.

- **It grows out of the skin.** Each hair begins at a place on the scalp and bends into its
  lock from there. The [hairline](fibre.mjs) is a line around the head, drawn in
  millimetres, with a peak and bays at the temples. A model holds how far each point of the
  skin is behind it. The hair gets denser over two centimetres from there, the line itself
  swings by a few millimetres, and what grows at it is finer, and some of it short.
- **It is held.** `Style` says how: hair that is tied runs over the head by the shortest way
  to its tie and all of it goes that far, spikes close to a point, and the rest ends where it
  likes. A few strands beside a face are neither, and are drawn hair by hair. They are too
  thin to carry a metal clip, and a figure with locks has neither them nor clips: as locks they were
  straps. Locks turn under at their ends, which would be loops of hair, so
  those are straightened.
- **Hairs keep together** in wisps, which wave, close towards the tip and differ in color.
  The wisps of a lock lie side by side, for a gap between them is a black slit. One hair in
  seven belongs to none and stands off the head, a single hair against the backdrop.
- **Inside of each lock** are darker ribbons with nothing between their hairs, up to half as
  wide as the lock. Without them one sees the head and the room through the hair. They are
  only where the lock is two centimetres behind the hairline, and end before its tips. A
  curl that comes within three has none: on a forehead they were a black comb.
- **A beard** grows out of the face in the same way ([`beard.rs`](../src/hair/beard.rs)), where
  the edge of the painted one is, which the model holds in millimetres (`beardLine` in
  [`fibre.mjs`](fibre.mjs)). It is hairs of 3 to 12 mm, longest at the chin, three to a ribbon
  and single ones among them. They lie the way of the jaw, and end before the lip. Along the
  cheek and the neck they get fewer and shorter. They have the joints of the face, and its
  expression moves each by its root, as it does the brows and the hairs of the model
  ([`roots.rs`](../src/hair/roots.rs)): `Wardrobe::whiskers` in
  [`template.rs`](../src/render/avatar/template.rs) adds up the morph targets of the skin
  there, once a frame. The skin below is in their shade, which is most of what is seen of a
  beard on a whole figure. It takes 36,000 triangles in a still of a face, and half of them
  in one of a whole figure. In motion that is a half and a fifth. It takes 8 MB of memory,
  with morph targets for its corners it would be 24, and casts no shadow. A figure that is no
  portrait has the painted layer, and close up the hairs of the model on it.
- **The scalp lies in its shade.** No map has a shadow of single hairs, and where they are
  few the scalp shone between them like a cap. So it gets less light, the less of the sky it
  sees below the locks (`combed` in [`sunlight.wgsl`](../src/render/sunlight.wgsl)).
  That was baked for each haircut, and is blurred here, for the locks left dark spots.

**No room shows through the hair.** A hair is thinner than a pixel, and alpha-to-coverage
gives a third of a pixel the same sample every time: ten ribbons of a third hide no more than
one. So some hairs of a ribbon are drawn as wide as a pixel and the others not at all, as many
as together cover the same (`vesper_ribbon_hairs` in
[`shade.wgsl`](../src/render/avatar/shade.wgsl)). A hash of the ribbon and the hair says
which. While the figure moves they stay the same ones, so nothing swims on the screen. A still
adds up many frames, each with other hairs, and there they are thin again.

While the figure moves, only a part of the ribbons is drawn, and each is wider. They are
in such an order that the first of them, however many, are spread evenly over the head.
There are the fewer the wider a pixel is: about half for a face 1,200 pixels high, and a
fifth for a whole figure. More come while the figure settles: a still of a face has all, and
one of a whole figure half, where that changes a visible amount in 1 of 2,000 pixels.
In motion a light hair over a dark gap would flicker, most of all in the highlight of long
straight hair. So a hair spreads over two pixels, and the highlight is half as wide again
and as much fainter, until the rest are back.

All lamps of the fitting room shine on this hair, and one behind the head lights up
its edge. It casts its own shadow in the maps of the lamps, for the shadow of locks
is a hard edge on the forehead. The inside of the locks does that, with one in eight of
the other ribbons and half of the joints (`Hair::coarse`): 8,000 to 38,000 triangles in each
of six maps, where all ribbons were 150,000 to 195,000. A hair takes few samples of
each map, for its own grain hides theirs. Hair has the shine of strands and not also that of
a surface, which lay on the crown as a gray haze.
[`surface.wgsl`](../src/render/avatar/surface.wgsl) alone lights it: without the engine's
light for any material, a frame of a face costs about half.

The creator uses alpha-to-coverage on all hair with 4× multisampling, and so does the pit at low
quality or with a software renderer. Otherwise the pit has one sample to a pixel and adds up frames
([`temporal.rs`](../src/render/temporal.rs)), so there `vesper_covered` in `shade.wgsl` keeps
or drops a whole pixel, another one in each frame. Without that a lock was a solid strip with
a hard edge. It writes depth, so nothing has to be sorted. Only a grown beard leaves the depth
of the skin: the temporal pass does not know how its hairs move with a mouth, and takes the
motion of what it finds at the depth of a pixel. Before, a beard broke up into single pixels
while somebody spoke. Light
glances off a strand, goes through it at the edge of the head, and comes back
from inside it in the color of the hair. The [occlusion baker](occlusion.mjs)
measures the sky visible around the fitted locks from 72 directions. Each quadrant
of a 1024² atlas packs four haircut masks. [Additional cuts](haircuts.mjs)
include tapered fades, curls, locs, plaits and buns. The ponytail shares the braided crown
and the shaved style bypasses the map. Ordinary glTF viewers see zero
occlusion strength because they cannot select a channel by style.
The short beard, brows and lashes follow the facial expressions. On a figure that is no
portrait, close detail enters below 8 m and leaves above 10 m with game LOD enabled: all single
hairs and masked ribbons are part of it, 23,300 triangles for Kael in everyday
clothes and 16,100 for Lyra. From further away brows and beard are painted, and
hair is its locks.

With the first figure in the pit the renderer asks for the programs of all that both
models can wear, as a portrait and otherwise, behind the page that covers the arrival
(`Template::swatches`). A
translation takes seconds on a cold cache, and what is not translated yet is left out of
the picture: the next player to come into view would arrive in pieces.

[Secondary motion](../src/secondary.rs) solves six pinned ponytail links,
spring motion for short styles and hems, and a [two-edge cloth panel](../src/secondary/drape.rs)
on the cowl. The final head and spine poses anchor the simulation after IK.
It runs only for close characters, freezes on held frames and resets on
large jumps, style changes and reduced motion. The depth and color passes
share the same [vertex displacement](../src/render/avatar/deform.wgsl).
Head and shoulder collision is approximate. The exported GLBs have the
rest shapes and skinned animation. The guide simulation and light response
run in Mob Pit and are not baked into the five portable animation clips.

## Faces that move

GNM v4 has [68 movements with a name](https://huggingface.co/google/gnm-v4), one for each thing
a headset can see a face do. [expressions.py](expressions.py) makes 25 of them, and takes them
over vertex by vertex. They take the place of the studio's twelve expressions, which are written
in the 383 shapes that all heads of GNM have in common: there a pair of funneled lips is up to
9 mm off.

| Movements | For |
| --- | --- |
| `jaw_drop` `lips_toward` | Every sound, and lips that are shut while the jaw is not: the second takes back what the first does to the lips |
| `lip_pucker` `lip_funneler` `lip_stretcher` `lip_pressor` `lower_lip_suck` `lower_lip_depressor` | u and w, sh and o, e and s, p, f, and the lower teeth |
| `tongue_up` `tongue_out` | t and l, th |
| `upper_lip_raiser` `lip_corner_puller` `outer_brow_raiser`, left and right | What shows when it is uneven |
| `lip_corner_depressor` `chin_raiser` `cheek_raiser` `nose_wrinkler` `eyes_closed` `lid_tightener` `upper_lid_raiser` `brow_lowerer` `inner_brow_raiser` | The rest of six moods |

They are made of 42 of the 68. The other 26 are looks that no mood here has: puffed cheeks,
dimples, a jaw to the side. One more costs about 10 kB of the download for each model and no
time of a frame unless it is used. Beard and brows have no copy of it: a hair goes where the
skin under its root goes ([`roots.rs`](../src/hair/roots.rs)). With copies it was three times
as much. In all the movements take 0.5 MB of the download, and 8 MB of
graphics memory for each model, however many people wear it. Steps of 1/65,536 m keep them
small: the twelve before them, which had none, took more of both.

- **By name.** A GLB says what each of its keys is called, and a part has only those that move
  it by 0.05 mm or more. [`Features`](../src/render/avatar/features.rs) finds them when a model
  loads, and refuses one that lacks a movement or has one that nobody knows.
- **Light on skin that moved.** An importer that finds no normals for a key leaves those of the
  face at rest, and then a smile has no folds. They would be another 190 to 220 kB of the
  download for each model, about as much as the movements of the skin. So
  [relief.rs](../src/relief.rs) works them out of the mesh when it loads.
- **Teeth** are blocks of twenty points in GNM. [mouth.mjs](mouth.mjs) rounds them off.
- **Moods** come, hold and go in [face.rs](../src/face.rs): joy, surprise, fear, anger, pain and
  effort. The eyes lead and the mouth follows. One side does more, the other one in the next
  person, and nothing holds quite still. They stand in a ring, so that what lies between two
  neighbours is a face too. That ring is the pad of the creator, after
  [Russell's circumplex](https://doi.org/10.1037/h0077714) of 1980. Blinks go on below all of it.
- **Speech** begins with text, and no sound is played. [speech.rs](../src/speech.rs) knows the
  words that English spells badly, reads the others by rules for letters, and takes sounds as
  they are in brackets: `[K EY L]`. It has 23 of them, as far as they can be seen: p, b and m
  are one. It owns the mouth: a mood keeps its brows, lids and cheeks, and under a third of
  what it does with the lips. Each sound says what it needs of jaw, lips and tongue. They go
  from one sound that needs them to the next one that does, 0.17 seconds ahead at most, so
  "too" has round lips before its t. On p, b and m the lips meet whatever the mood is: a test
  measures that on both models. Stressed syllables move the brows and the head.
- **Who says what** is not decided here. `window.mobpit.say(key, text)` gives a line to anybody
  in sight, and chat, a script or a microphone could do the same. Residents greet a player they
  come up to, and players talk to an animal that they pet.
- **In the pit** a face answers what the game already knows: a hit hurts, and who did not expect
  it is startled first. A blow is an effort, and so are a dash and a climb. Who guards, or winds
  up for a blow, is angry. A long fall is frightening, and someone with little health left does
  not look well. It fades between 12 and 16 metres, where nobody sees it.

## Character creator

Sign in at `/pit`. A new account opens the creator automatically.
Use separate browser profiles to check multiple players.

Press **U** to reopen the creator. Drag to rotate or use the arrow keys
on the canvas. **Appearance** offers two frames, five starting builds and
16 haircuts. Choose **Proportions** and check **Front**, **Side** or
**Back**. Shoulders, chest, waist, belly, hip width, seat depth, thighs
and arm size adjust independently. Try **Lean**, then reduce **Seat depth**
to flatten the rear profile without narrowing the hips. Select the number
beside a slider to reset just that adjustment. **Reset shape** restores
the default build and proportions. **Reset** restores the saved character.
The relaxed standing pose allows extra space for wide builds and pouches.

**Equipment** includes 20 [outfit presets](collection.json). Mix any of
the layers, footwear, eyewear, accessories, armor, weapons and dyes.
**Face** and **Feet** move in for a close-up. **Strike** chains attacks.
**Guard** and **Fly** toggle poses. **Escape** discards the draft.
The pad below the name is for the face: pick one of six moods around it, or drag for
anything in between and for less of it. **Say** has the character speak the line beside it.
Neither is saved. The private stage uses the game's WebGPU skinning, materials, facial
animation and equipment rules. Other players see changes only after a
confirmed save. The world keeps running during a fitting.

Use the two menus above the character to inspect a fit in **Studio**,
**Sunset**, **Moonlight** or **Portrait**. **As worn** shows the live body and the
condition of pieces still equipped. A replacement appears clean until the
room confirms it. **Clean**, **Rain**, **Battle wear** and **Ash** show
temporary samples. Closing the dialog resets the menus. These samples
cannot change saved wear, health, rewards or the room's weather.

### The fitting room's light and camera

The creator is a photo studio, and the numbers are those of one. Each of its
four lights ([`SETUPS`](../src/render/fitting.rs)) is a key lamp and a rim lamp
with a place and a size in metres, and what the room gives back from above and
below. The places are from the face, so that everyone has the same light, tall or
small. **Studio** is a softbox of 90 × 120 cm at 2.1 m, 25° above the eyes and 42°
aside, a strip of 30 × 120 cm behind the shoulder and grey paper; **Sunset** the
low sun through a square metre of silk; **Moonlight** a cold lamp behind 160 cm of
cloth and a warm bulb. **Portrait** is a round softbox of one metre at 1.6 m, 25° above
the eyes and 40° aside, in a dark room: one cheek gets four to five times the light
of the other, and the same paper is nearly black. A key much higher than that is
behind the upper lid for an eye, which then has no glint, and leaves the sockets
dark: look at Kael's eyes after you move one.

- **Shadows** are as soft as the lamp is wide: sharp where a collar meets the
  neck, wide where an arm hangs away from the body. `seen` in
  [`sunlight.wgsl`](../src/render/sunlight.wgsl) takes the width of the light,
  which the sun of the pit passes as it was.
- **The fill** has shade too. Four more shadow maps look at the figure from all
  around, and [`stage.wgsl`](../src/render/stage.wgsl) counts how many of them a
  place sees. That keeps the light of the room off the throat, the inside of a
  collar and the body under an arm, and leaves the key alone.
- **The lens** goes from 45 mm for a figure to 85 mm for a face, from farther
  away, so that the framing stays.
- **The picture** is added up as light and then
  [developed](../src/render/develop.wgsl): a film curve, corners that get a
  little less light, fine grain.
- **A still** begins 1.8 s after the last input, or after the arms are down from a
  fight. The figure comes to rest, and 64
  frames, each through another point of the pixel, the lens and the lamps, are
  added up ([`still.rs`](../src/render/fitting/still.rs)). That gives a depth of
  field at f/5.6, focused on the closer eye, shadows of the real lamps and edges
  without steps. A wider lens leaves no hairs at the back of a head. The light
  inside skin is drawn again for each of them. After that the room only shows the
  picture until something changes. With reduced motion it begins after 0.3 s.
- **While it moves** the figure gets what the device keeps up with. The creator has
  the pit's own [frame pacing](../../../../js/src/game/frame-pacing.ts): when
  frames take longer than 36 ms, or the queue is full, a moving frame has fewer
  pixels, 1 million at the least. From there until it rests it goes without the four
  maps of the fill as well, and with half as many hairs. A still never goes without.

A shader that mirrors the lamps can ask `softbox(lamp, place, ray, rough)`: 0 is the
key and 1 the rim, both from 1.15 times as far away as they hang. Place and ray are in world
space. Times the colour of the lamp it is what a mirror shows that way: a rectangle
with a hot middle, and the wider and fainter the rougher the mirror. It is 0 in the
pit, and `STAGE` is false there, so that the pit compiles none of this. What a
[portrait](#portraits-in-the-pit) has of it there depends on `PORTRAIT`. A software
renderer gets the key's shadow and the film curve, without the other maps, the still
and the grain.

| Settled kills | New items | Effect while equipped |
| ---: | --- | --- |
| 0 | Everyday clothes, leather pieces, jackets, civilian footwear, eyewear, pendant, gaiter and belts | Fists and basic guard |
| 1 | Longsword, saber, battle axe, war hammer, mace | Shared melee combo and +5 damage per strike |
| 2 | Round shield, kite shield, buckler | An active frontal block absorbs the full monster hit |
| 3 | Skyweave boxers | Hold **Q** on foot to rise, hover and fly. Release to land |
| 4 | Tunic with lining, cowl, belt | Cosmetic layers |
| 5 | Steel boots, shoulders and forearm gear | Each absorbs one damage per monster hit, minimum one on a damaging hit |

All five weapons use the same combat timings and reach. Weapon trails
follow the fitted blade or striking head. Character size and clothing
do not affect the collision capsule or damage range.

This progression is a prototype rule. The room counts committed kills.
An item can be previewed before it is earned. Clothing can cover the
Skyweave without disabling it. Equipping regular boxers removes lift.
Flight shares the normal horizontal collision sweep and room handoff.
Its 3.35 m ceiling uses the room height datum to fit the replicated Z range.
Swimming, diving and rowing retain their own movement rules.

### Which part gives it away

A look at a render says that it is one, not why. [`swap`](swap) asks people who know
nothing, one part at a time, and in both directions: our render with the hair, the
eyes or another part of a photograph in it, and the photograph with a part of ours.

```sh
bash vesper/swap/shoot.sh <shots> "Everyday+cut=6"                  # Kael and Lyra, four sides each, in Portrait
uv run vesper/swap/photograph.py <shots> held --hair short          # a photograph over each: two to three minutes, 31 GB
uv run vesper/swap/mix.py <shots> held --into photograph            # eight conditions of each
uv run vesper/swap/judge.py lay <shots>/mixed <out> --each 6        # 48 sheets of eight pictures
uv run vesper/swap/judge.py score <out> --set into-held             # reads <out>/answers/<sheet>.json
```

- **The direction.** While anything in a picture gives it away by itself, no other part
  can change the score. Our own render stayed at 94 to 98 of 100 with photographed
  eyes, nose, mouth, ears or neck, because its hair was still ours: only the hair (−14)
  and the clothes (−5) moved it clearly. So parts of a face are ranked in the
  photograph, where hair and shirt are photographed too.
- **The photographs** are painted by the model of the [skin](#photographed-skin),
  over the depth and the broad light of our own picture, so that person, pose and
  light are the same. `held` follows the shape of the mesh to the end and shows what
  is wrong with its surface. `free` follows it for one step and has a shape of its own.
  Such a head is turned and placed as the painter likes (30 to 40° where ours has 60°), so
  of `free` only the front can be swapped.
  Long hair and earrings hide what is to be judged and throw shadows on it: the short
  cut leaves face, ears and neck free. Run one painter at a time.
- **The conditions** are in [`mix.py`](swap/mix.py). `seam` has a part of the same
  picture in it, taken again or turned by 1.5°: if judges find that one worse than the
  untouched one, they see the seam and the others say nothing. A part keeps the size and
  turn of the whole face and is only moved. Ears differ too much for that: mark their
  top and lobe by eye, in `<shots>/held/ears.json`.
- **A change** of one part is judged against the part as it was. Mix the new pictures with
  `--base <shots>/mixed/into-held` of the earlier round, or the photographs get the tones
  of the new skin. Mix the old ones again with `--place <new shots>`: a part goes where
  its greys fit best, so lips of another colour moved a whole jaw by up to two pixels, and
  one of the two pictures had a streak at its border. `mix.py` stops if such a picture
  differs from its base away from the part: a few stray pixels at the outline of a head
  once counted as eye, and left smudges beside it that the judges found before they looked
  at the eyes. Put `<n>-untouched.png` and each version of the part, by any name, in one
  folder. The photographs were painted over the mesh of their day: after a new fit of the
  head a part no longer lies exactly where they have it, and that counts against the new
  one.
- **The outline** of a head is the photograph's. Hair and clothes bring their own; every
  other part stays 3 mm inside both heads, and `mix.py` stops if one pixel of the backdrop
  has changed. This would cut through the far eye of a head turned 60 degrees: there our
  side of the face is moved row by row to where the photograph's ends, and both eyes are
  ours. Half of one eye on half of another, and then one of each, were what judges named
  first. Up to the fifth round parts went 8 mm out: turned mouths had a haze beside the lip,
  and a third of the answers named that and hardly one the lips. The mouth is the lips and
  the skin around them, and ends well above the edge of the jaw. With the jaw in it, judges
  saw a mask laid on the neck, for our jaw came without its shadow. To match
  its light to the neck would paint over what they are to judge. So jaw and beard are only
  in `face`. Look at whole pictures with a brightened backdrop, and not only at the part,
  before you ask anybody.
- **The border** of a part is bent to meet the photograph, and an eyeball is not. Up to the
  fourth round it was: irises had a straight side and the lamp in them was slanted, and
  judges named both. A part is not blurred to match. At the edge of a lid ours was clearly
  sharper than one photograph of six (1.0 against 1.3 pixels), but skin and iris were as soft
  or softer in all six, and would get worse.
- **A judge** gets a folder of eight pictures, no two of the same person from the same
  side, nor in the same condition if there are eight, and the text in `<out>/questions`.
  Give it nothing else: `key.json` and this page say what is compared. All pictures have
  the same size, grain and compression.
- **The score** is the probability in percent that a picture is drawn. `change` is what
  a part adds to that of the untouched picture of the same side, `±` half of its 95%
  interval, and `p` how often chance alone does as much. Below it is how often the
  reasons name a part.

### A face from portraits

The studio's sliders make a face that nobody has. [`shape/fit.py`](shape/fit.py) gives a
character that of some portraits: here two `free` ones, from the front and turned, and the
`held` one from the side.

```sh
node vesper/generate.mjs /path/to/gnm-studio --rest <rest>          # the head without any fit
uv run vesper/shape/fit.py <gnm> <rest> kael                        # shape/kael.json -> shape/kael.bin
node vesper/generate.mjs /path/to/gnm-studio                        # the models, with it
```

`<gnm>` holds `gnm_body.npz` and `gnm_head.npz` of the [GNM revision](#source-and-notices)
that the studio uses. Both `.bin`, 142 KB each, are in the repository, so the models build
without GNM or the pictures. The fit only moves vertices and costs nothing in a frame.

- **The marks** in `shape/<name>.json` are set by eye: up to 32 [points](shape/points.json)
  in a picture, the edge of the cheeks and the jaw, and from the side the line from the
  forehead to the chin and the one below the jaw. A third number says how unsure a mark is,
  such as a chin in a beard, or the brows of the turned portraits, which frown.
- **Ear lobes** of GNM end in a square corner, with or without a fit. The last step makes the
  skin round there. It moves about 210 vertices, none by more than 1.2 mm.
- **A front and a turned picture are not enough.** Both say little about how far a nose
  comes forward. With those two alone the marks met, and the noses came 4 and 8 mm too far
  and the foreheads fell back. Look at the clay from the side before anything else.
- **What has no mark is the average person's.** The fit starts from GNM's mean and not from
  the head we had. That one had forms that no person's shape has: the hollow in Lyra's cheek
  and the hard corner of the lower lip came from the studio's sliders, and stayed as long as
  the fit started there. A beard hides a jaw, and Kael had a double chin without the line
  below it.
- **Lips, lids and folds.** Lips stay closed. Lids lie on the eye as before: 0.4 mm away at
  the median and 1.3 at most, where it was 1.15. No triangle of the skin is turned over;
  the heads we had have one and three.

How it went is in the same file. Median and largest error at the marks, in mm, from the
front, turned and from the side:

| | before | with the fit |
|---|---|---|
| Kael | 1.8 / 8.8, 2.5 / 10.7, 2.5 / 9.6 | 0.6 / 5.7, 0.9 / 8.6, 0.6 / 3.4 |
| Lyra | 2.3 / 7.1, 1.6 / 7.3, 2.0 / 8.1 | 0.7 / 2.6, 1.4 / 5.8, 0.5 / 3.9 |

At 60°, in pictures that the fit has not seen, the median only goes from 2.1 to 1.8 and
from 1.7 to 1.5, the largest from 6.5 to 2.8 and from 6.1 to 4.7. The portraits of one
person do not agree with each other either: the largest errors are at the brows, the tip of
the nose and the chin.

After a new fit, bake the [skin](#photographed-skin) and the beard again, and rebuild models
and thumbnails. `LIDS` are moves and not places: on these heads they are within 0.3 mm of
what they were.

## Portraits in the pit

In the pit the player's own figure is the one of the creator: the same hair and beard that
[grow on it](#materials-and-secondary-motion), the light inside its skin, its eyes and the
threads of its shirt. So are the others that are close. [`closeup.rs`](../src/render/closeup.rs)
picks them, and `PORTRAIT` in the shaders is what they share with the creator. `STAGE` is the
creator alone.

- **Who.** The own figure always, and at high quality the twelve closest others up to 10 m from
  the eye. Whoever is one can stay one up to 12 m, so that nobody changes back and forth. From
  9.5 m four people in a row cannot be told from figures with locks at the game's size, at 8 m
  only in an enlargement, and at 5 m at once: locks begin lower on the forehead and are one
  mass. When frames are slow, automatic quality lowers the detail, and then four others are
  one, or none. The own figure stays one. Who chooses low quality sees none, as on the grid and
  with a software renderer.
- **Hair grows in a [worker](../../client/src/mobpit/hair-worker.ts).** It takes some tenths of a
  second. Until it is there a figure has locks, and one that changes its hair keeps what it had.
  One figure at most becomes a portrait in a frame. If the worker fails, or has no answer after
  20 seconds, the page grows that hair itself and stands still for as long. Hair of the same cut
  and share is there once for all who have the same model. Each model keeps the last 500,000
  triangles of it, and what somebody wears.
- **How much hair.** The own figure has 35% of its ribbons and any other 20%, as the creator has
  while a figure moves. They are as much wider, and beyond 3 m there are fewer. What is solid
  inside a lock comes first where it is little of the whole (`Hair::spread`): a fifth of big curls
  with a fifth of that had holes, and the sky was in them. Inside a flat lock it gets only a
  little wider (`FLAT`), or it comes out at the sides.
- **Skin.** All portraits share one atlas for the light inside their skin. The closest figure has
  a quarter of it, two millimetres to a texel on its face, and each of the others a sixteenth.
  That there is no more room in it is what limits them to thirteen.
- **Light.** There are no studio lamps in the pit. Its sun, its fires and its sky are all there is,
  and a figure gets more out of them than before. The sun shines through the edge of hair,
  and hair has soft shadow on the face and in itself. Chest, brow and cheeks keep the sky
  from a face (`vesper_open` in [`skylight.wgsl`](../src/render/avatar/skylight.wgsl)), which was
  flat without that. The eye mirrors sun and sky. Skin keeps the little warm light that stands in
  for scattering on figures with locks: under a blue sky deep skin is grey without it.
- **Hair stays as dark as it is.** With the sun behind the eye the first highlight of a strand was
  white in the pit, where the creator had a tint for it. With one sample to a pixel it broke up into
  white flecks: up to 130 of 255 on black hair, beside skin of 160. Now it has that tint for
  everyone, locks have less of it than single hairs, and both less than under the lamps of the
  creator, for the sun is brighter. Grey and fair hair were too pale in the shade as well, from a
  second sky that only hair had. That is gone. `black hair stays black` in
  [`mobpit-avatars-browser.mjs`](../../client/tests/mobpit-avatars-browser.mjs) looks at black
  hair from there.

**What it costs.** Hair once did not grow in the pit, because the code for it made every program
larger and 24 players 1 ms slower. Now only portraits have that code, in programs of their own, and
the others pay nothing. Milliseconds from the start of a frame until the GPU is done with it, on an
M-series Mac with 2.3 million pixels and much else to do (load 85 to 130). It is the best of
three rounds in which old and new took turns:

| People | Portraits | Before | After | of that the GPU | the CPU |
| --- | --- | --- | --- | --- | --- |
| 8 at 3 m | 9 | 29.9 | 34.0 | +4.1 | +2.0 |
| 24 at 3 m | 13 | 37.6 | 45.3 | +6.8 | +3.5 |
| 8 at 14 m | 1 | 23.8 | 24.6 | +1.0 | +1.2 |
| 24 at 14 m | 1 | 32.9 | 34.8 | +1.6 | +1.3 |

GPU and CPU work side by side, so the sum of those two is more than the difference. Low quality is
not slower. A crowd that comes into view at once took 500 to 900 ms for its first frame, and takes
about 220: the renderer no longer measures each of its parts there (`Avatar::cull_parts`).
On a street with some fourteen residents two to six are portraits, and there are 57 to 59 frames a
second instead of 62 to 65. With automatic quality there was no loss to measure.

One more portrait is about 0.5 ms. More than thirteen need a larger atlas: four times the 29 MB or so for
twice as many each way. To pay for them, pose a figure once for its shadow, its skin and its
picture, which do that one by one now. A portrait takes some 4 to 7 MB for a cut that nobody else has.

## Data and layering

- The [portable catalog](../../server/vesper/src/lib.rs) exports a v2
  schema to the editor. A saved character is three unsigned 32-bit words.
  `look` holds the frame, height, overall build, complexion, jaw, nose,
  eyes, facial hair, hair color, shirt and leg dyes and three haircut bits.
  `gear` holds twelve equipment slots, the outer dye and one additional
  haircut bit. Field descriptors retain the original low bits and can
  specify a separate high field. Use the [shared accessors](../../client/src/mobpit/outfit.ts)
  for both words. Bit 31 can be set in all three.
- `physique` holds eight independent signed four-bit adjustments from
  −8 to +7. Existing saves start at zero. The five profiles set these
  adjustments and overall build together. They leave height, frame,
  face, hair, skin, dyes and equipment alone. Gear presets preserve the
  high haircut bit. [The profile map](../src/physique.rs) changes the
  rest shape before skinning. [The renderer](../src/render/avatar/patterns.rs)
  builds only the relevant position and normal targets for each visible
  piece on first use, caches them per frame and shares the geometry.
  Each player has independent weights. The GLBs include the revised
  default shapes. The eight live body sliders are generated in Mob Pit.
- [The baker](wardrobe.mjs) cuts garments on both rest bodies and splits
  the body and tunic lining at triangle boundaries. Opaque layers hide
  covered triangles. The sport top and boxers provide base coverage.
  [Streetwear](streetwear.mjs) and [the denim jacket](trucker.mjs) include
  fitted linings, short and long sleeves, a sleeveless vest, jackets and a
  pullover. An open jacket can
  show the top color. Remove it to see the full garment and print.
  A sleeve takes its section from the arm inside it: the convex outline
  of each slice of the arm, plus the garment's own clearance. Under a
  long sleeve the arm and shoulder are hidden like the trunk under a top,
  and the upper arm under the [T-shirt](#a-garment-that-hangs).
  Jeans and trousers have low, ankle and tucked cuts matched to each
  [shoe or boot](footwear.mjs). [Accessories and equipment](equipment.mjs)
  use the same measured waist, neck, hand and forearm frames.
- The [input codec](../../server/sim/src/mobpit.rs) retains the 16-byte
  movement packet. Two fitting commands carry the three words and a
  matching tag. Both have `BED_TWO | BED_ONE | NO_COMP`, an optional
  `EXPLORE` and zero seed. The second also has `AIM`. Two seven-bit axes
  and the yaw and pitch fields carry the gear or physique word. Shot and
  delay carry the look or tag. Both prediction and authority consume the
  edit before movement, combat and gardening. A first half alone cannot
  change the player. The room accepts a matching second half within
  45 ticks. Legacy single-command edits retain the current physique.
- [The room](../../server/rooms/src/zone/wardrobe.rs) and [the player
  cell](../../server/crawler/src/lib.rs) each check earned choices.
  `crawler.save_character` uses the ticket principal and a character
  revision independent of XP. A successful change stores a private
  `crawler.figure_saved` event. Earlier character and loadout events
  still replay. Peers receive the confirmed appearance, equipment and
  visible wear. A door ticket carries a pending edit across rooms.
  Retrying a superseded revision returns the latest confirmed choices.
  Rebuilding scores reads kill events only.

## Condition during play

- **E** plus a direction on the ground marks the exposed clothes and
  shoes. A hit leaves a bruise on the side facing the attacker. The
  strength controls discoloration and the visibility of cuts. A full
  shield block can scuff the shield while protecting the wearer.
- Exertion adds perspiration. Water and rainfall darken fabric, change
  skin reflections and damp hair movement. A swim or sustained heavy
  rain washes off soil and soot on the body and mud on exposed items.
  Stored clothes keep their own dirt. Fire can leave a lasting scorch.
- Bruises and skin soot fade one grade per 30 seconds, including offline.
  Respawning clears the injuries. Tears, scratches and scorch marks stay
  on each item for now. Wear has no effect on protection or abilities.
- [The room](../../server/rooms/src/zone/condition.rs) sends a body word
  and a visible wear word with each player's state. These two unsigned
  32-bit fields have their own [packing rules](../../server/vesper/src/condition.rs).
  The inventory keeps separate wear for 48 items, including alternate
  pieces within each slot. Eyewear and dye choices are cosmetic.
  Room handoffs carry pending changes and transient moisture. The private
  `crawler.save_condition` command persists only changes to dry condition,
  independently of wardrobe revision and XP. A delayed receipt can add a
  permanent tear without undoing a wash. Unworn inventory stays private.
- [Surface shading](../src/render/avatar/condition.wgsl) uses fixed rest
  coordinates for damage, pigment, relief and gloss. Marks indicate
  direction and severity with predefined patterns. They do not locate
  individual contact triangles or cut holes through the mesh.

## Movement in Mob Pit

The WebGPU renderer keeps an in-place motion library in WASM. Both bodies
share 18 clips built from 16 recordings. [Animation credits](THIRD_PARTY_LICENSES.md)
cover the adapted data. The embedded clips provide the fitted stance,
grip, punches, flight and natural facial animation.

The [Booca football reference](THIRD_PARTY_LICENSES.md#movement-reference)
shows how runners load the outside leg before changing direction. Its
hip tracks also carry the player across the pitch. In Mob Pit the
simulation already moves the player, so the renderer takes the timing
of those weight shifts from changes in velocity.

- [The motion sampler](../src/motion_bank.rs) blends captured forward,
  backward and lateral steps at matching foot contacts. Third-person
  movement turns toward predicted velocity. Remote players can face a
  different direction from their velocity. Diagonals blend adjacent gaits.
- [Locomotion](../src/locomotion.rs) advances phase by ground distance.
  At 5 m/s the run mixes the neutral capture with a longer jog. Free
  hands follow the forearms as the opposite knee rises. Side steps use
  a quicker cadence and a wider stance so the trailing foot can gather.
  Backward steps land on the ball of the foot.
- [Foot support](../src/locomotion/support.rs) compares short and long
  averages of the player's velocity. The difference lowers the hips
  and tips the torso through a start, cut or stop. Reduced motion skips
  the lean. During contact, the renderer holds the sole near its world
  position and samples terrain or platform height there. On a tight turn,
  the free knee swings clear. If the other leg would have to stretch,
  the step shortens along the ground. The hold releases as the boot
  lifts and resets on a jump or position correction.
- [Action layers](../src/performance.rs) keep the sword swing independent
  of the legs. Damage, firing, landing and dash are visual responses to
  existing gameplay signals. The simulation owns hit timing and travel.
  Swim, dive, boarding and ice retain their procedural controls.
- [Melee poses](../src/melee.rs) layer original sword arcs, guard,
  parry and directional dodge poses over the shared motion bank. They
  use the fitted sword hand and equipped slots. A shield covers
  the chest on guard. The single sword intercepts blows across the body.
  [Combat timing and controls](../README.md#melee-combat) follow the room.
- [Swing and twist](../src/twist.rs) restores the controls before
  blending, then regenerates all 24 helpers after IK. Eyes and facial
  expressions have their own clock. The cutting edge follows the final
  hand pose.

### Open Mat motion

[Open Mat](../README.md#open-mat) loads a separate 575,454-byte bank.
The [input record](motion/sparring/inputs.json) pins the original sources
and the [clip record](motion/sparring/sources.json) lists roles, rates,
inclusive frame cuts, licenses and the bank digest. Twelve of the fifteen
sports takes have partners. The compiler centers each pair once, preserving
their relative spacing, and writes 22 joint rotations and a hip translation
per frame. A separate CC0 motion brings a fallen player to their feet.
Keep the [data credits](THIRD_PARTY_LICENSES.md#open-mat-practice) with
the bank. [Street combat](../../README.md#street-combat) loads the
same bank when nearby pedestrians or a live exchange enter view. Ordinary movement
continues to use the existing locomotion library.

#### Inspecting a joint

On Open Mat, pause a drill and enable **Joints** to see the projected
skeleton on both players. Tap a joint to follow it through the motion.
For overlapping fingers, twist helpers or joints behind a shield, choose
**P1** or **P2** and pick the joint by name. Drag to orbit. Choose **All
joints** to remove the ring. Step through contact and recovery with comma
and period. Focus the slider and use the arrow keys for eighths of a tick.
For a repeatable sweep, run these commands from the game client
directory after building the renderer and installing the client dependencies.

```bash
node scripts/audit-mat.mjs --out /tmp/open-mat.json
node scripts/audit-mat.mjs --arena --out /tmp/arena.json
node scripts/judge-mat.mjs --ticks cleave:16,cleave:28,sword-parry:14.625
```

Open the HTML file next to the JSON report. **Inspect** on a joint shows
the drill, player, cast and fractional tick for each peak. If the standalone
`Open-Mat.html` is in the output folder when the report is generated, **View
pose** opens that frame with a ring around the selected pivot. Append
`#kael/right_elbow` or `#lyra/left_knee` to a report URL to open that
joint directly. The second command captures the rendered skin and projected
joints at selected ticks from multiple angles. It needs a browser with
WebGPU. To render only flagged drill samples use `--failures /tmp/open-mat.json`.

For a freeplay recording, pass the same JSON file to both commands.
Each entry is `[id, armed, [[p1, p2], ...]]`, with one pair of unsigned
16-bit input masks per 30 Hz tick. The mask constants are in
[the sparring simulation](../../server/sim/src/mobpit/sparring.rs).
Here the first player starts a heavy cut and cancels into a dodge.

```bash
echo '[["feint",true,[[32,0],[0,0],[0,0],[256,0],[0,0],[0,0],[0,0]]]]' > /tmp/feint.json
node scripts/audit-mat.mjs --programs /tmp/feint.json --out /tmp/feint-audit.json
node scripts/judge-mat.mjs --programs /tmp/feint.json --ticks feint:3.875,feint:5
```

Custom reports save a copy of the input programs beside the HTML and
include the replay command for each peak. They omit the built-in drill
links because a recording may reuse a drill name with different inputs.

The native audit plays the client input programs in both cast orders at
240 Hz. It measures local rotation, change over a 60 Hz frame, pivot
speed and skin deformation after contact fitting and twist distribution.
All 88 transforms are covered. Ten terminal fingertips have no skin
weights, and section measurements need a closed material ring. Motion
bank and embedded GLB clips have their own tables. Raw GLB findings
describe the input before conditioning. Distances use inner body volumes,
sole points and equipment geometry. Standing actions need one supporting
shoe throughout a step and two in a settled guard. After a block the blade
must clear the defender’s head by a further 25 mm as the shield drops.
The neutral skin check excludes clothing, hair and facial morphs.
Separate regressions check the surface of the head against a missed jab
and a deflected slash. They also measure support on the default shirts,
sneakers and face through a shoulder throw and bridge. In a double-leg
and slam, the hand check follows the thumb and fingers past the wrist.
It measures contact with the skinned shorts, the direction of the palm
under load and the wrist angle on release in both cast orders.

Run the contact tests in the renderer directory with
`cargo test --lib sparring::quality`. To inspect a grip or release,
run `node scripts/judge-mat.mjs --ticks shot:22,slam:63,slam:74.125,slam:78`
in the game client directory.

## Rebuild animation data

The [source record](motion/sources.json) pins filenames, original hashes,
sample cuts and the digest of the locomotion and action bank. Its compilers read
only the Neutral takes from the original 100STYLE ZIP and nine GLBs at
the pinned Mesh2Motion revision. Source recordings stay in the ignored
`target/motion` cache. Rebuilding requires Node 22.12+, Python 3 and curl.
From the renderer directory run

```sh
npm install --prefix target/motion --ignore-scripts --no-save three@0.188.0
python3 vesper/motion/fetch-style.py
node vesper/motion/pack.mjs
```

The last command compares a fresh bake with the checked-in files. To
intentionally regenerate after changing the compiler, run
`node vesper/motion/pack.mjs target/motion --write`. An existing studio
directory with the same Three.js version can replace `target/motion` in
that command. Keep `poses.bin`, `sources.json` and the credits together.
To verify the practice bank alone, install the same Three.js version with
the npm command above, then run `node vesper/motion/sparring/pack.mjs`.
It fetches missing inputs from the pinned public revisions, checks every
digest, rebuilds in memory and compares both generated files byte for byte.
To intentionally replace them, pass `--write`. The practice build needs
neither the 100STYLE download nor the character authoring project.

Run `cargo test --locked --lib` for rig, motion and gameplay pose checks.

## Source and notices

Vesper 1.2.0 derives its body and facial data from
[Google GNM v4](https://huggingface.co/google/gnm-v4/tree/8d61589a34a9d2edbaf29a36bf280421f3aab632/v4_0).
Vesper adjusts proportions and anatomy, simplifies the mesh, fits clothing
and weapons, and adds materials and animation. This game export adds
the movements of the face, two sculpt targets, modular outfits, alternate hair
and shared scenes. It packs vertex colors and joint IDs into bytes and weights into normalized 8-bit or 16-bit values.
Each GLB records its source revision, parameters, modifications and GNM notices.

Keep [GNM-LICENSE.txt](GNM-LICENSE.txt) (Apache 2.0 and the MIT notice for
Salvador Medina's tongue geometry) and [MESHOPT-LICENSE.txt](MESHOPT-LICENSE.txt)
with the models. These notices cover their respective upstream components.
The [MIT license](VESPER-LICENSE.txt) covers our original Vesper work,
including wardrobe, hair, accessories and authored animation. The upstream
body data, geometry and captured motion retain their own terms. Distribute
the [animation credits](THIRD_PARTY_LICENSES.md) and source record with
the models and the baked animation bank.

## Regeneration

Normal builds use the checked-in files. Regeneration requires the external
`gnm-studio` 1.2.0 project, including `public/model.json`, `public/model.bin`,
its npm dependencies and Playwright Chromium. With Node 22.18 or later,
run from this directory.

```sh
node generate.mjs /path/to/gnm-studio
```

The script uses the studio's dependencies, checks the rig and clips, runs
the Khronos glTF validator and rewrites the models and notices in this directory.
A character with a `shape/<name>.bin` gets [that face](#a-face-from-portraits).

What the faces can do is in `expressions.json` and `expressions.bin`. To take other movements
out of GNM change `MOVES` in [expressions.py](expressions.py) and in
[face.rs](../src/face.rs), and run the script with three files of
[GNM v4](https://huggingface.co/google/gnm-v4) at the revision it names: `gnm_body.npz`,
`gnm_head.npz` and `gnm_openxr_head.npz`, 166 MB together. Then make the models again.

```sh
uv run expressions.py /path/to/gnm
```

Picker thumbnails are checked-in WebP sheets. After changing models or
the catalog, rebuild the renderer and run the following from this directory
with the game client's dependencies installed and a WebGPU-capable GPU.

```sh
node swatches.mjs
```

It renders both frames through the private fitting room in headless
Chromium. It writes `hair.webp` and `outfits.webp` in `client/src/mobpit`.
The fitting room always renders the player's own settings live.
