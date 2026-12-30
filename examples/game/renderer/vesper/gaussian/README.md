# A Gaussian avatar for Vesper

A spike, not a game feature. Nothing here is loaded by the game.

The question: painted footage of an actor looks photographic, but baked onto
the mesh it still looks like a game character. If the footage is fitted with 3D
Gaussians that ride on the mesh instead, how much closer does it get, at a
view and in a pose it never saw, and what would a browser pay for it?

## Findings

**Do not adopt Gaussians for the character. Adopt the way the footage is shot
and carried, and bake it to every visible surface.** The avatar is a large step
up from the plain mesh. But the same footage used as a plain texture on the
same mesh makes the same step, at an unseen view and in an unseen pose, for no
more than the cost of its textures. Photographs on every surface do most of the
work. Gaussians add a better hair outline.

Averages over four held-out views, two of the head and two from the hips up.
Each is a photograph of its own: it follows the broad colours of the others but
shares no pixel with them.

| At a view nothing was fitted on | PSNR | SSIM | Sharpness |
| --- | --- | --- | --- |
| 100,000 Gaussians | 22.58 | 0.653 | 13.5 |
| 400,000 Gaussians | 22.55 | 0.629 | 22.9 |
| The same footage as a texture | 21.99 | 0.604 | 49.1 |
| That texture, blurred by 2 pixels | 22.62 | 0.677 | 3.7 |
| That texture under the Gaussian hair and beard | 22.20 | 0.617 | |
| The photograph itself | | | 42.5 |

- The Gaussians lead the texture by 0.6 dB, and so does the texture once it is
  blurred. The lead is softness, not likeness.
- Four times the Gaussians fit the training views better (31.1 dB and 0.902
  against 29.9 and 0.863) and the held-out ones no better. The footage is the
  limit: where two views painted the same spot they match at only 22.9 dB on
  skin, 27.3 on hair and 21.8 on denim, and differ more in tone than in detail.
- The rasteriser matches a plain numpy one to 4e-7 and its gradients match
  finite differences, so a broken fitter does not explain the scores.

What looked good:

- The head, at any level angle and in the strike pose, close up.
- The outline of the hair. It ends in strands, the texture in a polygon edge.
- Seams. Tone steps between views melt together, where the unblended texture
  shows cut paper on cheek, neck and temple.
- Elbows and sleeves hold together. In the strike pose the 99th percentile
  stretch is 1.52. Binding to the blended joints looks the same as to triangles.

What looked wrong:

- Hands. Dark flecks, and claws once the fingers close. The texture is cleaner.
- The shoulder in motion. A blue smear stands off the armpit through most of the
  Slash clip and grows spikes in the follow-through. In the strike pose it is 23
  Gaussians that no view saw at rest, grown to 17 mm and more where 2 mm is
  typical. Dropping such ones clears the smear and leaves noise on the shoulder
  they covered. That surface needs footage of a second pose, for a texture too,
  though a texture fails more quietly: it fills in the nearest colour.
- Raised sleeves, which speckle.
- Folds. The painted reference of the pose bunches at the elbow and the avatar
  does not. Folds are shape, and neither method adds shape.
- The collar, with both methods. The painted jacket has an ordinary one and the
  model's is wide and open, so views put skin and denim on the same spot.
- The painter. From the side it lets the near arm hang and rolls the sleeves,
  behind the hem it shows a white band, and views from 35 degrees above have
  bright patches on neck and ear. One, the head from behind, grew a face and
  was left out.

Two mistakes worth knowing about. The first held-out view kept 97% of its
pixels from the training views, which made the score circular, so held-out
views now keep none. The first fit shared Gaussians out by surface area, and
hair, dozens of ribbons deep, took two thirds of them. Denim smeared until each
part got its share of the footage's pixels instead.

### What it would cost a browser

`cost.py` counts 71 layers of blending over every pixel of the actor at 100,000
Gaussians and 90 at 400,000, whatever the size on screen: 6.8 million blended
fragments for one actor drawn 768 pixels high from the hips up. The rest is
**estimated, not measured in a browser**, from the WebGPU timings WebSplatter
publishes (arXiv 2602.03207: 341,000 splats take 11.7 ms a frame on a MacBook
Air M4 and 20.9 ms on an MX350 laptop, of which sorting takes 2.0 and 9.1 ms).

| Estimate, 100,000 Gaussians each | One actor | Eight actors |
| --- | --- | --- |
| Download, packed to about 25 bytes | 2.5 MB | 20 MB if all differ |
| Skinning in a compute pass, light laptop | under 0.5 ms | 1 to 2 ms |
| Sorting, MacBook Air M4 | under 1 ms | 2 to 8 ms |
| Sorting, MX350 laptop | about 3 ms | 11 to 16 ms |
| Blending, MacBook Air M4 | 2 to 4 ms | 4 to 7 ms, at half the height |

One actor is affordable. Eight are not, on the laptops a browser game has to
run on. SqueezeMe (arXiv 2412.15171) shows three avatars of 60,000 on a Quest 3
at 72 frames a second. Legs were not shot, so a whole actor needs more.

