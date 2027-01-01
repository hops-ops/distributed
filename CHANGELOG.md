### What's changed in v5.22.0

* chore(game): ship only the packed Vesper models (#659)

  The built game UI was 0.1 MB under the 256 MiB limit of the program seal,
  and 86 MB of it were the plain Kael and Lyra models. The page read them
  only when the packed download failed, or with ?skin=classic.

  The page now loads only vesper-v3.zst. A failed or damaged download shows
  Retry. The renderer build no longer publishes the plain models and removes
  the copies that earlier builds left. They stay in the repository as the
  sources of the packed file.

* chore(game): build every house of Mob Pit from its own seed (#657)

  A house has its own length, depth, rooms, colours, porch, fence, hedges,
  shutters, windows and furniture, which follow from the seed of the world
  and its room. All 56 shapes fit and stand, and every room of them can be
  walked into. From afar it has its own size and colours too.

  More rooms have a house now, but none where the atlas sends people for
  something else. Thin sheets such as the panels under the eaves keep the
  seam between them. Two browser tests no longer hang or run out of time.

  Implements [[tasks/mobpit-house-seeds]]

  Co-authored-by: Claude Opus 5.6 <noreply@anthropic.com>

* chore(game): repair the faces of Vesper in the creator and the pit (#644)

  * feat(game): film Vesper control passes and project footage onto the skin atlas

  capture.mjs renders depth, view normal and atlas coordinate passes of a
  Vesper model for a scripted shoot. bake.py projects footage that follows
  those passes onto the GNM skin atlas and reports outline drift.

  Part of [[tasks/mobpit-vesper-actors]]

  * feat(game): frame Vesper head shoots from the eyes

  Part of [[tasks/mobpit-vesper-actors]]

  * feat(game): attach a photographed skin set to a Vesper model

  attach.mjs puts albedo, normal and roughness on the Skin and Body tone
  materials. It turns the tangents to the glTF direction, takes the painted
  blush and lips out of the vertex colors, and packs pores, thickness and
  folds into one tile for the game's shader. capture.mjs shares the PNG
  encoder.

  Part of [[tasks/mobpit-vesper-actors]]

  * feat(game): shade Vesper skin from its photographed atlas

  A filled emissive slot marks a photographed skin. Its color is doubled and
  multiplied by the chosen tone, and its relief and roughness replace the
  constants. Pores, thickness, folds, scalp occlusion, wet, dirt and bruises
  still apply. Painted beard, scalp tint, blush, freckles and mottling do not.

  build.sh packs a model with its skin set when vesper/skin/<model> has one.
  ?skin=classic loads the painted models. The bundle limit rises to 256 MiB.

  Part of [[tasks/mobpit-vesper-actors]]

  * test(game): compare painted and photographed Vesper skin

  Close-ups of the shaved, bearded Kael in the fitting room's studio light:
  face, jaw, scalp, forearm and chest. Both columns use one renderer build,
  the same poses and the barest outfit.

  Part of [[tasks/mobpit-vesper-actors]]

  * feat(game): paint a generated actor onto the Vesper skin view by view

  paint.py films a generated person through a capture shoot with Z-Image
  Turbo and the Fun ControlNet Union (Apache-2.0, mflux on Apple silicon).
  The depth pass sets the shape. Skin that earlier views painted and the
  backdrop are held fixed, so the actor stays one person and keeps the
  mesh's outline. Footage is transparent where a view only repeats the
  atlas.

  bake.py now merges several shoots, lets the best view of a texel win,
  and writes a skin set: tone-neutral albedo, and a normal and roughness
  map derived from it.

  Part of [[tasks/mobpit-vesper-actors]]

  * feat(game): shade Vesper skin from one photograph

  A skin set is now only albedo.jpg. Its normal and roughness maps were never
  measured, just filtered out of the albedo offline, so the shader does that
  while shading: four taps for the slope of fine luma detail, a blurred mip for
  roughness. With a real set on Kael the bundle shrinks from 50.7 to 26.1 MB
  and the model's textures from 288 to 113 MB.

  The painted model's pore, thickness and fold maps keep their slots, so the
  packed detail tile, the PNG decoder and the tangent flip are gone. The
  photograph fills the emissive slot as well, which still marks the skin. The
  bundle limit drops from 256 to 128 MiB.

  The comparison sheet shaves the photographed column clean, because the
  photograph brings its own stubble.

  Part of [[tasks/mobpit-vesper-actors]]

  * feat(game): paint a Vesper actor as one person across shoots

  Every view starts from noise. Skin an earlier view saw well is held, and
  skin it saw poorly is painted again: its broad colours follow the earlier
  picture for the first steps and are put back at the end, so a later view
  neither softens nor shifts in tone. Leading to the last step made new
  skin soft, because blurred latents also hold how fine the texture is.

  capture.mjs gains a crown ring for the head and closer torso, legs and
  arm shoots. A head shoot claims the head alone: the frame cuts its
  shoulders off. The bake spreads each footage pixel over four texels,
  skips backdrop that shows inside the mesh outline, takes bare skin (not
  stubble) as the tone, and writes one albedo.

  Implements [[tasks/mobpit-vesper-actors]]

  * feat(game): add Kael's generated skin set

  One albedo baked from 39 generated views of one actor: 15 of the head,
  then the whole body and closer torso, legs and arm shoots. Each shoot's
  prompt and record (model revision, seed, settings, views) sit beside it,
  and the models' licenses join the Vesper credits. No real person's
  photograph was an input.

  Implements [[tasks/mobpit-vesper-actors]]

  * docs(game): state the Vesper download with Kael's skin set

  [[tasks/mobpit-vesper-actors]]

  * fix(game): cut Vesper sleeves on the arm that wears them

  A sleeve was a tube of one fixed profile scaled to the widest part of
  the biceps. Measured at the middle of the upper arm it stood 28 mm off
  Kael's arm and 33 mm off Lyra's before the jacket added its own 16 mm.

  The arm frame now slices the body's arm across each limb axis and keeps
  the convex outline of every slice. A garment's pad is its whole
  clearance: 11 mm for jackets, 15 mm for the pullover, 7 mm for the cap
  sleeve, with 8 mm of ease at the cap and 5 mm at the elbow.

  A fitted sleeve cannot clear every elbow and shoulder in motion, so the
  body gains two parts. The arm down to the cuff and the shoulder under
  the yoke hide under a long-sleeved coat. The shoulder hides under a cap
  sleeve. The seam triangles between trunk and arm go with the arm.

  Both models and the outfit thumbnails are regenerated.

  Implements [[tasks/mobpit-vesper-garments]]

  * fix(game): keep Vesper legs out of the sleeve's body part

  The arm was told from the trunk by its distance from the midline alone.
  The outer thigh, calf and foot stand that far out too, so a jacket worn
  with shorts hid them. The arm is now also above the line the rest pose
  holds it on, and the baker refuses a body part that is both under a
  sleeve and under trousers or shoes.

  Implements [[tasks/mobpit-vesper-garments]]

  * feat(game): photograph the fabric of Kael's denim jacket

  A fabric set puts generated footage on the shell of one garment, made
  with the same capture, paint and bake steps as a skin set.

  Garments have no atlas, so the photograph lies on a chart worked out
  from the rest position every vertex already carries: the trunk unrolls
  about the spine, each sleeve about the line from shoulder to elbow to
  wrist. capture.mjs and the cloth shader hold the same few lines.

  The set is lightness only. Linear 0.5 leaves the dye alone, so every
  colour of the garment wears the same photograph, and trim keeps its own
  look. It fills the shell material's emissive slot, as with skin.

  attach.mjs now takes its sets by name:
    attach.mjs <model.glb> <out.glb> skin=<set> coat_4=<set> [studio]

  The download grows by 0.8 MB to 21.9 MB.

  Implements [[tasks/mobpit-vesper-garments]]

  * chore(game): shade Vesper characters in the fitting room

  The creator drew its characters without any shadow: its avatar programs
  were built with shadows off. The key light now has a shadow map of its
  own, two and a half metres across. Its 2.4 mm texels give the soft edge
  of a softbox, so a chin shades a neck and a jacket its shirt.

  Skin turns warm under the edge of a shadow, where red light travels
  furthest through flesh. Cloth and hair stay grey there.

  The wool weave laid its threads 4.2 mm apart, which read as sacking on a
  shirt and hid the photographed creases of the denim jacket. They are
  1.7 mm apart now. Both models and the picker thumbnails are rebuilt.

  Implements [[tasks/mobpit-vesper-shading]]

  * chore(game): cut the Vesper denim jacket from a pattern

  The jacket was a shell wrapped around the trunk with lapels and piping
  laid on top. It is now sewn from panels as a trucker jacket is: collar,
  placket, yokes, flapped pockets, front seams, waistband with tabs, and
  cuffs. Panels lap over each other or end in turned edges, so the cloth
  has a thickness, and large folds are part of the surface they lie on.

  The mesh carries the distance to its nearest seam. Up close the cloth
  shader draws topstitching, puckers and worn edges from it. The pit skips
  that branch.

  Denim comes in indigo, which is what the first coat colour now means for
  this coat. A photograph keeps its hues in that dye and gives any other
  dye its light and dark only.

  The shirt under an open coat lies on the body and is tucked in, and the
  front of the shorts spans the belly so the shirt stays inside them.

  Models have to be rebuilt with generate.mjs. The old jacket still renders,
  but too dark: it has no seams for the shader to read.

  Continues [[tasks/mobpit-vesper-garments]]

  * chore(game): light and photograph the fitting room as a studio

  The key and the rim are lamps with a size in metres: `seen` takes the width of
  the light, the sun of the pit passes its own, and an edge widens with the
  distance to what casts it. Four black lamps with shadow maps keep the fill off
  the throat, the inside of a collar and the body under an arm. The stage has a
  paper sweep that takes the light and the shadow of the figure.

  The lens goes from 45 mm for a figure to 85 mm for a face. Frames are added up
  as light and developed with a film curve, a vignette and grain. Once nothing
  changes, 64 frames through other points of the pixel, the lens and the lamps
  make one still with depth of field; after that only the developing runs.

  The pit compiles none of it: STAGE is false there. A software adapter gets the
  key's shadow and the curve only.

  The curve, sharpening, grain and lens sampling are adapted from threepipe
  (Apache-2.0), see vesper/THIRD_PARTY_LICENSES.md.

  * chore(game): let the portrait tool wait for a finished picture

  The fitting room refines what holds still. STILL draws are added to each shot,
  80 unless said otherwise, and 0 shows what a player sees while turning.

  * chore(game): scatter light in the skin of the creator

  Draw the light on the face and body into their atlas, blur it there by
  0.5, 1.4 and 4 mm, and let the skin read it back: shadows get a soft red
  edge. Only the character creator has this pass. The pit keeps its warm
  shadow edge.

  Close skin gets a second, broad highlight, and pores in millimetres in
  place of the tiled ones. Ears let light through by their own thickness,
  which the loader measures.

  * chore(game): give Vesper characters eyes that can be looked into

  The studio leaves the cornea off and paints a flat iris below the middle
  of the ball. The generator now puts the cornea back, paints one map with
  fibres, crypts, veins and an iris edge, and measures how far every point
  lies from the lids.

  The eye shader bends the view at the cornea and finds it on an iris
  2.6 mm behind, so the pupil stays dark and deep from the side. Lids and
  lashes shade the ball, a line of tears lies on the lower lid, and each
  key light is mirrored as a softbox. The shade follows a blink.

  Beyond ten metres only the map, the shade of the lids and the mirrored
  light remain. The models have to be generated again: the eye mesh, its
  UVs, tangents and map changed.

  * chore(game): draw Vesper hair strand by strand

  Brows, lashes and stubble are hairs with a root on the skin, and every
  haircut gets strands that grow out of the skin at its edge, lie on its
  locks and stand off them. Locks fray where they leave the skin, and the
  blunt triangles that made a comb of the fringe are gone. The shader takes
  the exact part of a pixel that a hair covers, and lights it with the three
  lobes of Marschner and Karis, adapted from threepipe (Apache-2.0).

  All single hairs are in meshes that are only drawn up close. The models,
  the bundle and the wardrobe pictures have to be rebuilt.

  * chore(game): choose haircuts and features in Vesper portraits

  A shot can now change the haircut, the beard or a color, and BUILD points
  to another build of the renderer, to compare two of them.

  * chore(game): bake cloth without its light or view edges

  `bake.py --even` divides the light and exposure out of each view of cloth
  and fades a view out before it loses sight of the surface. The default path
  gives the same bytes as before.

  The jacket's collar points, buttons and buttonholes move to where the
  footage paints them, and the yoke meets the neckline beside the placket.
  The models must be rebuilt.

  * chore(game): photograph the denim jacket on its new cut

  Eight views of the jacket as it is now sewn, baked without their light.
  The back seams move out to where the footage has them. The painter puts
  the back yoke 3 cm too high when seen from straight behind, so the two
  views beside it supply the yoke, collar and waistband there.

  The fabric chart leaves the chest and shoulder blades to the trunk inside
  the armhole. One photograph then fits both models, and Lyra's set is a
  link to Kael's. It adds 840 bytes to the bundle.

  The models and the renderer must be rebuilt.

  * chore(game): give the moving figure what the device keeps up with

  The creator has the pit's frame pacing now. While the figure moves, slow frames
  lower how many pixels it is drawn with, and at the lowest step it goes without
  the four shadow maps of its fill light. A figure at rest always gets the whole
  picture, and its frames say nothing about the pace.

  Before, only a software adapter waited for its queue. A slow GPU got as many
  frames as the browser asked for.

  * chore(game): keep the highlights of eyes from glowing on the stage

  The studio took the shoulder off bright pixels, because it develops the picture
  as a whole. The highlights that the eye shader paints are larger than the lamp
  they mirror, and turned the iris white at Sunset. Eyes keep the shoulder until
  their shader mirrors the lamp in its true size.

  * chore(game): make the peers test independent of how fast it runs

  It failed on a busy machine, for two reasons. Kael ran until the slower tab had
  seen it, and after some six seconds was farther away than the room replicates,
  so that Lyra's tab never saw the guard. And a tap of R is lost while the mobs
  have Lyra down or her last shot cools.

  Wait until both can play, run last, and press again until both have seen it.

  * chore(game): grow every hair of a Vesper portrait

  A haircut was a shell of tubes with a few loose cards on it. The generator
  now bakes one ribbon along each lock, and in the creator the renderer grows
  the head of hair from these: some thousands of narrow ribbons that face the
  camera, each with a few hairs that the shader draws, and short hairs that
  thin out over a centimetre at the hairline. The locks are the dark inside.

  It costs no download. The models lose the baked cards and strands, and the
  bundle is 2 MB smaller. The pit never grows hair, and draws the ribbons as
  cards below 8 m.

  Contrast between hairs fades where they are thinner than a pixel. That and
  a lighter inside bring the flicker of long hair back to what it was.

  The models have to be generated again for this.

  * chore(game): read denim wear from colour, not light

  The bake took the footage's brightness, so folds and lamps went into the
  cloth as dark streaks, and texels finer than a pixel of footage showed as
  smears. Folds leave blue cloth blue and wear does not, so --wear reads the
  balance of blue and red, blurs to what the footage resolves and leaves
  cloth that no view saw well plain. The picture shrinks from 870 to 74 kB.

  * chore(game): show white cotton where denim is rubbed

  Edges, roped seams, puckers and slubs let cotton through on any dye, near
  the camera only and not where a pixel is wider than they are. The indigo is
  as deep as the footage's now that no shadow is baked into it.

  * chore(game): keep pale denim free of blotches

  Cream is near white cotton already, so the photograph's wear only left grey
  patches and clipped streaks on it. The paler the dye, the less wear shows,
  and cotton never darkens the cloth it shows through.

  * chore(game): mirror the studio's lamps in the eyes

  An eye showed each lamp up to three times and a haze on top, which laid a
  veil over the pupil at Sunset. Now the film of tears mirrors the key and the
  rim themselves, once each, where they hang and as large as they are, blurred
  by how rough the film is. What lies behind the film has no highlight of its
  own, so a pupil in shade is black, and the output no longer needs a shoulder
  for eyes.

  softbox() takes the lamp and the roughness; the stage holds both lamps.

  The shade of the lids is soft at the pupil, stays with the lids when the eyes
  look aside, and closes at the outer corner. A dark brown iris keeps its ring
  and its fibres. In the pit, away from the camera, an eye mirrors nothing but
  the renderer's sun.

  The models need generating again for the new map of the eye.

  * chore(game): light hair with all lamps and spare slow devices

  The whole locks cast the shadows of the fitting room, and the grown hairs lie
  inside them. Each hair now looks for the lamps from 4 mm further out. A lamp
  behind the head lights the edge of the hair, as light that went from hair to hair
  does. Coverage between two quarters falls on other pixels in each frame of a
  still.

  At the lowest step of the frame pacing a moving figure has the hair of the pit,
  and every hair again once it rests. So a new haircut grows then, and not while
  somebody turns the figure.

  Curls have ten joints a turn, past the ends of their locks too, and so no more
  corners. Over the forehead of a fade the hair begins at the hairline.

  * chore(game): fold denim sleeves with the arms

  The cloth shader folds a sleeve at the elbow as it bends, from the
  shoulder point while the arm hangs and at the armpit when it lifts.
  Travel::sleeves hands it the joints once a frame. The armpit is dark
  only while the arm hangs, which used to be baked into the jacket, and
  its cloth spans the pit of a raised arm without tearing.

  Twill is the main structure up close: no lint, and rubbed cotton shows
  through thread by thread. Yoke hems no longer poke through the placket.

  * chore(game): weave denim thread by thread

  A three-over-one right-hand twill of dyed warp over white weft, 62 by
  44 threads to an inch, in place of a few cosines. Mirrored panels keep
  its hand, and jeans get ribs as fine as the jacket's.

  * chore(game): let denim wear run on across seams

  The bake takes the painted seams out with a median over 50 mm of cloth,
  so the back is one fade and not a patch between two seams.

  * chore(game): describe the sleeve folds and the weave

  * chore(game): let a raised arm lift the denim armhole

  It stayed with the ribs, so a guard opened a dark hollow at the back of
  the armpit.

  * chore(game): keep the simple hair of a slow device until it rests

  Without every hair and the depth of the fill a frame is fast. The pacing took
  that for a faster device, and brought both back in the middle of a turn, for a
  second.

  * chore(game): hang the creator's keys where eyes mirror them

  The keys of Studio and Moonlight hung 31 to 34 degrees above the eyes,
  where Kael's upper lid hides their reflection. They now hang 24 to 25
  degrees above and 42 to 45 aside, and light, shadows, scattering and
  glint all follow. Places are from the face, so that every body height
  has the same light.

  A reflector below the face stands for the fill in what mirrors the room
  and keeps an eye alive when the head turns away from the key. An eye
  looks for its lamps from 5 mm in front of the ball, which ends the
  speckle and the hard edge on the white in moving frames.

  * chore(game): give the first page of a browser test a minute

  The page load ran under the 30 s default of Playwright, which a cold
  Vite server on a busy machine can exceed before the game begins. Wait
  for the game alone, with one limit for the modules and the start.

  * chore(game): correct the size of the Vesper download

  * chore(game): choose features in fitting-room pictures

  The picture tool takes haircut, beard, dyes and complexion in the name of an outfit, and another renderer build through BUILD, to compare two.

  * chore(game): film a dressed Vesper and part the layers

  Capture shoots of a whole dressed person, a painter that carries earlier views forward by depth, and a baker that takes the light of the shoot out, blends tone before detail and parts skin from the hair on it. paint.py no longer averages the black of places that no view saw into its last tone step.

  * chore(game): put footage on the beard, hair, shirt and jeans

  Kael wears a photographed beard, brows, haircut, T-shirt and jeans as layers without a colour of their own, so every dye, complexion and beard choice stays. Photographed skin takes real skin's redness at the lightness of the drawn complexion. Haircut, shirt and folds are drawn close up only.

  * chore(game): draw fewer and wider hairs while they move

  A moving face had all of its hairs, each with the light of six shadow maps
  and of the engine's own material: 14 to 31 ms of GPU time on a fast machine.

  - The ribbons are in an order of which any first part is even, so one draw of
    fewer indices is a thinner head of hair. How many depends on the width of a
    pixel. The rest come while the figure settles, and a still has them all.
  - Few taps of each shadow map do for a hair, and surface.wgsl alone lights it.
  - The slowest devices get half as many hairs in place of the ribbons of the pit.
  - Light from all around goes from hair to hair: the dark of curls is not black.

  * chore(game): keep skin, beard and jeans of the footage

  The photographed haircut made blotches under grown strands, and folds
  painted into a T-shirt read as stains, so both layers go with their code.

  Jeans take their wear from colour alone, like the denim jacket. Without a
  beard a chin is shaved clean: its stubble was part of the brows' layer.

  The menu shows the complexion a player gets. The shader no longer derives
  it from a redder swatch, and it follows measured skin more closely: the
  first formula was too blue, which read as grey across the pit.

  * chore(game): photograph the skin and the brows of Lyra

  Both figures of the creator now have skin from footage. Hers comes from 39
  views of a clothed woman, made like his, and she can wear his beard.

  Cloth that the painter drew over bare skin is told by its grey and left
  out. One complexion covers face, arms and legs, which the footage had
  lighter and darker. Photographed brows stand where the mesh grows them, and
  the shade of a socket is left to the light of the game. Fair beards let the
  skin through.

  The jeans have their wear from a shoot of their own.

  * chore(game): draw the picker with photographed people

  The tool drew the bare models, so its thumbnails had painted skin. It now
  takes the models that build.sh dresses, which are the ones players see.

  * chore(game): take the cool cast out of the skin

  Where the footage had a lamp's shine or a trace of hair, the skin came out
  bluer than bare skin and looked mauve under the open sky of the pit.

  * chore(game): make each photographed layer with one command

  make.sh takes a layer and a figure and goes from the mesh to the committed
  files: it captures, paints the views of the records with their settings, and
  bakes. A face or a leg of another shape needs its skin or cloth made again.

  * chore(game): draw the picker with the warmer skin

  * chore(game): keep thin hairs and the shade under them steady

  * chore(game): translate both Vesper characters before the arrival

  * chore(game): keep the creator's hair out of the pit's shaders

  * chore(game): regenerate the Vesper models and their previews

  Both models come from the generator as committed, byte for byte the same in two
  runs. The previews are drawn by vesper/swatches.mjs from the same build.

  * chore(game): draw the picker with the joined build

  The hair of the previews is the line's steadier hair now, on photographed
  skin.

  * chore(game): search less for shadows inside the hair

  The most pixels of a head are hair, and 16 taps there cost a millisecond or more of a moving frame for nothing seen. Skin and cloth keep them. Previews from the final build.

  * chore(game): add a Portrait light to the fitting room

  A softbox closer by in a dark room: one cheek gets four to five times the
  light of the other, the paper is nearly black, and both eyes still mirror
  the lamp. Studio is as it was, and stays the one the dialog opens with.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): scatter light in skin over shorter distances

  Fitted to Burley's profile with the distances of the "nobody" demo, half to
  a third of those used so far, which looked like wax. Two shares are finer
  than a texel of the atlas: the second is lit in the pixel with a smoother
  normal. The photographed relief is halved, as less light hides it now, and
  the taps of a shadow no longer turn in step with the lamp.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): draw photographed skin on software adapters

  It was black there: the meshes of a software adapter have no tangents, and
  the relief of the photograph divided by their length. Kael has had this
  since his skin was first photographed.

  Photographed parts also cost such an adapter a second program. Parts
  without a photograph now have a pixel in its place, as with other maps.

  * chore(game): keep skin tone and shaved chins on software adapters

  In the pit, a software adapter drew photographed skin at half its brightness, and drew the shadow of a beard on every face, also on those without one.

  * chore(game): share a shader between photographed and plain parts

  Skin and jeans with a photograph in the emissive slot asked for a second program beside the parts without one. Every part now fills the slot, with one white pixel where there is no photograph. The relief of a beard is only drawn in the creator.

  * chore(game): draw the picker with the cheaper hair

  * chore(game): swap parts of a photograph into Vesper for judges

  Renders Kael and Lyra from four sides in the Portrait light, paints a
  photograph over each with the local model, and puts one part of it at a
  time into our render. Judges who know nothing score sheets of eight, and
  judge.py compares each part with the untouched render of the same side.

  The portrait test can replace shader text, open a fresh room for each
  shot and take a smaller view, which the part pass needs. paint.py can
  give the final tone correction a mask of its own; without one it paints
  as before.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): keep the creator's scattering out of the pit's shaders

  Only the creator writes how much light skin keeps. As a constant the pit's
  compiler need not find that out.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): put parts of Vesper into a photograph for judges

  While our hair and shirt are in a picture, no part of the face can
  change what a judge says of it. So the part swap also runs the other way
  round: the photograph is the base, and eyes, nose, mouth, ears, neck or
  the whole face are ours.

  - mix.py --into photograph; conditions have names instead of numbers
  - the nose and the mouth with the beard are parts of their own
  - a part keeps the size and turn of the face and is only moved, ears go
    where they are marked
  - the photograph gets our broad tones on skin only, after painting
  - short hair without jewellery, which leaves face, ears and neck free
  - judge.py takes any number of conditions and gives an interval

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): give each room of a Vesper portrait its own models

  With FRESH=1 every shot opens new rooms, and all of them got the models
  that were set last. A comparison of two sets showed the second one twice
  from the second shot on. Runs with one set, such as those of the part
  swap, were not affected.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): fit Vesper heads to marks in portraits

  shape/fit.py places the head before each picture, mixes the 170 head
  shapes of GNM until the marks meet and eases the skin over the rest.
  generate.mjs adds shape/<name>.bin after the studio's sculpt. Without
  such a file the models are byte for byte what they were, and none is
  committed yet: skin, lids and models are to be made again with it.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): count the last blow of the wardrobe test's hunt

  The test noted the profile as soon as five kills were saved. A blow can
  still land after that, and "saved" comes a message before the profile
  that counts it, so the board had one kill more: under load in 12 of 319
  hunts. Noted after the answered fittings, in none of 159. In all of
  them the board matched the cells.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): start the face fit from the average person

  What had no mark kept the forms that the studio's sliders made: the hollow
  in Lyra's cheek and the hard corner of the lower lip. The fit now starts
  from GNM's mean head. Marks below the jaw take away Kael's double chin,
  marks on the brows from the side his hooded eyes, and marks on the wings
  and nostrils give both noses their width.

  Lids are held to the sphere of the eye and lie on it as before the fit.
  No triangle is turned over any more; it was 18 and 4.

  Both fits, 142 KB each, are now in the repository, so the models build
  from a clean checkout. The models themselves are not rebuilt here.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): grow the creator's hair out of the skin

  Blind judges named the hair first of all that gives the creator's
  picture away: strips that end in mid-air, a shelf over painted stubble,
  a smooth shell.

  Hair now begins at a place in the skin and bends into its lock. The
  hairline is a line around the head with bays at the temples, where hair
  gets thinner, finer and shorter. Ribbons are narrower, wave together in
  wisps of different colors, and one in seven is a single hair that stands
  off the head. The creator no longer draws the locks of the pit between
  them, and every ribbon casts its own shadow.

  At most 180,000 triangles a haircut instead of 120,000. A moving frame
  takes no longer than before. The pit draws the same triangles with the
  same programs.

  The models have to be built again: they hold how far the skin is from
  the hairline.

  * chore(game): sew the T-shirt and hang it on the body

  The shirt was the body's own surface pushed outward, so it had no folds and
  looked inflated. The baker now cuts it flat, sews it and lets it hang, with
  two shape keys for arms held in a guard. The arm under the sleeve and the
  trunk under the shirt are regions of their own and are not drawn.

  The models have to be baked again before this shows.

  * chore(game): knit the T-shirt and lift its folds with the arms

  The creator draws jersey, seams, ribs and hems from the shirt's own pattern,
  so nothing tiles. The pit keeps the shape and the shade in the seams. The
  shape keys follow each arm and fade out from 7 to 9 m.

  * chore(game): soften the T-shirt's creases and set in its sleeves

  Seen from the side, a crease on the chest hid its own valley and left a
  grey patch with a cut edge. Three passes of ironing open it. The armhole had
  two faint lines: now a sleeve starts a millimetre under the edge of the body.

  * chore(game): photograph the skin again on the fitted heads

  The faces and Kael's beard are painted on the fitted heads and baked anew. The
  strands of the brows grow along the ridge that the bake measures, so --lift is
  gone. Views are joined by how neighbouring texels differ, which leaves no seam
  beside the nose. The ball of the eye gives way under the lids beside the outer
  corner, where it came through.

  kael.glb and lyra.glb are not rebuilt here.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): sharpen the creator's crown, bun and plaits

  What blind judges still held against the hair, most named first.

  The gold clips floated beside a few thin hairs, and those hung in an arc
  before the forehead. The creator no longer draws the clips, and the
  strands fall from the hair above the temple.

  The gray haze on the crown was the shine of a surface, added to that of
  the strands, behind a lens at f/2. Hair now has only its own shine, and
  the lens is at f/5.6 for a face too.

  What is tied goes to its tie by the shortest way that the head allows. A
  bun is smooth, and the thin ring around it is gone. The peak of the
  hairline is flatter, hair ends at the nape on the skin, and a single hair
  casts no shadow.

  Long hair hides the ear again and keeps its fringe, an afro shows no
  shell at its edge, shaved sides have no specks, and plaits begin at their
  ties and lie on the chest instead of inside the shoulder.

  The models have to be built again for the peak and the plaits. The pit
  draws the same triangles with the same programs.

  * chore(game): make the eyes those of the portraits

  The gaze sits 2.5 degrees higher, so no white shows over the iris. Each
  person has the iris of their portraits, ring by ring, and the eight colours
  of the menu are as dull as real ones. The lids lose the shade that the
  studio and the photograph had put on them, and get their crease back in the
  creator. Lashes stand in tufts, brows thin out at the temple, and the key of
  the Portrait light is round. A round of the part swap can compare several
  versions of a part in the photographs of an earlier one.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): hang the T-shirt twice and cut it like a real one

  The pit draws a drape on 12.5 mm threads, 9.7k triangles, and the creator one
  on 6 mm threads. The folds beside the armhole come from a flatter, longer
  shoulder instead of slack on the chest, which looked painted. The band is one
  curve round the neck, the seams run straight, and no pleat stays on the back.
  The pit keeps the lines of the hems, cuffs and seams.

  Both GLBs have to be baked again: the renderer now requires the part
  "Crew neck T-shirt fine".

  * chore(game): light the folds of a white shirt from the cloth beside

  In the creator a place that sees little of the sky now gets some of the light
  of the lamps from the cloth that hides it. The start of the fold beside the
  armhole was a gray smear, twice as dark as in a photograph.

  * chore(game): keep a pasted part inside its region

  A few averaged pixels at the outline of a head had the number of an eye in
  the drawing that says what is where. They counted as pieces of the eyes and
  brought smudges of our outline into the held pictures, 22 to 127 levels off
  on all eight. An eye is now only where a face has one, a part is blended in
  over 12 mm at most, and mix.py stops when a picture differs from its base
  further out than that.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): round the ear lobes of the fitted heads

  GNM ends them in a square corner, with or without a fit. About 210 vertices
  move, none by more than 1.2 mm, and no triangle turns over.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): put painted lids and brows where the mesh has them

  The painter's eyes sit 3 to 4 mm lower than the model's, so the lid with its
  lashes was baked onto the cheek as a red strip. eyes.json pairs places in
  the front picture with places on the mesh, and grow.py bends that part of
  the picture to meet them. The fold of the lid is the photograph's now, and
  the drawn one is gone from the shaders.

  Brows start and end in single hairs and cross more, the lower lashes are
  fewer, thinner and uneven. The iris has a dark ring, the pupil is smaller,
  the lids shade the ball more and a glint lies nearer to the pupil.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): make the creator's hair solid in every light

  The backdrop and the skull showed through grown hair. Ribbons that cover
  less than a pixel took the same multisample each time, so a stack of
  them hid no more than one. Of the hairs thinner than a pixel some are
  now drawn a pixel wide and the others not at all, chosen by a hash that
  stays the same while the figure moves, and every lock has solid ribbons
  inside.

  A few ribbons cast the shadow of all: 0.29 to 0.41 million shadow
  triangles a creator frame instead of 1.09 to 1.43 million.

  The steps on the bun, the wires beside the face, the loop at the back of
  the head and the hard edge at the temple are gone.

  * chore(game): leave straps and clips out of the pit's hair

  The forelock, the locks beside the face and their metal clips are not in
  the creator any more. With the next models the pit does not draw them
  either. Only the points along them stay, for the creator grows its
  strands there.

  A figure in the pit has up to 3,000 triangles and one mesh less, and the
  pit needs two programs less.

  * chore(game): soften the lid line and shade the far eye

  The black line along the upper lid was the painter's lash line on the flat
  rim of the mesh's lid. The rim is flesh in the shade now. Two hollows of the
  socket get light, and an eye whose lamp hangs across the nose gets a third
  less, in the creator only. Portrait has f/4, so the lashes of the farther
  eye no longer blur into one clump, and the outer ones are shorter and fewer.

  The swap harness bent eyeballs with the border of the part: irises and the
  lamp in them came out slanted in rounds three and four. It leaves them now.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): drop the plait's cuff from the renderer

  The rebuilt models have no metal clip on a plait any more, and nothing else
  was named after one. A renderer from here on is for those models: they are
  committed after it.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): count the rebuilt players in the README

  Triangles and bytes of the models with the hair, the shirts and the lashes
  of all three streams, the download that holds both, and the close hair of
  Lyra, which each stream had counted without the savings of the other.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): keep mobs off the dodge test's idle player

  Kael stood in the pit without a word while Lyra loaded. After two seconds
  a mob strikes such a player, and the blow marks the clothes that the test
  expects to be clean. It failed in 12 of 60 runs with 20 at once, and in 12
  of 12 with a sign-in that takes three seconds. He now sends the quiet
  stance that the page sends while it loads: in none of 60 and none of 12.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): let the wardrobe test wait for each answer

  It asked for a fitting again after a third of a second. If the first was
  saved just then, the room answered twice, and the second answer passed for
  that of the next fitting. It failed in 3 of 48 runs with 12 at once, in 5
  of 12 with inputs a quarter of a second late and in 12 of 12 with a third.
  The room answers every request once, so the test asks again only when it
  hears "busy": in none of these 72 runs.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): keep the creator's eye tones out of the pit

  In the pit's daylight at 3 m the whites were as dark as the skin and the
  lids were orange bands, so everyone seemed to squint. The darker white and
  the lids without their shade are made for the lamps of the creator, and the
  models carried both into the pit.

  - The white of the eye is the one of daylight again. EYE_TONE takes the
    light from the ball in the creator only.
  - The face keeps the studio's shade in COLOR_0. Alpha has the red that the
    creator wants, and only a portrait gets a face with it.
  - The strip of a brow follows the round ridge, which had come through its
    middle.

  The models have to be generated again.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): count the players with fewer lashes in the README

  * chore(game): regenerate the Vesper models and their previews

  Models, hair and outfit thumbnails rebuilt once from the joined hair,
  T-shirt and eye work. The renderer requires the part 'Crew neck T-shirt
  fine', which only these models carry.

  Implements [[tasks/mobpit-vesper-people]]

  * chore(game): grow Kael's beard and lead Lyra's hair into her bun

  The beard was a cloudy print with dashes on it. In the creator it is now hair that grows out of the skin and moves with it, and the skin below is only in its shade. The pit keeps the print.

  Tied hair goes all the way to its tie, and the hairs of a ribbon leave the skin at different places. Puffs over a forehead and their shine are toned down.

  * chore(game): draw half of the hair on a figure at rest

  A pixel of a whole figure has ten hairs in it. Half as many ribbons, each wider, look the same there: 130 to 490 pixels in a million change by more than 16 of 255. A face keeps all of them.

  * chore(game): keep the hair of plaits and tails on the head

  The bun gets more hair than its size, and hair that hangs from a tie got it too, so the partings were bare. At the edge of tied hair single hairs grow, not ribbons of three that look like one.

  * chore(game): describe the grown beard in the README

  * chore(game): lay painted lips on the mesh's, clear the eye corners

  The painted lips reached past those of the mesh: stripes and a bump on the
  upper lip, a light mark at the corner of the mouth and pale flakes under it.
  grow.py now bends the mouth onto the mesh as it does the eyes, gives both
  lips one colour with their creases left, and takes the painted lash tips off
  the skin outside the eyes. Paint only: no triangle, draw call or program.

  mix.py --place lays two states of a part at the same place of a photograph.

  The models have to be generated again to show it.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): sort the merged modules of the renderer

  * chore(game): count the last blow of the wardrobe test's hunt

  The test noted the profile as soon as five kills were saved. A blow already
  struck can still kill after that, so the board had one kill more than the
  profile. Noted after the answered fittings, it counts on both sides.

  With 20 at once it failed there in 2 of 40 runs before and in 0 of 160
  after. This is ea432f5d0 again, which the merge of main left out.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): keep pasted parts inside the photograph's own head

  A part went 8 mm into the backdrop and, with the mouth, down to the edge of
  the jaw. Judges named the haze beside a turned lip and a jaw laid on the
  neck, and hardly a lip. Every part but hair and clothes now stays inside
  both heads, bends to meet the photograph there as at its other borders, and
  mix.py stops if one pixel of the backdrop has changed. The mouth is the lips
  and the skin around them.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): thin out the beard's edge and close holes in the afro

  The beard ended in a line on the cheek and in a block at the sideburn.
  Puffs near the hairline were dropped whole, and the background was seen
  through the afro above the temples. Now they only have no wide ribbons,
  which are what looks like a black comb on a forehead.

  * chore(game): give Kael's beard the tone of the hair on his head

  It was so light that a whole figure had a shadow for a beard, although
  its hairs were seen close up. Its moustache never got the full tone,
  because it is narrow.

  * chore(game): shade the scalp under grown hair

  * chore(game): black pupils, lit whites and lashes for the creator

  The lamp in the film was a pale disc as wide as half of the pupil, pulled
  40% toward the lens: seen from 1.8 times as far away it is a small spot
  beside it. The reflector's smudge on the iris is gone. A white no longer
  has a dark side beside the nose, the upper lid throws its shade on the
  eye, and the ring of the iris is wide and soft. Lower lashes hang in
  tufts instead of pointing at the camera, and someone who comes to rest
  turns both eyes to it. Only eyes.mjs and strands.mjs reach the pit.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): keep an eye whole when a part ends at an outline

  A part stays inside both heads, and that rule cut through the far eye of
  a head turned 60 degrees: half of the photograph's lay on half of ours.
  Such an eye, with its lids, now stays the photograph's.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): grow a beard for a fifth of the memory

  Its hairs go with the skin by their roots, in place of morph targets for every
  corner, and each ribbon is one piece. For Kael 8.0 MB and 36,324 triangles, from
  44.8 MB and 99,664.

  * chore(game): close the slit in the bob and comb no temples

  The wisps of a lock were placed by chance, and where they left a gap one saw
  the dark inside of the hair: a black slit down the back of the bob. They now
  lie side by side.

  The dark ribbons inside a curl are as wide as half the lock, so one that ended
  8 mm behind the hairline still lay on the temple as a black comb. A curl that
  comes within 30 mm of the hairline anywhere along them has none.

  * chore(game): give the brows their width and the glint its size

  Judges who saw our eyes in a photograph named three things of Kael: brows like
  paint, a pinpoint in the pupil, and a black block where a brow should be.

  - The brows are as long and as high as the photographs' now, to the temple, with
    single hairs around what is thick. The skin above the lid needs no change: it
    was the brow that was missing there.
  - The block was the strip under the hairs, which gets opaque with distance. The
    creator does without it. The pit keeps it for brows from afar.
  - A glint is two thirds of a pupil wide, softer, and lies on the pupil at every
    angle, not behind the lashes.

  The tables count the thicker lashes of the next commit as well. Models have to be
  generated again.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): paste both eyes of a head turned 60 degrees

  The far eye of such a head reaches behind the outline of the photograph. Cut there
  it was half of one eye on half of another, and left out it was another person's eye
  beside ours: judges named both. Now our far side is moved row by row to where the
  photograph's ends, and the part takes in the skin around that eye. The six other
  pictures are what they were, bit for bit.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): grow the lower lashes on bare skin

  The photograph's own lower lashes were still in the paint, and those that grow there
  crossed them: specks. They are out of the skin now, as the upper ones were. The grown
  ones stand at the rim of the lid, thinner, and lean less across each other. A quarter
  more of the upper ones.

  Generate the models again: the skins have changed.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): hide the brow strip where the creator draws it

  A scene of the model files and the game show the same pieces, and a test holds them
  to it. In other viewers the strip fills the gaps between the hairs, as they do not
  have the painted brow under them. So the wardrobe wears it as before, and only the
  creator's shader leaves it out.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): break up the glint in both eyes

  Judges called it "the same centred dot of light in both pupils", a rendered
  eye. Its height and size already were those of the photographs. What differed
  was that it was one flat round white dot at the same place in both eyes. The
  film of tears is now uneven, and so is the lamp in it. Creator only: the pit
  compiles none of this.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): give Lyra's brows more and lighter hairs

  At 60 degrees judges saw dark strokes with a cut-off inner end and a sharp
  tail. 640 hairs for 460, over the width that Kael's have, longer and lighter.
  The inner end begins with fewer single hairs, and the tail thins out, for
  Kael too. 2,160 triangles more for Lyra within 8 m, none for Kael.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): rebuild both Vesper models and their thumbnails

  From the tree merged with main at #633. The models are byte-identical to
  those that the judges saw in round nine.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): give the size of the Vesper download as it is

  26,177,587 bytes with the new brows and lashes, from 25,945,766.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): rebuild the Vesper models with the grown beard

  Both models from the merged sources, and the picker's pictures of hair and
  outfits with them.

  * chore(game): hang the Vesper jackets on the body

  Every jacket was a shell at a fixed distance from the body, or from a
  drafting ellipse, so it followed each curve from an inch away. They are
  now cut from flat patterns and hung as cloth on the figure that wears
  the layer below: they rest on the shoulders and upper chest, touch the
  upper back and the top of the arm, and fall free below. Sleeves have the
  ease of a real sleeve instead of 9 to 12 cm.

  The denim jacket, hoodie, varsity, biker, leather vest and ranger tunic
  share one drape, one set of seams and one lining. The README has the
  gaps and sleeve sizes before and after. The models are not in this
  commit; they need to be generated again.

  * chore(game): show the beard and the cuts for the pull request

  Its description links to the pictures at this commit. The next one takes them
  out again, so main never holds them.

  * chore(game): take the pull request's pictures out again

  * chore(game): keep the painted beard where none can grow

  A software adapter does not draw the hairs of a portrait, but the skin
  shader left the paint out in the whole creator. Such a player saw a brown
  stain. Now the renderer tells the shader when it has grown the beard.

  * chore(game): take the dark rings from the eyes in the pit

  The studio bakes into the colour of the face how little sky a place sees.
  Under the eye the pit laid that on skin which the sun and the sky leave
  darker than the cheek already: 0.51 of the cheek under Kael's eye at 3 m,
  where the portraits have 0.67 to 0.83. It now is 0.68, and 0.77 for Lyra.
  Main has had the same rings.

  The shade stays above the middle of the eye. Without it the lids are
  bands of orange in the sun.

  The models have to be generated again.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): give the creator's noses holes, a fold and light

  Beside the portraits the nose was the part with a grey smudge for a nostril,
  a black bar under it and a hard dark strip down its far side.

  - The studio's shade is lifted under the nose and kept in the holes. The
    holes have no shine and a dark red instead of grey.
  - The cheek lights the side of the nose, read from the scattering pass.
  - The fold behind the wing is drawn in the atlas.
  - The tip has fewer pores and more gloss.

  The pit is unchanged: the models differ in alpha alone, and its programs hold
  none of this but the pores, which are too fine for it.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): comb Vesper's brows and close their tails in the pit

  Hairs at the edge of a brow are shorter and all lie closer to one direction,
  so none stand out above its inner end. Lyra's tail runs as far as Kael's. The
  strip that is left of a brow at 3 m is no longer thinner than a pixel at the
  tail, where it was a row of dots. No triangles more or less.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): keep single hairs of a cheek out of the pasted nose

  The nose goes into a portrait together with the cheeks, and took the single
  hairs of our beard and sideburns along: dark dots on a photographed cheek
  that say nothing about a nose. Most are narrower than a pixel, so the picture
  of the parts knows them only as edges.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): fit coats to what is worn under them

  Look at the coats on the merged tree with each top, each set of equipment
  and in each pose, and mend what showed:

  - The shirt under a jacket is tucked in up to the waistband. It came
    through the band in a guard, and below the hem of the short jackets,
    which are a little longer now.
  - The two sides of a seam stay together when a shirt is pressed to the
    skin. They split open on the shoulder under a vest.
  - The sleeves under a vest end inside the armhole, or they come through
    its front in a jab.
  - The collars of the thermal and the polo are made twice: one stands as
    before, the other lies on the neck, for under a jacket.
  - The skin of the trunk is one part again. Without a shirt below it an
    open jacket showed a hole in Lyra's belly.
  - An arm slides over the armhole of the vest, which lifted the front.
  - The tunic has a neckline, and its seams meet edge to edge.
  - The gaiter lies close at the back, so that a hood covers it.

  The models are not rebuilt in this commit.

  * chore(game): carry the hood smoothly down the back

  The bones that carry the hood changed in eight steps down its length. In
  the pose the model is stored in, each step was a crease, the thinning
  bridged it, and up to five triangles of Lyra's hood stood on edge and
  were drawn black. The change is gradual now.

  The models are not rebuilt in this commit.

  * chore(game): lay the varsity collar low and open its zip

  The ribbing of the varsity jacket was 4 cm high, which is right, but it
  stood straight up, 5 cm clear of the neck, so its edge reached the jaw. It
  leans to the neck now. The zip had moved 16 cm up by accident when the
  jacket was cut anew: it is open to the middle of the breastbone.

  The sleeves of the thermal sink below the shirt where the vest covers them.
  They came through its side in a guard and through its back in a jab.

  * chore(game): turn single hairs of Vesper outward to the lamps

  Every ribbon of the brows and lashes was wound inward, so it looked for the
  lamps from inside the head and was nearly black whatever its colour. From the
  side Lyra's brow was a row of pen strokes. The hairs get their light and are a
  little darker themselves, the skin between them is shaded in the creator, and
  her tail runs together to a point.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): make a crescent of Lyra's nostril seen from the side

  From the side her nostril was a notch, twice as high as in the portrait. It is
  a hole from the rim up now, and turns softly into skin below it. The hard line
  that the painter left beside a wing of the nose is out of the skin, where the
  shader draws the fold of the mesh.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): keep the thermal's sleeves inside the Vesper vest

  In a guard and a jab a chip of white came through the vest below the
  armhole. The sleeves sink into the shirt well inside the vest and below
  the armpit, and stay where they were at the armhole itself.

  * chore(game): keep hairs of a temple out of the pasted eyes

  The eyes go into a portrait together with the skin up to the hairline, and
  took the last hairs of our haircut along: black dashes beside the
  photograph's own hair that say nothing about eyes or brows. They stay 6 mm
  away from them now, as the nose does from those on a cheek.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): regenerate the Vesper models with coats that hang

  Both models, the picker sheets and the numbers in the README come from
  the tree merged with main and with the grown beard and led hair.

  * chore(game): add the pictures for the pull request of the coats

  The next commit takes them out again, so that main does not get them.

  * chore(game): take the pictures of the pull request out again

  The pull request links to them in the commit before this one.

  * chore(game): let light into Lyra's nostril

  From the side its darkest tenth was a third as bright as the portrait's
  and read as a hole cut out of the nose. No point in it is black now. Her
  model in the creator alone changes.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): fade both ends of Lyra's brows

  Her brow ran together to a pencil line at the temple and had a dark block
  at the nose. The tail keeps its width and ends in fine, lighter hairs. The
  block was the colour painted under the hairs: `bare` in her eyes.json
  evens that out along the brow. Kael's maps and model stay as they were.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): leave Vesper's brows out of the evened hairline

  What is painted along the hairline is spread evenly in the creator, from
  30 mm below it. The tails of the longer brows end there, and lost the
  ground between their hairs. It begins at 18 mm now: nothing is painted
  from there to 10 mm, on either face.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): rebuild both Vesper models with coats, hair and faces

  The merge took these four files from the coats. They are now made from
  the merged sources, and the README has their new counts.

  SHA-256: kael.glb 0282f9cb67980187, lyra.glb 7feb7a240c843c9c,
  hair.webp c03d9d3538dde46f, outfits.webp 8c3d964da96d2080.

  Part of [[tasks/mobpit-vesper-likeness]]

  * chore(game): ship only the packed Vesper models

  The built game UI was 0.1 MB under the 256 MiB limit of the program seal,
  and 86 MB of it were the plain Kael and Lyra models. The page read them
  only when the packed download failed, or with ?skin=classic.

  The page now loads only vesper-v3.zst. A failed or damaged download shows
  Retry. The renderer build no longer publishes the plain models and removes
  the copies that earlier builds left. They stay in the repository as the
  sources of the packed file.

  * chore(game): remake Mob Pit's thumbnails after #621

  #621 turns the ringlets of the curly haircuts by TAU instead of 6.28, a
  change too small to see that gives other bytes in both sheets of
  thumbnails. With 6.28 put back they come out as they were committed. Both
  models are the same byte for byte.

  Part of [[tasks/mobpit-vesper-likeness]]

