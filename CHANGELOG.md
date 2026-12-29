### What's changed in v5.15.0

* chore(game): sun in rooms, sand of grains, solid breakers (#576) (by @patrickleet)

  * chore(game): the skiff test waits for a whole stroke of the oars

  A frame moves the oars by a tenth of a second at most. While other programs
  held the graphics card, a crossing took one second of that clock, less than
  one stroke, and the test found no blade in the water.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): patches of sun light the rooms that they are in

  The light in a house came from the sky alone and was the same at every hour.
  Now each window's beam of sun is followed to where it ends, and that patch
  throws warm light on walls and ceiling, a few times, around furniture and
  walls. It is worked out anew when the sun has moved by two degrees, which
  takes 2 to 4 ms.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): sand of sorted grains, scanned ground maps only on request

  Sand was so pale that it burned out in the sun. It now has pale, brown and black grains, and the dark ones lie in the
  troughs of its ripples.

  The scanned maps only showed on sand any more, with a hard line where mud
  begins. Each new visitor fetched 1.4 MB for them and baked them on a second
  device. Now `s6k=1` asks for them. Their empty texture of 22 MB is still
  made; it would go with the maps. The GPU takes 8.1 ms instead of 9.9 for a
  sandy room at six times the pixels, medians of three turns.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): breakers of water instead of clear film

  A breaker mixed what is behind it into its color and was then drawn half
  transparent over the same picture, so it looked like plastic film. Now it is
  dense where it is thick, green where light comes through the lip, and foam
  is drawn out into streaks on its face. It is lit by the curve of the wave and
  no longer by its large triangles, which showed as stripes from the side.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): two browser tests no longer mistake slow frames for faults

  The wader test looked for a wet step in the last 2 m before a doorway. A step
  can be read for a tenth of a second, so slow frames missed the only one. It
  now watches 10 m. The doorway test took a queue that was long for a moment
  for one that grows: it now has to stay long on each later visit.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): the doorway test waits while celld stores an arrival

  celld holds a room's messages until the writes of an arrival are durable. On a
  busy machine that took up to 1.4 s, close to the test's limit of 1.5 s, so it
  failed now and then without a fault in the game. The zone itself kept time.

  Implements [[tasks/game-slow-doorway]]

  * chore(game): black grains that repeat with the ground, a stricter queue test

  The noise of the black grains ran along an axis that does not repeat, so their
  pattern broke off every 1,280 m. The doorway test now also notices a queue
  that starts to grow late.

  Implements [[tasks/mobpit-open-techniques]]