### What the game would lose

- Outfits, haircuts and beards. Each combination is its own shoot and fit,
  here about 100 minutes of painting and 10 to 40 of fitting.
- Dyes and complexions, except as a tint over colour that is already baked.
- Physique and hair length. Moving the anchors with the morphs should work and
  was not tried.
- Wear, dirt and blood, which live in the mesh materials.
- Most lighting. Diffuse light from the mesh normals works (`--light`).
  Speculars and self-shadowing do not come with it.
- Depth. Splats blend, so effects, antialiasing and occlusion need care.

### The hybrid

Gaussian hair and beard over the plain texture is 26,000 of the 100,000 and
lifts the hair from 23.0 to 23.5 dB, part of which is again softness. It does
fix the hair outline. It still needs a sort, its own lighting and a shoot per
haircut, so try it only if hair with photographed colour still looks wrong.

### What to do instead

1. Shoot the whole dressed person and carry colour through depth, as `paint.py`
   does here, then bake it to hair, beard, eyes, trim, vest and jeans as well
   as skin and denim. The procedural parts in between are what still looks like
   a game.
2. Blend the views while baking, tone first. That removes the seams, the
   Gaussians' other advantage.
3. Then work on shape: the collar, the shoulders, and folds that depend on the
   pose. That is what separates texture and photograph once the colour is right.

This was judged on flat light against grey, where a texture needs no shading.
How well it survives the game's own lights was not tested.

## How it works

1. `../capture.mjs` shoots Kael dressed, in the rest pose: `actor` (hips up,
   16 sides), `actor-head` (head, level and from 35 degrees above),
   `actor-high` (hips up from 35 degrees above) and `actor-strike` (one moment
   of the Slash clip, only used as a reference).
2. `paint.py` paints a photograph over each depth pass with the local model of
   `../paint.py`. Views are painted in order. Each looks up what earlier views
   already showed of every surface point through the depth passes, keeps what
   they saw well and follows the broad colours of the rest. Going through depth
   rather than the skin atlas lets hair, beard and clothes agree as well as
   skin. Alpha 255 marks pixels a view painted itself.
3. `fit.py` puts Gaussians on the mesh, each tied to a point of a triangle,
   and fits offset, turn, size, opacity and colour to the footage. There are
   no view-dependent colours: the footage is lit flat, and they would only
   learn how the views disagree. `splat.py` is the rasteriser, a tiled,
   depth-sorted compositor in Metal with a handwritten backward pass.
4. `render.py` poses the model with its own skin (`rig.py`) and carries every
   Gaussian along with its triangle.
5. `mesh.mjs` draws the plain mesh from the same cameras, `agree.py` measures
   how far the painted views disagree, `control.py` scores the texture baseline
   blurred, `posed.py` draws that baseline in a pose, `cost.py` counts the work
   per frame and `sheet.py` lays pictures side by side.

## Running it

Everything is local. From `examples/game/renderer`, with `S` a scratch folder
and `DEPS` the folder `../capture.mjs` takes its modules from:

```sh
for shoot in actor actor-head actor-high actor-strike; do
  node vesper/capture.mjs $shoot kael $DEPS $S/shoots
done

# In this order: each view builds on those before it. The held-out views go
# last, so that nothing the fit sees was painted after them.
uv run vesper/gaussian/paint.py $S/shoots/kael $S/footage vesper/gaussian/prompts \
  actor-head/Rest_0_0{00,02,14,04,12,06,10,08} \
  actor/Rest_0_0{00,02,14,04,12,06,10,08} \
  actor-head/Rest_35_0{00,04,12} \
  actor-high/Rest_35_00{0,1,7,2,6,3,5,4} \
  --hold actor-head/Rest_0_0{01,11} actor/Rest_0_0{03,09}

uv run vesper/gaussian/fit.py vesper/kael.glb $S/shoots/kael $S/footage $S/fit \
  --count 100000 --steps 3000 --crisp 1

uv run vesper/gaussian/render.py vesper/kael.glb $S/shoots/kael/actor $S/fit/actor.npz $S/spin.mp4 --spin 96
uv run vesper/gaussian/render.py vesper/kael.glb $S/shoots/kael/actor $S/fit/actor.npz $S/slash.png \
  --clip Slash --time 0.7 --turn 0,-45
```

The reference of the strike pose is painted over a render of the avatar in it:

```sh
uv run vesper/gaussian/render.py vesper/kael.glb $S/shoots/kael/actor-strike $S/fit/actor.npz \
  $S/over/actor-strike/Rest_0_000.png --frame Rest_0_000 --clip Slash --time 0.7
uv run vesper/gaussian/paint.py $S/shoots/kael $S/strike vesper/gaussian/prompts --over $S/over actor-strike/Rest_0_000
```

`records/` holds what the scripts wrote for the runs above: every view with its
prompt, seed and model revision, and the scores.

`check.py` tests the rasteriser against a plain numpy one and its gradients
against finite differences.