* chore(game): no waves on far siding, and doors have their colour from afar (#665)

  * chore(game): no waves on far siding, and doors have their colour from afar

  From about a room away the boards of a wooden house had slanted dark waves: the
  shade below each lap kept its full strength where a board was finer than two
  pixels. It becomes its mean before that.

  In the far pictures doors and shutters were always blue. They have the accent of
  their house now, and the tint of a roof stays off the chimney.

  The harvest test pressed its key while the player still slid, and about one run in
  twenty five ended at the next plot. It waits until the player stands.

  Implements [[tasks/mobpit-house-afar]]

  Co-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>

  * chore(game): blue boards are no doors from afar

  The review of this pull request found it: a door was told by its blue after the
  boards had been painted, so the yellow of a door got into slate blue walls.

  [[tasks/mobpit-house-afar]]

  ---------

  Co-authored-by: Claude Opus 5.6 <noreply@anthropic.com>

* feat(game): bring the Mob Pit camera closer and light WebGPU scenes in linear space (#667)

  * feat(game): add cinematic Habitats cameras and scene-linear lighting [[tasks/mobpit-cinematic-play]]

  * feat(game): refine Mob Pit's on-foot camera and street lighting

  Ease the shoulder camera out for a sustained run, reserve focus for intentional close-ups and keep older recordings playable. Light Vesper against the street, add cloth relief and vary pavement wear, wet reflections and meadow cover. Let nearby pedestrians glance and shift their weight without changing the simulation.

  Cover the packed characters, lens and native display ratios on WebGPU. Keep the shortcut guide clear of the player.

  [[tasks/mobpit-on-foot-realism]]

  * fix(game): keep cinematic replay frames opaque after lighting

  Resolve strand coverage and material data before output. Saved frames should display the same image on any background. Check the packed wardrobe in both sunlight and shade.

  [[tasks/mobpit-on-foot-realism]]

  * fix(game): carry summer grass colour across the blade fade

  Let the distant turf take over the dry stems as the blades fade. Use height above the local water for both layers so damp hollows support shoots between colonies. Keep the existing near and far colour thresholds.

  [[tasks/mobpit-on-foot-realism]]


See full diff: [v5.21.1...v5.22.0](https://github.com/hops-ops/distributed/compare/v5.21.1...v5.22.0)