* feat(game): give Mob Pit companions individual bonds, charms and greetings (#581) (by @patrickleet)

  * fix(game): plant companion feet through turns and follow the terrain under each sole

  Carry foot contacts across rendered frames and room boundaries, and unload overstretched feet before recovery. Derive a support plane for each animated paw, match its shadow and bank the shoulders. Generate shared bind constants once for both WebGPU passes.

  [[tasks/mobpit-pet-realism]]

  * feat(game): bind the shoulders, chest and legs to one continuous pet skin

  Contour smooth anatomical sections once per species and detail level. Interpolate the same weights for pigment and the skeleton, and check connectivity and two incident faces per edge for all six meshes.

  [[tasks/mobpit-pet-realism]]

  * fix(three): avoid dark blocks on close, finely layered surfaces

  A single convincing depth sample between guard hairs can darken a complete four-pixel-wide filter footprint. Weight the result by plane support where the depths are close. Keep the existing shading at depth edges and beyond four metres.

  [[tasks/mobpit-pet-realism]]

  * feat(game): grow directional coats from the animated pet surface

  Generate stable locks over the actual triangles and carry their roots, colours and lighting through the same rig. Filter the undercoat in bind space. Use detailed guard hairs only on the close LOD and keep both models within their existing budgets.

  [[tasks/mobpit-pet-realism]]

  * feat(game): follow the moving head when zooming into a pet portrait

  Keep the original orbit at full size and ease the target towards the shared neck and skull pivots below it. Verify live wheel movement past the player limit and camera restoration on Escape.

  [[tasks/mobpit-pet-realism]]

  * feat(game): sculpt pet eye sockets with tracking irises and closing lids

  Seat the corneas and brow in a common frame. Use a coupled gaze, per-species pupils, curved lids and wet reflections. Keep the pale throat coat below the face. Check socket clearance on both sides.

  [[tasks/mobpit-pet-realism]]

  * feat(game): integrate whisker pads, jaw, tongue and beard with the skull

  Sample the nasal folds and whiskers directly from the sculpted muzzle. Keep short hair growing up the bridge and out along the cheeks. Animate the dog's tongue and the goat's hanging beard independently of their upper jaws.

  [[tasks/mobpit-pet-realism]]

  * feat(game): anchor ear cups inside the skull and swivel toward attention

  Close the bases of the ears, curl the rims and change hair direction over the edge. Drive independent turns with the glance, alert state and motion preference.

  [[tasks/mobpit-pet-realism]]

  * feat(game): let Flint graze on sloping ground and keep a level gaze

  Solve muzzle reach against the pasture, curl the beard along the plane of the hooves and ease the return from a resting pose.

  [[tasks/mobpit-pet-realism]]

  * feat(game): contour paws from heel to claw and taper the cloven hoof

  Flow the coat over the ankle, keep the pads under the foot and articulate the ankle and paw together. Give the hoof a coronet, a scored horn wall and attached dewclaws.

  [[tasks/mobpit-pet-realism]]

  * fix(game): smooth the companion in world space between uneven updates

  A critically damped track follows the reported position and speed, keeping the animal attached to the correct room on uneven frames. Land on the confirmed point on the contact beat and snap across a recall.

  [[tasks/mobpit-pet-realism]]

  * fix(game): make room for each foot in the trot, gallop and stop

  Match ground velocity at the ends of a stride, shorten stance as speed increases and lift a paw before it runs out of clearance. Check balance, planted slip and the distance between the feet at three frame rates.

  [[tasks/mobpit-pet-realism]]

  * feat(game): time pounce, charge, camera and impact effects to the same contact beat

  Reach and gather in flight, compress at touchdown and keep the whole cat in frame. Give Flint a four-foot brace on impact and light the horn ridges without washing them out.

  [[tasks/mobpit-pet-realism]]

  * feat(game): wet the coat in rain and water and let companions shake dry

  Sample rain under shelter, darken the hair and change its sheen as it wets and dries. Keep the spine stable on steeper banks, then play a single shake at the first quiet stop unless motion is reduced.

  [[tasks/mobpit-pet-realism]]

  * test(game): format manifold failures without redundant references

  [[tasks/mobpit-pet-realism]]

  * feat(game): land each companion strike at the jaw, paw or brow

  Use species reach for rushes and impact marks. Step back from a closing enemy within the usual terrain sweep. Pose the bite, rake and headbutt on the confirmed contact beat, and keep Guard visible through a bite.

  [[tasks/mobpit-pet-realism]]

  * fix(game): let companions sit and rise one hind paw at a time

  Keep the front pair planted, release the hocks in sequence and bound swing speed on an interrupted sit. Exercise level starts and sloped rests at 30, 60 and 120 Hz.

  [[tasks/mobpit-pet-realism]]

  * feat(game): curl and support companion tails along a joint chain

  Fit rotations to the bind mesh, round the transitions between links and probe for terrain under the folded brush. Share the animated joints with the shadow program and keep the 16-row pose layout.

  [[tasks/mobpit-pet-realism]]

  * feat(game): grow a distinct winter coat on silver, frost and ivory pets

  Encode lock length alongside the skin weight. Let both the lit and shadow passes sweep cheek, chest and tail hair over the shared mesh, tucking it under the collar and flattening it in rain.

  [[tasks/mobpit-pet-realism]]

  * feat(game): dilate companion pupils in low light and vary iris pigment by coat

  Use the existing sky and interior lighting to open the pupils at dusk and soften reflected clouds. Keep the neutral daylight fallback on the simple map.

  [[tasks/mobpit-pet-realism]]

  * fix(three): limit isolated depth taps on overlapping close surfaces

  Weight the ambient obscurance estimate by the number of reliable samples in its existing footprint. This avoids spreading one dark pixel across a tuft, even when the ground is visible between its strands. Keep the prior edge response beyond 2.15 metres.

  [[tasks/mobpit-pet-realism]]

  * fix(game): resolve ambiguous skin crossings on fuller cat legs

  A bent hind leg can place both inside corners of a coarse grid face on one diagonal. Shift the sample nearest the skin to keep four quads from sharing an edge. Sample one half of the symmetric field and mirror it before binding.

  [[tasks/mobpit-pet-realism]]

  * feat(game): bend long hair over the chest, flanks and beard

  Spend the close mesh budget on a second section in longer locks. Add a little sway and variation to the sweep and reduce the contrast between individual tufts. Move samples on the nose to the visible nostril rims and use simpler arcs on tiny rivets and pads.

  [[tasks/mobpit-pet-realism]]

  * feat(game): animate a dog panting and resting between breaths

  Roll the tongue over the lower lip, then draw it back and close the lips as the dog settles, swims or bites. Keep the bite synchronized with the room.

  [[tasks/mobpit-pet-realism]]

  * feat(game): shape eyelids, ear folds and whisker pads by species

  Use each eye socket axis to guide blinks in the shared pose shader. Sweep fine tufts over an inset ear lining so the inner folds show through light and dark coats.

  [[tasks/mobpit-pet-realism]]

  * feat(game): press paw and hoof prints at actual footfalls

  Use the animated contact, facing and support plane of each foot, even over a room edge. Disarm footprints during swimming and recalls. Choose the detailed shape and ground solver by distance to the pet, including a pet charging away from its owner.

  [[tasks/mobpit-pet-realism]]

  * feat(game): fit stitched collars, swinging tags and a brass bell to companions

  Seat the leather under the ruff and give each pendant an enamel emblem. Place it on a pair of rings, bend the bell inlay over the shell and use the neck hinge in both the animated mesh and its shadow.

  [[tasks/mobpit-pet-realism]]

  * docs(game): describe companion coats, tracks, resting poses and portrait zoom

  [[tasks/mobpit-pet-realism]]

  * feat(game): round the tabby tail and lift the silver undercoat

  Shape the tip and comb the guard hairs along the curve. Average both sides of the UV seam before lifting the winter coat, including in the shadow pass. Test the displaced silhouette at both distances.

  [[tasks/mobpit-pet-realism]]

  * perf(game): bound companion mesh allocations and skip uniform cells

  Reuse face classifications across the skin grid, compute leg placement once per row and reserve buffers against the tested near and far budgets. The six meshes keep identical vertex and index data.

  [[tasks/mobpit-pet-realism]]

  * perf(game): prepare companion materials and shadows after entering the world

  On hardware adapters start the four pipelines with one pair of zero-area probes. Dispose the probes immediately after that frame. Translate repeated shadow depth passes alongside scene materials. Keep one-shot passes and software drawing synchronous.

  [[tasks/mobpit-pet-realism]]

  * fix(game): let companions turn before sprinting back to heel

  Stop on contact, pace the turn toward each waypoint and match the owner at rest. Small adjustments near the correct flank take a side step. Keep attack timers and obstacle sweeps unchanged.

  [[tasks/mobpit-pet-realism]]

  * feat(game): step into pivots, side steps and backward travel

  Use shoulder and hip travel to choose lateral paw placement and shorten the diagonal cadence while turning. Recover a sideways velocity for small adjustments at heel. Test both turn directions, backing up and side steps at 30, 60 and 120 Hz.

  [[tasks/mobpit-pet-realism]]

  * fix(game): plant paws and hooves through the strike and recoil

  Give the last bound a lift and hold loaded feet in world space as an attacker braces. Cover the approach, impact and pivot for each ground pet from 30 through 120 Hz.

  [[tasks/mobpit-pet-realism]]

  * fix(game): clear the local player from close companion portraits

  Keep the owner's rig active while the camera passes through it. Reveal the player again on a wider orbit, with peer and first-person views unchanged.

  [[tasks/mobpit-pet-realism]]

  * fix(game): preserve the view of a pet through flight and grass

  Keep the local companion in the vegetation pass on takeoff, ease its contact shadow with height and part soft leaves near its shoulders. Measure occlusion from the actual orbit target so the enemy behind a pouncing cat stays solid.

  [[tasks/mobpit-pet-realism]]

  * feat(game): frame perched and flying birds in the pet camera

  Use the animated wing root, shoulder and beak in the same orbit as the ground companions. Ease in to the face independently of wingspan and allow a wider composition on narrow screens.

  [[tasks/mobpit-raptor-realism]]

  * feat(game): follow a hawk or owl from the companion camera

  Start along the shoulder and keep zoom through a bird switch. Exercise the real orbit and return to the original framing after the arrival has released input.

  [[tasks/mobpit-raptor-realism]]

  * feat(game): sculpt the hawk and owl around recessed eyes and hooked bills

  Follow each bird’s brow with the eyelid and short feathers, track iris response to light, and level the feather normals with the head. Test the two sockets and bill in the shared mesh.

  [[tasks/mobpit-raptor-realism]]

  * feat(game): grow the breast plumage along each bird’s keel

  Sweep chest and throat feathers around the changing section of the body. Vary the concentrated belly streaks or pale transverse bars and taper the coordinates with each short vane to prevent pinched highlights.

  [[tasks/mobpit-raptor-realism]]

  * feat(game): fit grasping talons to a falconer's shoulder pad

  Seat the leather on the animated upper arm and adapt it to physique, jackets and armor. Bring the rear toe around the perch, curl the feet into flight and level both grips with the resting pose. Test all eight tips against the rendered pad triangles.

  [[tasks/mobpit-raptor-realism]]

  * feat(game): lay flight feathers over the wrist and fold them beside the tail

  Shape distinct hawk and owl fingers, bars and coverts on the upper and lower wing. Preserve the elbow and each primary in the folded pose. Guard against a feather spanning both sides of the bird in the skinning shader.

  [[tasks/mobpit-raptor-realism]]

  * perf(game): switch flight meshes by distance to the bird

  Keep the close rig in portraits, share the two detail levels across owners and leave the motion state in place through an exchange. Check both rigs for unbound feathers, paired sockets, shader validation and triangle limits.

  [[tasks/mobpit-raptor-realism]]

  * refactor(game): share the room countdown between companion rigs

  Keep the contact beat from the room when a snapshot repeats or skips a tick. Ground attacks still use the same poses.

  [[tasks/mobpit-raptor-realism]]

  * feat(game): bank raptors through the room impact and back to the shoulder

  Launch clear of the avatar, extend the talons on the confirmed attack beat and follow a moving owner out of the turn. Keep an interrupted dive continuous, preserve the perch socket at rest and reduce wing and camera motion when requested.

  [[tasks/mobpit-raptor-realism]]

  * feat(game): show who Rime heals and where the birds strike

  Share a depth-tested ribbon mesh and prepare it with the companion materials. Draw the healing strands from Rime, confirm the health marks on the room beat and hold the raptor cuts in world space. Keep the crosses stationary in reduced motion and skip the slashes. Cover the shader in the impact validation suite.

  [[tasks/mobpit-raptor-realism]]

  * Award a private bond to the pet present at each Mob Pit kill

  Keep the public kill and its ledger occurrence stable. Carry the active species on crossing beams and rounds, compute XP in the Crawler and merge per-animal awards and charm selections independently of coats, recalls and the player loadout.

  [[tasks/mobpit-companion-training]]

  * Apply Fang and Star to confirmed companion actions and carry them between rooms

  Send XP privately and expose the five ranks in the generated Mob Pit rules. Only the active pet’s equipped charm travels in the public appearance byte. Keep the original handoff decoders and resend an outstanding equipment choice under its original per-pet clock.

  [[tasks/mobpit-companion-training]]

  * Share the actual pet damage, recovery and ability rules with the menu

  [[tasks/mobpit-companion-training]]

  * Distinguish new companion awards from saved bonds on arrival

  Read the award flag from the owner’s training event so an XP notice never depends on the order of the profile and training messages. Exercise both sides of a cold restart.

  [[tasks/mobpit-companion-training]]

  * Show companion portraits, bond progress and charm choices in WebGPU

  Bake the eleven coat portraits from the playable meshes. Show both paths with the actual attack numbers and equip through the room. Add touch, keyboard and controller coverage including an owner and an observer.

  [[tasks/mobpit-companion-training]]

  * Set carved Fang and Star charms on collars and flight harnesses

  The active relief and its master trim share geometry with each pet. Collapse the unused piece in the color and shadow passes. Keep equipment, portrait and coat flags independent. Verify the WebGPU draw data on the owner and an observer.

  [[tasks/mobpit-companion-training]]

  * Explain how to train a companion, equip a charm and read the shared cooldown

  [[tasks/mobpit-companion-training]]

  * Return kill and companion awards to the shooter across room boundaries

  Keep the verified shooter and firing room with the queued kill. Route the receipt to a recent destination, apply progression monotonically, and acknowledge only the original key. Exercise a laser across rooms and a late Stoop award after transfer and idle, including unverified deliveries.

  [[tasks/mobpit-companion-training]]

  * Seat the eyelids under the fur and separate horn growth rings from the grain

  Tuck the rim into both skull meshes while keeping the centre clear through a blink. Shadow the iris under the lid, dial back reflected sky, and give each species its own opening. Tie the goat’s grooves to the raised bands on each horn and filter them at distance.

  [[tasks/mobpit-companion-closeups]]

  * Skip zero-area triangles at the ends of companion meshes

  Stitch the patch grid once for all surface samplers. Preserve UVs while omitting triangles that collapse at the poles and edges, with exact zero radii at closed tips. Check all six meshes for degenerate faces.

  [[tasks/mobpit-companion-closeups]]

  * Blend the cheek into the neck through head turns and fit Miso’s charm behind her jaw

  Carry markings, fur direction and motion over the join. Grow a short layer above the leather without burying the clasp. Separate the frost muzzle from its cheek fur and soften the guards in each ear.

  [[tasks/mobpit-companion-closeups]]

  * Clear foreground leaves at companion camera distances

  The normal foliage cutaway began half a metre in front of its subject. A camera focused on Miso can be closer than that. Use the existing climate buffer to fit a shorter cone to the animal while retaining stone, distant plants and the normal player camera.

  [[tasks/mobpit-companion-closeups]]

  * Guide Bramble’s tongue over the lip through barks, bites and swimming

  Articulate a rounded tongue along the palatal arch, floor of the mouth and free tip. Couple retraction to the attack phase and limit the first breath after a swim independently of contact timing. Reshape the nose leather and soften whisker roots.

  [[tasks/mobpit-companion-closeups]]

  * Round the paws, blend ankle fur and close Flint’s hooves at the hairline

  Follow the leg segments with the grain, blend the ankle normals under short hair and keep the claws, pads and dewclaws out of the fur palette. Test both hoof meshes against the leg and the opening at the toe.

  [[tasks/mobpit-companion-closeups]]

  * Skip empty strips of skin and reuse each cross-section during mesh construction

  Classify complete rows from the mirrored torso field and visit only mixed cells. Compute spline samples and tangent frames once per row on swept parts and paw profiles. Preserve vertex and triangle order so groomed hair stays at its original roots.

  [[tasks/mobpit-companion-closeups]]

  * Keep the falconer’s face solid beside a perched bird

  Use a shorter cutaway for the local player during a hawk or owl portrait. Preserve the ground companion reveal, nearby peers and first-person view.

  [[tasks/mobpit-companion-closeups]]

  * Close the raptor crowns cleanly and size the distant index buffers for the harness

  Collapse each polar ring consistently and omit the zero-area faces at each end. Cover every triangle of all four meshes in the geometry budget test.

  [[tasks/mobpit-companion-closeups]]

  * Seat the stitched raptor harness against layered breast feathers

  Share the strand noise between fur and feather materials. The coverts settle under the leather when a charm is present. Give the near mesh brass keepers and keep the same trim on the distant band. Verify both ends of the leather fit under the enamel.

  [[tasks/mobpit-companion-closeups]]

  * Contour the corneas to the orbital rims and sweep a third lid on fast glances

  Concentrate rings at the lid margin and seat them under the skull at both distances. Keep the iris in place during a blink. A fast turn sweeps a translucent membrane from the inner corner, with the normal blink in reduced motion. Share the test geometry probe with the ground animals.

  [[tasks/mobpit-companion-closeups]]

  * Roll pet soles onto terrain and keep the ankle joint at a fixed distance

  Hold each planted paw at its support point, pivot it around the carpus or hock once airborne and fold the metatarsals as the dog and cat sit. Transfer weight to the terrain beneath the pelvis. Check the loaded anchors and joint lengths through rest, strides, swimming and attacks.

  [[tasks/mobpit-companion-closeups]]

  * Ease pet skin into a gallop and anchor each tuft to its root leg

  Diffuse weights across adjacent triangles with independent neck and ankle controls. Fit the back over a seated pelvis and carry the root limb through both shader passes. Reflect half the surface before grooming to keep the one-time cost close to the previous builder. Exercise the seam, influence gradients and crossing locks on all three species.

  [[tasks/mobpit-companion-closeups]]

  * Filter tapered locks by their screen width and scatter light through fur and down

  Fade the shortest frequencies as the projected ribbon narrows, keeping broad streaks aligned with the lock. Opaque shaders use the spare float alpha range to soften ambient obscurance locally. Existing opacity and shadows on leather, eyes and flight feathers are preserved.

  [[tasks/mobpit-companion-closeups]]

  * Let pets glance up at their own player after coming to heel

  Use the displayed offset and heading for a glance that starts in the eyes and travels down the neck. Bramble cocks an ear and wags, Miso slow blinks and Flint nods. Defer the response through a swim and the first shake on land. Carry the clasp, bell, jaw and camera focal point through the same turn.

  [[tasks/mobpit-companion-greetings]]

  * Shape Miso and Flint’s chins directly in the moving skin

  Carry the jaw weight into each lock and leave the whisker pads attached to the upper muzzle. Seat the full beard ring in Flint’s chin even as the head lowers. Check the opening range and edge lengths at both mesh resolutions.

  [[tasks/mobpit-companion-closeups]]

  * Let the sun follow the moving coat and the angle of each wing

  Supply posed receiver normals to the shadow filter on companions. Use the undisturbed skin for the slope bias, filter face hair at its actual scale and carry a shallow lip crease along the moving jaw.

  [[tasks/mobpit-companion-closeups]]

  * Carry a pet’s stride and flank across Mob Pit room boundaries

  Recreate the local trail before the receiving room’s first view. Accept a nearby position only when reachable from the player, resolve the floor locally, and leave attacks in the old room. Exercise all four crossings, a swimming cat, Guard, and a blocked entrance through the existing room host and movement checks.

  [[tasks/mobpit-companion-crossing]]

  * Trail tails and fold ears into a swim from the first frame

  Blend articulated swim, rest and standing poses without shortening the brush. Keep the terrain probes, color and shadow in agreement while climbing out. Start visible swimmers with a wet coat, and cover room arrivals and recovery at three frame rates.

  [[tasks/mobpit-companion-swimming]]

  * Alternate the power and recovery strokes while swimming

  Let front paws pull down and back, fold for recovery and stay opposite one another even during a sprint. Offset the hind stroke, roll the shoulder and vary cadence by animal and speed. Check all four trajectories at three frame rates, from treading water to a chase.

  [[tasks/mobpit-companion-swimming]]

  * Settle and darken wet fur at the shoreline

  Sample the surface in the pet’s room. Wading leaves a receding dark band on the legs, rain dampens the coat and swimming saturates the brush. Compress and cluster guard hairs for both shadows and color. Preserve the Guard flag, the dry coat and the one-draw mesh.

  [[tasks/mobpit-companion-swimming]]

  * Keep the paw planted while fitting the wrist and shoulder to the stride

  Solve all three links against the rotated pad. Let the spine settle toward the loaded side of a bank and absorb an uphill step with the joints before the wrist rises past the shoulder. Check every link during running, attacks, swimming, sitting and a shelf crossing at 30, 60 and 120 fps.

  [[tasks/mobpit-companion-reach]]

  * Match each paw to the ramp and land a drop under gravity

  Resolve long reaches against continuous support. Unload the pad before a broken slope pulls the shoulder out of the torso. Step off a ledge once per change of support and keep the paws, tracks and grass free of contact until landing.

  [[tasks/mobpit-companion-reach]]

  * Preserve the surface under a pet when orbiting a ramp

  Raise a low companion camera above temporary platforms and masonry. Keep the ordinary player and housing sightlines while cutting only the obstructions in front of a focused animal.

  [[tasks/mobpit-companion-reach]]

  * Rotate a climbing animal’s back about the shoulder and pelvis

  Drive the shoulder, hip, neck and tail probes from the same rotation as the skin and its shadow. Retain the independent seated fold and keep the low chest with the planted limbs.

  [[tasks/mobpit-companion-reach]]

  * Leave room for a companion’s muzzle at heel beside a wall

  Use one short ray at chin height to back a flank off a wall or the vertical side of a ramp. Keep the sweep from the player and the path from the pet, including when the obstruction goes away. Recheck a resting animal when arriving in a new room.

  [[tasks/mobpit-companion-clearance]]

  * Let water droplets fall from an elevated source

  Solve the flight to a lower surface for upward or downward release. Share the bounded splash pool, priority rules and drag without creating a ring or an impact on land.

  [[tasks/mobpit-companion-swimming]]

  * Spin water off a swimmer’s coat as the shake travels down the spine

  Carry the head roll into the shoulders, lag the ears and close the jaw before shaking. Release deterministic droplets into the shared splash pool on phase crossings, preserving contacts and respecting reduced motion.

  [[tasks/mobpit-companion-swimming]]

  * Separate companion gait timing, foot placement and pose assembly

  Advance each root and clock once. Fit the back to the four planted feet, then use the same support frame for the gaze, tail and limb solves. Retain the existing pose rows, landing events and tests.

  [[tasks/mobpit-companion-pose-stages]]

  * Shade the coat under a moving muzzle, collar and pendant

  Share the neck, skull and tag transforms between both skin passes and the coat shader. Estimate ambient light blocked by the posed volumes and fade the extra occlusion at distance. Preserve the light scattered by crossing hairs to avoid a second shadow on individual locks.

  [[tasks/mobpit-companion-closeups]]

  * Anchor Bramble’s lower lip to the cheek and seat his canines through a bite

  Blend the hinge into the cheek and carry the dark lip lining around the mouth. Turn the chin normals outward, grow a short fringe and keep the inside out of the Guard rim light. Check opposing tooth surfaces across 91 jaw angles.

  [[tasks/mobpit-companion-closeups]]

  * Sound paws, hooves and wet fur at the local animal’s contacts

  Use the real foot plants, surface under each foot and passes of the shaking head. Share the field mixer’s spatial effects and the unused impact rows of the opt-in sound frame. Mix fourteen short, original OpenAI Sound contacts with varied body and surface layers. Leave room for existing cues and avoid playing a second set of hooves during Charge.

  [[tasks/mobpit-companion-footfalls]]

  * Keep the same wing feathers across both detail levels

  Advance the seeded pattern across omitted covert rows and check that the distant mesh retains a subset of the same positions, pigment and UVs.

  [[tasks/mobpit-companion-flight-feathers]]

  * Seat the flight feathers under the wrist and distinguish each bird’s lining

  Separate the taper on the two sides of the forearm, bring out the hawk’s patagial bar and thin the spots on the owl’s lining. Retain a pattern slot beside each blade’s length in UV.y. Exercise the clearance, pattern and full 0..1 ability range on both wing meshes.

  [[tasks/mobpit-companion-flight-feathers]]

  * Carry individual shafts, bars and flex through each wingbeat

  Shade opposite faces from the bending wing plane so a rolled edge never shows a dotted line of back faces. Resolve swept groups of barbs to the pixel footprint and give the exposed fingers a small pressure response. Share the existing vertex stream and joint animation with shadows.

  [[tasks/mobpit-companion-flight-feathers]]

  * Fan whiskers from the moving lip and return them to rest

  Give each hair its own hinge at the pore and carry the whole curved shaft with the lip. Respond to glances, strikes, turns and wet fur, leaving decorative movement out of reduced motion. Keep the hinge in the existing UV pair.

  [[tasks/mobpit-companion-whiskers]]

  * Close each eyelid into the surrounding coat

  Carry the same tear duct, cheek color and hair direction over the closed eye. Shade the exposed dome independently of the folded rim and flatten the slope through a blink. Mirror the skull diagonals so either lid clears the coarser skull and check the edges between mesh samples.

  [[tasks/mobpit-companion-closeups]]

  * Carry the tuxedo blaze from the bib over Miso’s nose

  Replace the two white patches from the tabby mask with an asymmetric blaze anchored to the moving face. Keep whisker pads and lids in the same pattern. Filter the fine edge with pixel size and let the dark guard hairs retain a little of the stripe.

  [[tasks/mobpit-companion-markings]]

  * Ease light over the brow as it skims the fur

  Reduce the influence of the fine coat normal around the grazing angle and fade the direct light into the edge of the shadow. Keep the smooth skin normal on the receiver and leave the iris, nose and metal unaltered.

  [[tasks/mobpit-companion-markings]]

  * Set the nostrils into the muzzle and filter the grain of the nose leather

  Round the cartilage on the dog and cat. Sweep the goat nostrils back under the hairline. Check the clearance of both insets against the projected skin on both meshes. Keep small highlights in the same footprint as the grain as the camera moves away.

  [[tasks/mobpit-companion-markings]]

  * Let Bramble sample the air between pants

  Lift the muzzle during seated pauses. Time the four small inhalations at the rims to the same breathing clock and fade them as the jaws open. Leave the bridge still. Respect the greeting target and reduced motion.

  [[tasks/mobpit-companion-markings]]

  * Upload a single set of vertex and index buffers per companion

  Pack fur and feather pigment in the unused tangent as the masonry pass does. Apply the inverse model and view transforms without clamping at triangle edges. Warm the same layout on first arrival so both passes can share the geometry cache. This saves 5.9 MB on a close dog and 2.3 MB on a hawk.

  [[tasks/mobpit-companion-first-summon]]

  * Build the close companion mesh off the main thread

  Start one job per species when the owner calls it or a nearby animal needs detail. Transfer the typed arrays, then exchange geometry on the existing rig so its stride and pose continue. Keep the local builder for replays, blocked workers and invalid replies. Exercise the worker and fallback on two WebGPU clients in the same room.

  [[tasks/mobpit-companion-first-summon]]

  * Refresh the field guide portraits from the release renderer

  Capture all eleven looks with the latest eyelids, noses, plumage, tuxedo coat and whiskers.

  [[tasks/mobpit-companion-closeups]]

  * Grow Flint’s horns from a raised crown and close both tips

  Keep the lower rim inside the actual forehead at both resolutions and join the normals and grain around the back of the horn. Shift buried hairs to a short fringe. Use the skull profile to shade the crease on each side.

  [[tasks/mobpit-companion-horns]]

  * Grow the short coat continuously around the muzzle and across the lids

  Comb the cheek fringe along the same curved axis as the fine hair. This replaces three crossing noise layers on the face and filters the grain more tightly as the muzzle narrows.

  [[tasks/mobpit-companion-fur-flow]]

  * Gather the tips of the coat and soften transitions between markings

  Sample the colour just under a guard hair in the plane of the skin. Keep the lighting at the roots and let neighbouring tufts return some indirect light instead of shading each other again.

  [[tasks/mobpit-companion-fur-flow]]

  * Keep the outline of a companion’s coat at a distance

  Use the same growth guides to lift the distant coat and taper the beard. Preserve the UV and limb weights for both passes and let wet and winter fur move as a continuous surface. Check every triangle against the skin for folds.

  [[tasks/mobpit-companion-fur-flow]]

  * Let a quiet companion come up to its owner for a greeting

  The room checks the active animal, ground, space for the muzzle and the path from both sides of a wall. Send a short countdown on the idle animation. A cast, attack, or movement takes priority on the same tick.

  [[tasks/mobpit-pet-the-companion]]

  * Match the keeper’s hand to the head of a moving companion

  Reach for the posed coat on either side, step forward and take a knee for Miso, and stroke below Flint’s horns. Blend from the room clock, yield to combat, and share GLB-based checks of the feet and hands across both player rigs.

  [[tasks/mobpit-pet-the-companion]]

  * Bring a raptor to the shoulder to answer its keeper

  Ease a shared room countdown across repeated frames. Match the keeper’s gaze, extend the neck, answer with a bow or a head tilt and include an eyelid response. Keep both feet attached to the pad and release in time for a dive.

  [[tasks/mobpit-pet-the-companion]]

  * Deliver a single greeting order and report a declined request

  Use the last idle stamp to distinguish an unavailable interaction from walking out of one. Name the intended animal, drop stale and disconnected inputs and give an ability precedence in the same input frame.

  [[tasks/mobpit-pet-the-companion]]

  * Step back to heel without turning away from a second greeting

  Reproduced a refused follow-up in Habitats. A nearly stationary dog turned away to move half a metre. Let a slow follower take the full step back to a stationary owner while preserving the wall checks and the turn before running.

  [[tasks/mobpit-pet-the-companion]]

  * Frame both characters when a player greets a companion

  Offer the action in Pets on keyboard, controller and touch. Keep movement and aim independent of the brief camera composition and respect first person, portraits and reduced motion. Cover the replicated gesture and movement and cast interruptions in the two-client WebGPU suite.

  [[tasks/mobpit-pet-the-companion]]

  * Let a pet answer a greeting at the moment of contact

  Use the owner’s room clock to cue five original effects from OpenAI Sound. A bounded level follows nearby ambience. Release in 24 ms on interruption without delaying combat or replaying a muted event. Keep the samples in the optional audio guest.

  [[tasks/mobpit-companion-contact-sound]]

  * Match each companion’s breathing and lips to its answer

  Animate the sniff, purr and bleat on the same room clock as the greeting, also for muted clients and observers. Split the skin along the lip crease and fold a lining back under the moving jaw so the lower lip no longer drags the nose. Check contact, cadence, interruptions and strain at both mesh distances.

  [[tasks/mobpit-companion-expressions]]

  * Fit both halves of the bill and fold the lids as the birds answer

  Turn the lower jaw and tongue around the model hinge while a flexible fold seals the corners of the bill. Follow the call with a soft throat pulse. Keep the closed lids under the facial down and preserve the translucent sweep when looking around between visits. Measure the seal, eye clearance and signed pose through the renderer’s flight clock.

  [[tasks/mobpit-companion-expressions]]

  * Keep a kneeling player’s head in the frame beside the cat

  The renderer caches the bounds of a skinned part in its first pose. A standing head can fall outside the view when the actual head is in the middle of a close orbit. Keep nearby skinned parts together until the hand has cleared the animal. Preserve the separate resident budget and return to ordinary culling after the release.

  [[tasks/mobpit-companion-kneel-camera]]

  * Fit a leather perch to each keeper’s hair, build and armor

  Measure the visible cut once per keeper with a bird. Keep both feet on the same curved surface and extend only the lining under it. Check both rigs and claw contact at both mesh resolutions.

  [[tasks/mobpit-companion-perch-fit]]

  * Let the bird leave the shoulder cleanly through jumps and reversals

  Hold the last bearing as the claws release. Bring the orbit around a moving shoulder and finish takeoff before returning for another greeting. Exercise both turns and immediate recalls at 30, 60 and 120 frames per second.

  [[tasks/mobpit-companion-perch-fit]]

  * Glide into the nearer greeting angle and return control on the first action

  Frame a pet from the front, along the flank or over the shoulder, preserving manual aim throughout. Travel starts on a local clock and returns on the room countdown. After switching cameras, leave the chosen view alone for the rest of the greeting.

  [[tasks/mobpit-greeting-camera]]

  * Let the ruff follow the bow into the shoulders

  Fit the cheek and mantle to each other through flight and landing. Leave the eye, bill and harness free, anchor the bristle roots in the face and break the triangular edges of wisps with filtered barbs.

  [[tasks/mobpit-raptor-ruff]]

  * Give each companion foot a loaded and released shape

  Flex the toes and spread the hoof walls in the support plane using the existing gait load. Reuse the bounded bank slope for pressure in the GPU copy, blend through swimming, and preserve the contact, shadow and audio clocks. Sculpt the inner claws, wrist pads and soles and carry the goat coat across the hoof rim.

  [[tasks/mobpit-companion-paw-load]]

  * Match snow and sand tracks to the pads and split hooves that made them

  Use the loaded toe positions, with separate hind feet, claw tips and a ridge between the hoof walls. Measure each track in the tangent plane used for contact and carry the grade through the rim, parallax and shadow. Resolve close sand glints at the scale of individual grains.

  [[tasks/mobpit-companion-tread]]

  * Let a wag travel down the tail and a curl settle onto the bank

  Give each animal distinct carriage and follow-through. Pick the uphill side once on sitting and tilt the brush with the haunches. Use the same relative turns for terrain probes and both GPU passes. Preserve time across sit and rise thresholds and leave room for the planted paws.

  [[tasks/mobpit-companion-tail-motion]]

  * Bend flowers and low leaves under the loaded feet and resting tail

  Share the supporting plane and low tail links with the ground passes. Leave plants rooted and release pressure on a jump. Check contact layout, lift and support at the terrain boundary.

  [[tasks/mobpit-companion-ground-cover]]

  * Keep ground detail between tucked feet and beneath the resting tail

  Follow the sloping support and the moving brush. Apply the strongest nearby contact to the light left beneath the body, including on folded leaves.

  [[tasks/mobpit-companion-contact-light]]


See full diff: [v5.14.1...v5.15.0](https://github.com/hops-ops/distributed/compare/v5.14.1...v5.15.0)
