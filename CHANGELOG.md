### What's changed in v5.13.4

* chore(release): refuse a release that crates.io would not take (#555) (by @patrickleet)

  * chore(release): refuse a release that crates.io would not take

  Since 5.12.0 the packed `distributed` crate was over the 10 MiB that crates.io
  takes, because it held the example game. The macro crates and npm were
  published before it was refused, so every release came out in part.

  Leave out the game, and the dot-folders with agent skills and deployments.
  That takes the crate from 10.6 to about 3 MB.

  Pack all crates and look at their size and version before anything is
  published. A dry run of `cargo publish` lets both pass.

  * chore(release): pack the rehearsed crates into a folder of their own

  A crate left over from an earlier run could be taken for the one at hand.

* chore(gateway): test the Worker without wrangler's proxy (#556) (by @patrickleet)

  * chore(gateway): test the Worker without wrangler's proxy

  The load measurement failed once in the merge queue with HTTP 500 on a WebSocket
  upgrade. `wrangler dev` puts a proxy before the Worker that keeps connections.
  100 queries leave 100 of them idle, 100 live clients then take one each, and a
  slow machine gets to the last ones after about five seconds, when workerd closes
  them. With 100 connections idle for 4.9 s, 42 of 100 requests got that 500, and
  wrangler stopped.

  All runners now start the built Worker in workerd and use its own socket, as the
  one with several isolates did. It is built once in each run, not twice for each
  start. The logs of all runs are uploaded, so a failure shows what the Worker said.

  Implements [[incidents/gateway-worker-load-500-in-merge-queue]]

  * chore(gateway): keep the Worker's log of every test and failed start

  The logs were uploaded before the last tests had written theirs, and a Worker that
  did not start left none.

* chore(game): build Mob Pit of real materials, light, sky and plants (#547) (by @patrickleet)

  * test(game): check Mob Pit's window light without a house

  [[tasks/mobpit-contact-shade]]

  * feat(game): let a board of a building end in a point

  A picket is one board. With a tip of its own it would be two pieces, and
  the tip could come off alone. How wide a form is at a height is now said
  once, for the lattice and for the mesh.

  Implements [[tasks/mobpit-materials]]

  * feat(game): grow clipped hedges with leaves and a closed top

  From nearby a hedge was a row of smooth barrels, open above. It is one
  closed body along its path now, with round ends and small leaves on it.
  The beds of gardens have the same hedges.

  Implements [[tasks/mobpit-materials]]

  * feat(game): put Mob Pit's house behind a picket fence

  What makes such a house real on photos is around it: a white fence with
  an open gate, slabs to the steps, and hedges that hide the concrete. The
  posts stand in the ground, and the first slabs hold those of the gate,
  which would pull its post over otherwise. A test walks from the grass
  through gate, door and doorway into the kitchen.

  Implements [[tasks/mobpit-materials]]

  * feat(game): add a sofa and curtains to Mob Pit's house

  All of its furniture had one red-brown, and the living room was bare. The
  table has white legs now, the shelf is pale and the frames differ. There
  are a sofa with cushions, curtains, sockets and light switches.

  Implements [[tasks/mobpit-materials]]

  * fix(game): close the gap in the corners of the shop's plaster

  Sheets on two walls that meet left 6 mm between them, where one looked
  behind the plaster.

  Implements [[tasks/mobpit-materials]]

  * fix(game): leave more room on the shop's stairs

  A player who climbed close to the wall got stuck on the board that
  carries the treads there. It lies below them now, and the way up is
  24 cm wide for the middle of a player instead of 17.

  Implements [[tasks/mobpit-materials]]

  * feat(game): turn on the lamps in Mob Pit's rooms in the evening

  Glass that is painted LIT shines from dusk on. Its light goes from wall to
  wall like that of the windows, and out when the glass breaks.

  [[tasks/mobpit-contact-shade]]

  * feat(game): put bulbs into the lamps of Mob Pit's house

  [[tasks/mobpit-materials]]

  * feat(game): turn on the lamps in Mob Pit's rooms in the evening

  Glass that is painted LIT shines from dusk on. Its light goes from wall to
  wall like that of the windows, and out when the glass breaks.

  [[tasks/mobpit-contact-shade]]

  * fix(game): enter Mob Pit once the whole building is there

  A room counted as ready when anything was drawn, so a house could still
  miss a third of its walls.

  [[tasks/mobpit-materials]]

  * test(game): measure a stone's volume from one of its corners

  The volume of a drawn piece was summed up from the origin of the world. A
  glazing bar of the house is 0.18 litres and stands 13 m away from there,
  so rounding alone made it 6 % too large and the test failed. Measured from
  its own corner it is right to 1 in 100000.

  Implements [[tasks/mobpit-materials]]

  (cherry picked from commit 038370d44c11909d3902909576dfff960f368744)

  * test(game): count hidden sides without the shop's jars

  The test took for granted that a shop is made of boxes, and allowed two
  sides for each piece. A jar shows all of its 352 sides, so 56 of them on
  the shelves alone made it fail, although nothing was drawn in vain. Now
  only pieces that are not round count: of their six sides more than half
  have to be hidden. It is 2.3 that show today, out of 6.

  Implements [[tasks/mobpit-materials]]

  * feat(game): hang lamps in the shop

  Globes of milk glass on iron rods: over the counter, behind the shop
  window and upstairs behind a sash window. Their glass has the paint LIT,
  which the light branch lets shine from dusk on, so that the shop glows on
  the street in the evening. Until both are merged they are plain glass.

  Implements [[tasks/mobpit-materials]]

  * test(game): measure what is left of a bent piece as it is bent

  The test took the lower half of a lamp shade away and wanted the narrow
  upper half to hold half of its wood. It looks at every seventh piece, so
  it only failed once the shades had other numbers. It adds up what the
  voxels hold now, and passes over a board that had none to lose.

  Implements [[tasks/mobpit-materials]]

  * fix(game): build hedges beside houses only for the browser

  Nothing else calls them, and they had taken over a lint's exception from
  the garden below.

  Implements [[tasks/mobpit-materials]]

  * feat(game): light Mob Pit's house with bulbs and a floor lamp

  Glass with the paint LIT is what shines in the evening once rooms have
  light of their own. The far end of the living room was dark, so a lamp
  stands between the sofa and the shelves.

  Implements [[tasks/mobpit-materials]]

  * fix(game): draw contact shade without dashes along thin edges

  The side of a small ledge is about a pixel wide, so its depth does not tell
  where it looks, and it came out dark at some pixels and not at others.

  [[tasks/mobpit-contact-shade]]

  * fix(game): draw contact shade without dashes along thin edges

  The side of a small ledge is about a pixel wide, so its depth does not tell
  where it looks, and it came out dark at some pixels and not at others.

  [[tasks/mobpit-contact-shade]]

  * feat(game): let lamplight fall out of Mob Pit's windows

  [[tasks/mobpit-contact-shade]]

  * feat(game): let lamplight fall out of Mob Pit's windows

  [[tasks/mobpit-contact-shade]]

  * fix(game): show Mob Pit's milk glass white by day

  [[tasks/mobpit-contact-shade]]

  * fix(game): brighten the lamplight outside Mob Pit's houses

  [[tasks/mobpit-contact-shade]]

  * fix(game): brighten the lamplight outside Mob Pit's houses

  [[tasks/mobpit-contact-shade]]

  * fix(game): expose Mob Pit's rooms by day like a photo

  [[tasks/mobpit-contact-shade]]

  * fix(game): show Mob Pit's milk glass as white as the walls

  [[tasks/mobpit-contact-shade]]

  * fix(game): expose Mob Pit's rooms by day like a photo

  [[tasks/mobpit-contact-shade]]

  * test(game): look at the shop from outside to find a hole

  The test added up all areas that are drawn and took a sum of nothing for
  a closed building. That only holds for a box that is alike on all sides:
  the tops of joists are hidden, the boards on them are not, and so the new
  shop was 3.5 m2 off without any hole. Now it looks along each axis every
  5 cm, and has to meet what it would if every side were drawn.

  It also took the last piece away to see that others show then. That was a
  brick once and is a lamp now, which hides nothing, so it takes the piece
  that touches most others.

  Implements [[tasks/mobpit-materials]]

  * fix(game): break dressed slabs along a line, not in steps

  A break that ran aslant over a flat side of a stone followed the grid of
  its voxels, so the edge of a large slab was a staircase. The inner corner
  of such a step now comes out as far as the outer ones go in. A hole or a
  straight break is as wide as before.

  Implements [[tasks/mobpit-materials]]

  * test(game): cover the crops that rubble buries

  Only the browser build called `FieldPlan::retain`, so clippy failed for
  the tests on this branch.

  Implements [[tasks/mobpit-materials]]

  * refactor(game): round Mob Pit's roof map up in one step

  [[tasks/mobpit-contact-shade]]

  * refactor(game): round Mob Pit's roof map up in one step

  [[tasks/mobpit-contact-shade]]

  * test(game): measure a cut stone of a vault as it is bent

  Every voxel of a stone weighs the same, but in a bent one the outer ones
  are larger. Some stones of the castle's vaults are built with their inner
  corner cut off, so they are up to 9% larger than their weight tells. The
  test adds up what the voxels hold, as on feat/mobpit-house, and does so
  for every stone that lacks some of them, not only for a broken one.

  Implements [[tasks/mobpit-materials]]

  * fix(game): build the trodden yard for the browser only

  Only the page asks where the ground is trodden, so the native build had
  a function that nobody called. Clippy also wanted a slice for the holes
  in a course of the castle.

  Implements [[tasks/mobpit-materials]]

  * fix(game): shoot where one looks after a turn in Mob Pit

  An input holds a yaw of up to 3.2, and the first person view counted on
  past half a turn. A quarter turn to the left from the start was enough to
  make every shot leave in another direction.

  [[tasks/mobpit-materials]]

  * test(game): let a worktop have a hole for its sink

  [[tasks/mobpit-materials]]

  * fix(game): shoot where one looks after a turn in Mob Pit

  An input holds a yaw of up to 3.2, and the first person view counted on
  past half a turn. A quarter turn to the left from the start was enough to
  make every shot leave in another direction.

  [[tasks/mobpit-materials]]

  * fix(game): ground small things and spare white corners in Mob Pit

  The shade where things meet is blurred along a surface, however flat one
  looks at it, and what is bright lights its own corners.

  [[tasks/mobpit-contact-shade]]

  * fix(game): ground small things and spare white corners in Mob Pit

  The shade where things meet is blurred along a surface, however flat one
  looks at it, and what is bright lights its own corners.

  [[tasks/mobpit-contact-shade]]

  * fix(game): let nobody get caught on the shop's stairs

  A player pressed to the wall or to the rail got stuck half way up. They
  slide along a side only if nothing at all sticks out of it, and there
  were a board along the wall, a window sill 8 mm deep, skirting of a floor
  that is not there beside the stairwell, slivers of it 2 mm wide, and rail
  posts thicker than the rail. Both sides are smooth now, with nine pieces
  less.

  The shop's own test walked up the middle only. The new one walks through
  the real room by the rules of the game, along the rail, in the middle and
  along the wall, and fails with the stairs as they were.

  Implements [[tasks/mobpit-materials]]

  * fix(game): lay Mob Pit's cottage of even stones and sound boards

  A scar of the mason's hammer leaned up to 30 degrees and ended in a hard
  edge, so whole patches of a sunny wall went dark. The checks in oak faded
  with the distance, not with the size of a pixel, and broke into dashes.

  [[tasks/mobpit-materials]]

  * fix(game): lay Mob Pit's cottage of even stones and sound boards

  A scar of the mason's hammer leaned up to 30 degrees and ended in a hard
  edge, so whole patches of a sunny wall went dark. The checks in oak faded
  with the distance, not with the size of a pixel, and broke into dashes.

  [[tasks/mobpit-materials]]

  * fix(game): keep the corners of Mob Pit's rooms as light as real ones

  The nearer something was, the more it darkened, without end, so a white wall
  met the ceiling in a torn black line. Now it counts how much of the view it
  takes: half at the foot of a wall, never all.

  [[tasks/mobpit-contact-shade]]

  * fix(game): keep the corners of Mob Pit's rooms as light as real ones

  The nearer something was, the more it darkened, without end, so a white wall
  met the ceiling in a torn black line. Now it counts how much of the view it
  takes: half at the foot of a wall, never all.

  [[tasks/mobpit-contact-shade]]

  * feat(game): mirror the real windows of a room in Mob Pit's polished floors

  A floor, a worktop or a stove showed the same bright band wherever it was.
  Now the light of a house tells how open each of its walls is, and what is
  polished mirrors the windows, the open door and every hole that was struck.

  The boards of a floor are of one wood, not of many.

  [[tasks/mobpit-materials]]

  * feat(game): let one look into the cups and bowls of Mob Pit

  They were solid blocks of clay with a flat top. The mouth of one shows the
  inside behind it now, straight in a cup or a chimney pot and round in a bowl.

  Cloth is less blotchy, and the veil behind the page's text hides less of the
  picture.

  [[tasks/mobpit-materials]]

  * fix(game): let no light through below the roof of the shop

  From the street one looked past the board on the cornice, between the
  rafters, into the roof: in the evening a bright line under the slates. The
  board now ends at the lowest batten. The four corners above the cornice
  were open too. Two bricks fill each, parted from the gable, which sinks
  less than the cornice. The gables reach closer to the slates, so that
  fewer spots of the bright boards outside are seen from within.

  Of 175,000 looks from the street at the eaves 4,000 got in, now none.

  Implements [[tasks/mobpit-materials]]

  * fix(game): let players into the shop without aiming

  A player had 40 cm of play in the doorway, and stood before a post if off
  by more. It is half as wide again, with a door that folds to one side. The
  way on to the stairs is free as well: the goods beside it stand on a shelf
  above one's head, and the newels are out of the way at both ends. The rail
  now rests on its balusters; it hung between the newels before.

  The lamps hang further from the walls. The one behind the window burned
  the end of the wall white: 16 times as bright as walls are on average, by
  the reckoning of the branch for light. Now no wall is over 7 times.

  Implements [[tasks/mobpit-materials]]

  * feat(game): let the weather outside reach into Mob Pit's houses

  Clouds took nothing from the light in a room, so that a storm looked darker
  outside than in. Now a room gets dull under them, and its lamps go on in a
  storm as they do at dusk. Rain and snow no longer fall through a roof.

  [[tasks/mobpit-contact-shade]]

  * feat(game): let the weather outside reach into Mob Pit's houses

  Clouds took nothing from the light in a room, so that a storm looked darker
  outside than in. Now a room gets dull under them, and its lamps go on in a
  storm as they do at dusk. Rain and snow no longer fall through a roof.

  [[tasks/mobpit-contact-shade]]

  * feat(game): give Mob Pit a sky, clouds and mountains like photos

  The background gave most outdoor pictures away: a flat cut-out of
  mountains, the same white streaks in every weather and one strong blue.

  The mountains are now a height field around the plain, with gullies,
  forest, scree and snow, surveyed once for each world. The sun and the
  shade of the ground before them light them at every hour, and the air
  between makes the far ranges paler. Clouds are cumulus, a deck that sags
  in the rain, or thin ice. All of it is worked out in linear light and
  kept in one buffer, which the dome, water, the fallen star and lightning
  read through the same functions.

  Implements [[tasks/mobpit-materials]]

  * fix(game): give Mob Pit's dusk, nights and weather changes real colours

  After sunset the sky goes from yellow low over the place of the sun
  through rose to blue, and the mountains stand before it as dark blue
  shapes. The moon lights the night sky and is smaller. A sky full of clouds
  shows their folds, and the sun no longer shines through it as a dot. While
  the weather changes, the old and the new clouds blend by how much they
  hide, which leaves no hard edges.

  The ink world measures its paper by a darker sky now, so it looks as it did.

  Implements [[tasks/mobpit-materials]]

  * test(game): tell what broke long ago in Mob Pit's castle from what is whole

  * fix(game): let no pane of Mob Pit's houses cast a shadow

  Which walls cast one is now decided anew in each frame, for panes as well, and
  those have no shader for it: the page fell back to the old renderer.

  * feat(game): grow Mob Pit's plants and trees like real ones

  Next to the new buildings the plants gave the picture away: leaves were
  two or three flat triangles, conifers stacks of teal plates, and distant
  trees a few large cards.

  Every leaf is now a bent strip, and a shader cuts the outline, veins,
  holes and brown spots of its species out of it. Every tree uses the
  recipe of the old forest: sheets of twigs with leaves or needles that
  become clusters from afar. Sunlight shines through both. In winter only
  the twigs of a deciduous tree are left, and snow lies in patches.

  Planting positions and collision stay as they were. The old card trees
  remain for the Babylon client only.

  Tests: renderer 227 passed before the last change to the snow in
  tree.wgsl, which was only looked at in the browser. World: botany and
  architecture 48 passed; the full run had not finished.

  Implements [[tasks/mobpit-materials]]

  * feat(game): show broken brick inside Mob Pit's old walls

  Behind the bricks of a front were round pebbles in lime. Photos of broken walls
  show rough courses of bats, with more lime than anyone would leave in sight.

  Implements [[tasks/mobpit-materials]]

  * feat(game): give Mob Pit's plain rows of trees and its cirrus fibres

  The high clouds all bent along the same wave. They lie at two heights now,
  each with a wind of its own, and are made of finer fibres with more open
  sky between them.

  The plain before the mountains was one even colour. It has meadows and rows
  of trees, larger and darker the closer they are. The fog of the rooms fades
  into the same plain, so there is no edge where it begins, and rain, fog and
  snow hide it like all that is far.

  Rain close to the eye was drawn as wide white bars. It is thin and faint.

  Implements [[tasks/mobpit-materials]]

  * fix(game): mirror Mob Pit's new sky in the panes of its houses

  Implements [[tasks/mobpit-materials]]

  * feat(game): let varnish mirror Mob Pit's rooms, and curtains hang in folds

  Side by side with photos of kitchens and living rooms: a floor there shows the
  lit walls and the ceiling where they are, not as bright as the place one looks
  at. The light beside a door no longer burns out.

  Implements [[tasks/mobpit-materials]] and [[tasks/mobpit-contact-shade]]

  * feat(game): give Mob Pit's sofa stuffed covers

  Implements [[tasks/mobpit-materials]]

  * fix(game): hide Mob Pit's horizon in fog

  In fog the plain kept a tenth of its own colour, so a straight dark edge
  ran across the picture where it met the haze, far behind the few metres
  one can see. The plain now takes the colour of the fog completely. Thin
  haze, rain and snow stay nearly as they were.

  Implements [[tasks/mobpit-materials]]

  * feat(game): weather Mob Pit's castle like Bodiam

  Whole stretches of a wall rusted yellow or went grey, where each stone had
  a colour of its own before. Water runs down from the ledges in narrow dark
  streaks, and the beds in the stone no longer look like the grain of wood.

  Implements [[tasks/mobpit-materials]]

  * fix(game): keep Mob Pit's castle in sight near a boss

  Close to a boss the fog ended after half the distance. In a storm half of the
  castle was gone, while the hills behind it could still be seen. Now the haze
  begins sooner there, and reaches as far as elsewhere.

  Implements [[tasks/mobpit-materials]]

  * feat(game): let Mob Pit's snow fall as soft clumps

  Flakes were stars of six points as wide as a hand. They are lumps of a few
  flakes now, out of focus close to the eye and a pixel or two far away.

  Implements [[tasks/mobpit-materials]]

  * feat(game): give Mob Pit paler lamps and a bluer dusk

  By lamplight a photo of a room is nearly neutral, and the sky after sunset is
  steel blue. Rooms were orange, and the sky purple.

  Implements [[tasks/mobpit-contact-shade]]

  * feat(game): give the fruit tree a crown and calm the meadow

  The fruit tree near the house still had its old crown of a few large flat
  leaves on a cone. It now grows from the same recipe as every other tree of
  the WebGPU client, and its figs hang from the twigs of that crown, as many
  as the server says there are.

  Ferns are smaller, stand on a bare stalk and hang over at the end, and
  hart's tongue has the width of a real leaf. The stiff sticks in the grass
  were stalks of nettles whose leaves had been left out at a distance: at
  every level of detail the leaves now cover the whole stalk, which is also
  thinner. Horsetails have whorls from the foot to the tip.

  At night the grass was lit by a sun below the horizon and by a moon that
  was twice too strong. It now takes its light from the moon, like the stone
  around it. The firs of the airfield are olive instead of blue-green. Snow
  lies on leaves in lumps and no longer turns them into white paper.

  Implements [[tasks/mobpit-materials]]

  * feat(game): light the windows of Mob Pit's other houses at dusk

  Only the closest house has light of its own in its rooms, so the panes of all
  others stayed dark at night.

  Implements [[tasks/mobpit-contact-shade]]

  * fix(game): lay brown earth beside Mob Pit's paths

  A scan of dried red clay covered the trodden earth and its small stones. It
  only lends its cracks to bare ground now, and leaves the paths alone.

  Implements [[tasks/mobpit-contact-shade]]

  * fix(game): close the slit between Mob Pit's castle walls and towers

  One could look through it to the sky. It is as wide now as it has to be for
  wall and tower to stand and fall alone, and the parapet reaches the tower
  beside the way out onto the walk.

  Implements [[tasks/mobpit-materials]]

  * feat(game): let the sun dazzle in Mob Pit's rooms

  A room is shown brighter than it is, as an eye that is used to it sees it, but
  the sun that fell in was not. It lies on the floor as brightly now as on a photo.

  Implements [[tasks/mobpit-contact-shade]]

  * fix(game): fray the water stains on Mob Pit's walls

  They were even stripes with hard edges. Water leaves soft runs that the grain of
  the stone breaks up.

  Implements [[tasks/mobpit-materials]]

  * fix(game): calm the green of Mob Pit's trees in the sun

  Far too much yellow light came through their leaves. And no twig grows through
  the wall of a house any more.

  Implements [[tasks/mobpit-materials]]

  * fix(game): draw the core of Mob Pit's brick walls on each lump of it

  Its courses followed the room, so they smeared on level faces and on all that
  fell. They belong to the piece now, and from above one sees the wide sides.

  Implements [[tasks/mobpit-materials]]

  * test(game): count Mob Pit's drawn frames instead of the browser's

  The game redraws in some animation frames only, so the check of the meadow
  read the grass of the frame before.

  Implements [[tasks/mobpit-materials]]

  * feat(game): press the plaster of Mob Pit's shop between laths

  From behind it was a flat sheet of paper colour.

  Implements [[tasks/mobpit-materials]]

  * feat(game): mow a lawn in the yard of Mob Pit's house

  The whole lot was kept clear of grass. Now a building tells which ground it
  covers, and what lies between the house and its fence is kept short.

  Implements [[tasks/mobpit-materials]]

  * feat(game): clothe Mob Pit's hedges in twigs of small leaves

  They were a smooth body with some flat scraps on it. Each card is a twig of box
  now, spread evenly over sides, round ends and top.

  Implements [[tasks/mobpit-materials]]

  * feat(game): mow around the fence of Mob Pit's house as well

  Implements [[tasks/mobpit-materials]]

  * fix(game): keep the paint within Mob Pit's house even

  Cabinets and doors were as blotched as boards in the rain.

  Implements [[tasks/mobpit-materials]]

  * fix(game): keep the light of Mob Pit's rooms within their walls

  The lamp of the living room shone through the wall into the kitchen, since
  light was blended between places on both sides of it.

  Implements [[tasks/mobpit-materials]]

  * feat(game): give Mob Pit's granite counters a finer grain

  Implements [[tasks/mobpit-materials]]

  * fix(game): break nothing in Mob Pit before the balance is found

  Implements [[tasks/mobpit-materials]]

  - A joint could break at 1.5 times its strength while the search was still
    ten times too far from its end. One breach of the house broke 119 joints
    that would have held. Now a search may take as many calls as it needs, and
    nothing breaks before it ends.
  - A building that nobody touched learns what its joints carry, so that a
    blow only changes what is near.
  - What is left of a struck piece took over the force of a joint with the
    wrong sign where it was the second of the two.
  - The teeth of a broken pane overflowed a byte: in a debug server a window
    that broke stopped the room.
  - Pieces that are nowhere near are not felt for voxel by voxel, and the middle
    of a whole piece is not summed up: the castle joins in 0.3 s instead of
    1.2 s, with the same 11,700 joints.

  * perf(game): have ready what a fall in Mob Pit needs

  Implements [[tasks/mobpit-materials]]

  - A room looks for the balance of its building from when it opens, one call
    in each tick, and then makes the shapes for the physics, 60 in each tick.
    They stay. Before, the first stone that fell from the temple cost a tick of
    49 ms, now 2 ms.
  - A stone that comes to rest or moves again keeps its shapes. To make them
    anew took up to 250 ms in one tick while a corner of the castle fell.
  - What stands blocks the way as before as long as only rubble moved, so it is
    not looked at again.

  Open: `a_winter_blast_breaks_the_wall_and_a_second_cut_floods_the_dry_hollow`
  and `a_player_hews_a_way_through_a_wall_and_it_stays_open` in rooms/tests fail
  once this meets feat/mobpit-materials. A corner of the temple finds no rest
  within 3000 ticks.

  * feat(game): let less sky into the joints and hollows of Mob Pit's walls

  In the shade all stones of a wall were about as bright as the gaps between
  them. In photos of such walls the darkest places are a tenth as bright as the
  stones that stand out.

  Implements [[tasks/mobpit-materials]]

  * feat(game): let a charge break what stands around it in Mob Pit

  A charge dug a crater of almost three metres and did no more to a wall
  beside it than one laser shot, which a hard stone takes without a crack.
  Its pressure now goes into every joint and piece around it, less of it
  further away: mortar gives way within about two metres, thin things break
  further off, a pane from four metres. What came loose, and what lay
  there, is thrown away from it.

  Fixes a_winter_blast_breaks_the_wall_and_a_second_cut_floods_the_dry_hollow.
  a_player_hews_a_way_through_a_wall_and_it_stays_open still fails here.

  Implements [[tasks/mobpit-materials]]

  * fix(game): shove heavier stones out of a hewn way in Mob Pit

  A stone of up to 150 kg gave way to a player who walks against it. The
  long stones that bind a wall weigh 170 to 220 kg. One of them in the hole
  closed it for good. 250 kg give way now, slowly.

  At 17 places along the wall of pit.1.-1 a way is open after 2.2 rounds of
  hewing on average and 5 at most. It was 7.5 and 18. Fixes
  a_player_hews_a_way_through_a_wall_and_it_stays_open.

  Implements [[tasks/mobpit-materials]]

  * fix(game): hang the blind of Mob Pit's house by wider tapes

  The slats lie before the two tapes that they hang on, so they pull at the
  end of those off its middle: 1.68 times what holds there. A search that
  ended too early did not see it. The tapes are 40 mm wide and 18 mm deep
  now, not 30 and 10. The most that any joint of the house carries is 0.78.

  Implements [[tasks/mobpit-materials]]

  * perf(game): find the balance of Mob Pit's buildings in a third of the time

  The search was led by single pieces and by at most 40 large groups. More
  groups did not help: what was slow lay within them. Now every piece joins
  the one that holds it the most, those sets join again, and so on until
  nothing is left to join. Each set only knows how it gives way alone, so
  the groups and their large matrix are gone.

  Rounds until the balance, and time for all of them on a Mac:
    house   1122 -> 157, 160 -> 22 ms
    shop     850 -> 341, 261 -> 110 ms
    castle   210 -> 104,  33 -> 16 ms
    temple   150 -> 136,  11 -> 8 ms

  It also ends where the balance is. For the house the old search ended
  with two joints off by 1.3 times what they bear. A test compares with the
  exact balance now.

  That showed about twenty ceilings and floor boards of the untouched house
  that would snap once somebody knocks nearby: a piece does not give in
  this model, so a thin sheet carried its joists. Thin boards of wood and
  plaster do not snap under weight any more. Their nails let go.

  A building at rest is searched a little further, so that a blow on one
  that knows what it carries has its answer at once. Fixes
  every_building_fits_and_stands and
  a_building_learns_what_it_carries_and_keeps_that with the finished shop.

  Implements [[tasks/mobpit-materials]]

  * test(game): count the places of the city and of the ruins in the atlas

  Implements [[tasks/mobpit-materials]]

  * feat(game): give the house a lawn of fine, short grass

  The blades of a mown place are a third as wide, 6 cm long and stand up to four
  times closer near the eye. The ground between them, and under every meadow,
  shows a sward of blades lying across one another instead of blotches.

  Implements [[tasks/mobpit-materials]]

  * fix(game): keep photo maps off turf, snow and hewn stone

  The maps painted brown and green blotches over the grass, turned snow blue and
  gave every stone of a cottage the same colour. Snow is one nearly white pigment
  everywhere, and the ground takes the green of the blades that stand on it.

  Implements [[tasks/mobpit-materials]]

  * fix(game): let no thistle bloom in the snow

  In winter a plant that had not ripened fell through to its flowers. It shows
  its dry head now. A test checks which tiles of grass belong to a lawn.

  Implements [[tasks/mobpit-materials]]

  * refactor(game): light the forge from the pool of lamps

  The forge had a point light of its own. The renderer takes eight lights in
  all, and each one that comes or goes compiles the pipelines anew. It now
  borrows a lamp while it burns, like all other steady lights.

  [[tasks/mobpit-materials]]

  * feat(game): sharp sun shadows close to the eye

  A second map of 20 m follows the eye by whole texels of 1 cm, next to the
  one of all that is around. Window bars, pickets and railings now throw
  shadows that can be recognised. Their edges are as soft as half a degree
  of sun makes them: sharp at the foot, softer with the distance.

  The outer faces of masonry go into the maps, not the inner ones, so no
  light gets in along floors and under eaves.

  `Light::Sun` of the engine fits its two maps around the whole view. With
  this lens the near one would have texels twice as large.

  [[tasks/mobpit-materials]]

  * feat(game): grow full crowns with leaves of their own size

  Broadleaves were flat shelves of leaf cards on a bare trunk. Tufts of
  sprays now fill an egg-shaped outline that starts low and bulges to some
  sides, and each one hangs on a bough of the nearest limb.

  Single leaves are strewn over a spray in small tufts. From afar each
  stands for several, so one routine serves every distance. Pigments and
  light follow photographs of birch, oak and lime. Crowns were lit from the
  wrong side, because rooms are drawn mirrored: that is fixed too.

  [[tasks/mobpit-materials]]

  * feat(game): let rain soak walls and stand on paving

  Stone that drinks water turns darker and deeper in colour, water runs down
  walls in streaks and splashes up at their foot. On level stones, paths and
  streets it stands, mirrors the sky and ripples under the drops, whose rings
  are no longer as wide as a plate.

  Implements [[tasks/mobpit-materials]]

  * feat(game): let snow lie on clipped hedges

  A hedge knows how far each of its leaves is below its top. There its body
  turns into a bumpy cap of snow, and only some leaves reach out of it.

  Implements [[tasks/mobpit-materials]]

  * test(game): count the body of a hedge among the leaf shapes

  Implements [[tasks/mobpit-materials]]

  * feat(game): give each kind of tree its own bark and leaves

  Bark drew the zero lines of one noise field, which looked like snakes.
  It now breaks into plates: tall ridges on an oak, broad ones on a pine,
  small scales on a spruce. A birch is white with thin lines and torn at
  its foot. Leaves are folded blades with veins, and those of an oak have
  round lobes.

  Birches turn yellow in autumn, spring green glows less, and the lowest
  twigs no longer end in one flat plane.

  [[tasks/mobpit-materials]]

  * fix(game): let grass grow up to the castle's walls

  Two metres of bare ground lay around them, for the whole square of the
  castle counted as covered.

  Implements [[tasks/mobpit-materials]]

  * fix(game): let a player in whose room is slow to wake

  A room refused each socket whose join took over five seconds with "no
  Hello in time", although the Hello was there and the room itself was slow.
  To a client an Error is final: the page stayed on "Loading your Crawler
  cell" for good. Under load 30 of 720 joins ended like that, now none.

  The deadline is for the Hello to come, not for the answer, and a socket
  that stays silent is closed without an Error, as the native driver does.
  The client then tries again. celld refuses to send close code 1008, so the
  socket had stayed open before.

  [[tasks/mobpit-materials]]

  * feat(game): wear the ground around gardens, hearths and plinths

  Where no blade grows lay a flat, bright green. It is earth now, as beside
  the paths.

  Implements [[tasks/mobpit-materials]]

  * feat(game): plant real trees along the city streets

  Street trees were cards near the eye and six blobs further off. They are
  elms now like those of the rooms, pruned back from the wall, at every
  distance where a block shows its details. They follow the seasons, the
  wind and the snow, and are drawn anew together with their block. A test
  keeps every crown out of the houses.

  [[tasks/mobpit-materials]]

  * feat(game): keep a conifer's shoots at every distance

  From twelve metres on a spruce dissolved into round flecks, as if it had
  leaves. Its far marks are slim now and lie along the shoots, so that the
  boughs hang the same from near and from far.

  [[tasks/mobpit-materials]]

  * feat(game): fine shadows on people and animals

  Avatars, birds and four-legged animals take the sun from the same lookup
  as all else, so a fence or their own gear throws a sharp shadow on them.
  The light through leaves gets a file of its own: it needs the climate,
  which these do not have.

  [[tasks/mobpit-materials]]

  * fix(game): let a player in whose room is slow to wake

  A room refused each socket whose join took over five seconds with "no
  Hello in time", although the Hello was there and the room itself was slow.
  To a client an Error is final: the page stayed on "Loading your Crawler
  cell" for good. Under load 30 of 720 joins ended like that, now none.

  The deadline is for the Hello to come, not for the answer, and a socket
  that stays silent is closed without an Error, as the native driver does.
  The client then tries again. celld refuses to send close code 1008, so the
  socket had stayed open before.

  [[tasks/mobpit-materials]]

  * feat(game): let algae and lichen darken the castle's heights

  Black curtains hang down from the battlements where rain runs, with pale
  crusts of lichen on them, as on Bodiam Castle. Each stone was set a little
  differently and has a light of its own.

  Implements [[tasks/mobpit-materials]]

  * feat(game): furnish the cottage around a burning hearth

  A chimney with a fire under a kettle, a box bed, shelves with crockery, a
  table, benches and a rug, and a wood pile and a water butt outside. All
  of it is built of pieces that stand by gravity and break like their
  material.

  The fires of a plan now make flames, soot and evening light, and no lamp
  shines through a wall. Barrels, tables and shelves are shared by all
  buildings in masonry/furniture.rs.

  [[tasks/mobpit-materials]]

  * feat(game): divide trunks into twigs and lay snow on them

  The stem of a bare tree ran through its crown as a blunt post. Each limb
  takes its share of it now, until the stem is a twig itself. Twigs are
  straighter and finer and bear side twigs, and half of the sky shows
  through a winter crown.

  Snow lies as a line on the upper side of each bough and twig. Birches
  hang their twigs, are lighter, and their white stem shows through.

  [[tasks/mobpit-materials]]

  * feat(game): build the city's fronts of bricks and stones

  The walls of the city were flat colour with lines drawn on it, next to
  houses that are made of pieces. Now the program of those pieces draws the
  city too. A wall is still one face, and the shader works out which brick or
  block lies at a place: Flemish bond, courses of ashlar, voussoirs around an
  arch, quoins, boards and slates. Lime render falls off and shows the bricks.

  Windows are real openings, set back in their reveals, with frames, bars and
  panes. From further off the same window is one painted face with a room
  behind it, so the special shadow program and the old wall shader are gone.
  A room where nobody is gets little of the day.

  Implements [[tasks/mobpit-materials]]

  * fix(game): let leaves go dark in rain and storm

  As much light of the sky came through a leaf in a storm as on a clear
  day, so crowns glowed before dark walls. Rain and storm now take the
  same share of it as of all other light of the sky.

  [[tasks/mobpit-materials]]

  * feat(game): open up spruce boughs and bend the leaders

  The shoots of a spruce stand apart, with thin uneven twigs on them, its
  bark has fine flat scales, and dead twigs sag from the lower stem of
  every conifer. The top of other trees turns at each limb instead of
  standing up like a rod, and no moss is left on charred bark.

  [[tasks/mobpit-materials]]

  * feat(game): build room walls, hearths and arches of real stone

  Inland walls are laid of field stones without mortar, each a lump of its
  own. Hearths and columns stand on courses of cut blocks under an iron bowl,
  arches lost their painted bands, and all squared stone has beds, stains,
  lichen and moss at the scale of the photographs. Embers have the size of
  sparks.

  Part of [[tasks/mobpit-materials]].

  * feat(game): make ponds and brooks dark, clear and still

  Fresh water was lit like a lagoon: turquoise, with the same glitter
  everywhere and sea foam along every bank.

  It is now computed in linear light as brown water that is clear for an
  arm's length. It mirrors the trees, banks and walls, looked up in the
  picture that is already there, and the sky where that does not reach.
  Gusts ruffle patches of a pond and leave the rest smooth. In a brook
  the ripples stand over the stones. From below it is olive.

  The survey's `sea` tells the two apart, so coasts keep their look.
  Breakers and their sound need the swell of the sea now.

  Implements [[tasks/mobpit-materials]]

  * fix(game): close zone sockets with codes celld accepts

  celld (0.6.2 and 0.6.3) lets a zone close a socket only with 1000 or
  3000-4999, and with a reason of at most 123 bytes. The zone host used 1012,
  1008 and 1003 and dropped the error, so a refused, flooding or text-sending
  client kept its socket, and a player whose room was replaced by a new
  deployment hung for good.

  - `protocol::close` (`GameCloseCode` in the SDK) names the codes: 4000
    DROPPED, 4008 REFUSED, 4012 RESTARTED. The native driver sends them too.
  - The SDK rejoins at once with a fresh ticket on 4012 and on celld's own 1012.
  - A close celld refuses is logged.
  - The SDK closed with 1002 after an unreadable message, which browsers
    refuse as well: it stayed on a dead mirror. It now drops with 4000.
  - After joining, an unreadable or second Hello message is answered and
    spends a token, as PROTOCOL.md says and the native driver does; the
    close, now working, would have thrown such a player out.
  - A client that left while its Hello was waking the zone joined it all the
    same and kept it awake for good. It is now dropped like any lost player.

  Implements [[tasks/game-zone-close-codes]]

  * fix(game): let the sun through the crowns of trees

  The engine hands the shadow pass a chart that is turned upside down, so
  the outer two thirds of every spray counted as wood and cast as a whole
  sheet. Leaves throw their own shadows now. Under a birch about a fifth
  of the ground is lit, as in photographs of dappled shade.

  [[tasks/mobpit-materials]]

  * feat(game): less grain in wide edges of shadows

  Pixels here and there took a wide edge for full shade or full sun: the
  search for what stands in the way was no wider than the edge itself.
  Wide edges take 24 taps in place of 16, narrow ones cost what they did.

  [[tasks/mobpit-materials]]

  * feat(game): crack the bark of pines unevenly

  The plates of a pine lay in dark joints of one width, like cobbles. They
  are longer and greyer now, in cracks that are open in some places and
  closed in others.

  [[tasks/mobpit-materials]]

  * feat(game): give the city shop fronts, pipes and lit floors

  A front was a wall with holes. Shops now have a fascia with gilt letters
  between pilasters, or an awning, houses have gutters and downpipes, and
  timbered ones a real frame. Each floor is lit or dark as a whole, and near
  and distant windows draw the same curtains from one number. Panes mirror
  the street, and doors and posts have paint that wears off.

  Walls that were hit part along their joints, and render falls off laths.
  Those damaged states have not been judged in the browser yet.

  Implements [[tasks/mobpit-materials]]

  * fix(game): make bare twigs grey instead of reddish

  Before a white sky they stood as a red haze. In photos they are grey
  brown to nearly black.

  [[tasks/mobpit-materials]]

  * feat(game): furnish the timber house and the tea shop

  Rooms had walls, cabinets and little else. Now there is a kettle and a pot on
  a range of brushed steel, fruit, bread, mugs, jars and bottles, a clock, a bin
  and stools; books, a newspaper, tulips, plants, a throw, rugs, split logs and
  prints; a coat, boots and a mat at the door. The shop sells tins, cartons and
  jars of tea over a counter with scales, a till and a tray of cups, and has
  sacks, a chalk board and a table at its fire. Somebody lives above it.

  Each is made of pieces that stand by their weight and break like what they are
  of: ceramic, tin, paper, food and leaves are new materials (17 to 21). What
  was only put down has a bond of its own, LAID, as the search for the balance
  ends before it knows what weighs that little.

  A piece no larger than a hand no longer stops a body: one got caught on the
  knob of an open door. Something round and small gets fewer strips.

  The shop had to give up pieces for this: longer rubble behind the plaster,
  longer sheets and battens. It has fewer joints than before.

  Implements [[tasks/mobpit-materials]]

  * feat(game): let herbs die back in winter

  Nettles, bracken, thistles and the flowers of the meadow kept all their
  broad leaves in the snow, only dyed orange. They die back now, as other
  plants with that trait already did, and some leave dead stalks.

  [[tasks/mobpit-materials]]

  * feat(game): close arch joints, clear far granite, age leaves by season

  Mortar stands behind the joints of an arch, so no sky shows through. Water
  stains run only down steep rock; on the slopes of far mountains they were
  spots. Undergrowth keeps its green in summer and goes brown in the frost.

  Part of [[tasks/mobpit-materials]].

  * fix(mobpit): bring a large ruin to rest within seconds

  With a quarter of its lowest storey gone, a castle or a temple shook for
  more than 3000 ticks, and a shop gave way for as long.

  - What cracks was taken out of the simulation and put back as new bodies.
    It lost all its contacts and its age, so a heap never settled. Now the
    heaviest part keeps its body, and only the shapes that changed are
    replaced. The shapes of stones are kept, which was most of a slow tick.
  - What does not get anywhere is given more patience the longer it shakes.
    Small things roll out sooner, and gravel goes from the top of a heap
    only, so that nothing below it wakes up.
  - Everything that is asked for more than twice what it bears gives way at
    once, not only the worst of it. While few things move, the search for
    the balance has three goes in a tick.
  - To see what hangs together takes half the time.

  A player pushes on against a stone as soon as it stands still again,
  not when it came to rest. The test of a hewn way walks in the room that
  wakes up: before, it took the way in one room for open because it was
  in another one.

  Implements [[tasks/mobpit-materials]]

  * fix(game): keep brook ripples from shearing, close gaps in the mirror

  The wide ripples of a brook moved by the current times the whole clock.
  The current differs from place to place, so they were pulled into thin
  streaks the longer a session ran. They stand over the stones now, as
  they were meant to.

  A mirrored ray that crossed a wall early in a step counted as a miss.
  That drew dotted lines of sky along the mirrored wall.

  Implements [[tasks/mobpit-materials]]

  * feat(game): crease the cloth, cast the till, print the sacks

  The sofa was as smooth as a board: cloth that somebody sits on has narrow
  creases now. The till is cast with scrolls, has keys, and shows behind glass
  what was paid last. Notes stick to the fridge, sacks have a print, brass is
  less orange and tea in a cup less black.

  Implements [[tasks/mobpit-materials]]

  * feat(game): age the cottage's door and the boards of its roof

  The door is five uneven boards on ledges, with strap hinges, nails and a
  forged ring, worn pale around the ring and grey at its foot. The roof is of
  lapped boards that turned silver, dark and mossy where they stay wet.

  One stone spreads what the chimney's beam brings, for some cottages had a
  joint there over its strength. Logs a hand's width apart are one fire.

  [[tasks/mobpit-materials]]

  * feat(game): fill the castle's yard with what people used there

  Fire baskets on iron arms light the ways through the walls at night, the
  lean-to is a kitchen with a kettle over its fire, and the well has a drum
  with a chain, a crank and a roof. A cart with sheaves, crates, casks,
  firewood and banners stand and hang along the walls, and the gate's leaves
  have nails and a ring.

  By day a fire under the open sky adds little light. Oak outdoors is grey.

  [[tasks/mobpit-materials]]

  * feat(game): even lamps, letters that read, trodden flags

  The white glass of a lamp was drawn like a pane, over what is behind it, so
  the shade of the room behind lay on it. It is a solid piece now, and shines
  most in its middle.

  Letters were dots by lot, and mirrored on half of all faces. They have stems
  and bars now, and run the way one reads. The newspaper's headline is smaller
  and grey.

  Where people walk flags are worn smooth, and dirt creeps in from some joints
  only.

  Implements [[tasks/mobpit-materials]]

  * feat(game): somebody is at work in the open corner

  The corner without plasterboard looked like a level that nobody finished. A
  step ladder stands under the hole in the ceiling now, on a sheet of canvas,
  with a bucket of joint compound and its knife, a drill, a box of screws and a
  hammer. An offcut leans with the other sheets.

  Implements [[tasks/mobpit-materials]]

  * feat(game): bury meadows in snow and darken pine needles

  Snow presses most of the grass down, and what stands out of it is
  bleached straw, as in photos. Before, a dense grey-blue meadow hid the
  snow. Needles of pines are darker and less yellow.

  Part of [[tasks/mobpit-materials]].

  * feat(game): grow real cattails, reeds, irises and water lilies

  Cattails were red hexagonal rods, and lilies looked cut from paper. A
  cattail has a round velvet head as thick as a thumb now, with a dry
  spike above it, between long bluish leaves that turn a little. Some
  heads burst into wool, most of them in winter. Lily pads are notched and
  lie flat, and a white lily is a cup of many petals.

  Thin stalks have few sides. A bed of rushes has hundreds of them, and
  the triangle budgets of the rooms stay as they were.

  Implements [[tasks/mobpit-materials]]

  * feat(mobpit): plaster falls in plates, sheet rock cracks

  The old plaster of the shop came down in sheets of 1.2 x 1.6 m. Now a blow
  takes off the plates of 10 to 60 cm around it, as far as its work goes.
  What loses its hold leaves its laths and falls in plates too.

  Sheet rock still turns to dust where it is hit. A strong blow also cracks
  it from there to its edges. The three or four pieces between the cracks
  hang on their screws and on their paper, until that is torn.

  How something breaks is asked of its seat, because both are plasterboard
  and differ in their paint only.

  Implements [[tasks/mobpit-materials]]

  * feat(game): windows shine on the floors they stand over

  A floor showed nearly the same light everywhere. A window is several times as
  bright as the room, so its light lies broad and soft on the boards below it
  now, drawn out the more the further away it is and the duller they are.

  Implements [[tasks/mobpit-materials]]

  * fix(game): keep dusty metal from turning black

  Dust makes a place less of a metal, and below nine tenths it showed neither
  what a metal mirrors nor what anything else scatters. It fades now.

  Implements [[tasks/mobpit-materials]]

  * chore(game): drop two imports that nothing uses

  Left over from when the glass of lamps became a solid piece.

  Implements [[tasks/mobpit-materials]]

  * feat(game): let fire add light and shine on the grass

  Flames add their light to what is behind them instead of covering it,
  in the yellow and orange of photos. A fire in a bowl shines over the rim
  and not through it, reaches further at night, and lights the grass. The
  haze step of the window panes now serves the flames too, so distant fires
  lose the pale discs that fog drew around them.

  Part of [[tasks/mobpit-materials]].

  * feat(game): panel the city's doors and glaze them with reeds

  A door leaf was a flat red board with grey rectangles. Its panels now
  have mouldings and a raised field, the panes are of reeded glass that
  pulls the lit room behind them apart, and a brass bar sits on a plate.

  Implements [[tasks/mobpit-materials]]

  * feat(game): let lamps and windows light the city's streets

  The street was nearly black in the evening: the point lights that were
  meant for it never reached the pool of eight. Each house now lists its
  lanterns and lit windows while it is built, the forty that give the eye
  the most light go into the climate, and one function lights walls,
  paving and cars with them. Wet ground mirrors them in streaks, and cards
  show how they light the air.

  Every window has a brightness and warmth of its own. Paper lanterns are
  round, the compass over the hall is gilt with a ridge on each point,
  iron bars wear paint with fine rust, and geraniums grow in the boxes.
  Curtains are ordinary cloth, which frees a surface code.

  Implements [[tasks/mobpit-materials]]

  * perf(game): draw fewer parts of people into the shadows

  Eyes, mouth, lashes, brows and the strands that lie flat on a head do
  not change the outline of its shadow. In the city, where most of both
  maps is people, 50 of 290 draws go from the far one and 30 of 160 from
  the near one.

  [[tasks/mobpit-materials]]

  * feat(game): give ponds and brooks wet banks and light on the gravel

  A bank was a hard dark line. The soil goes from wet to pale within a
  hand's breadth now, stones are dry only where they stand out of the
  water, gravel lies between them, and grass grows down to the edge. No
  sea foam strands on a fresh bank.

  The bed of a pond no longer carries the scan of dry earth, whose limit
  drew a straight line through the clear water. Ground under grass is
  shaded near the eye, everywhere: where blades left a gap it was a flat
  bright green, as along the foot of walls.

  Sunlight draws a moving net on the bed of shallow running water, and
  raindrops leave rings of two sizes.

  Implements [[tasks/mobpit-materials]]

  * feat(game): gather crowns around their limbs, keep ferns green

  The leaves of a tree gather around the ends of its great limbs, with sky
  and wood between them, instead of filling a ball. Oaks and pines are as
  wide as those in photos and birches less yellow. Ferns no longer turn gold
  in midsummer in rooms that have stood for a while.

  Part of [[tasks/mobpit-materials]].

  * fix(game): join all shader parts of the pond plants

  Two merged branches each added a part to the same program.

  Part of [[tasks/mobpit-materials]].

  * perf(game): send fewer rays from metal into the room

  Seven rays blurred what brushed steel mirrors. The room itself blurs its
  windows by now, so three do, and one where the metal is polished.

  Implements [[tasks/mobpit-materials]]

  * feat(game): let a lit globe glow from its middle

  It was white from rim to rim. Its glass is warm at the rim now, and bright
  where the lamp is behind it.

  Implements [[tasks/mobpit-materials]]

  * feat(game): let guards live in the castle's towers

  A fire basket lights each tower, over casks and a chest or a sack of straw,
  spears on a rail and a shield. Their ground is trodden like the yard's
  instead of green.

  [[tasks/mobpit-materials]]

  * fix(mobpit): settle a building before a blow breaks it

  A room that woke a moment ago has not worked out what its joints carry. The
  search near a blow takes all that is far away as stiff blocks, which is fine
  for a change, but not for the whole weight: one shot at a shop within the first
  two seconds parted 400 to 660 joints all over it, instead of 9 to 22 where it
  hit. The balance of the whole building comes first now.

  Implements [[tasks/mobpit-materials]]

  * fix(mobpit): let plaster fall away from its wall

  A shot drove the plates into the wall behind them. There they lost their speed,
  dropped, and stood on edge on the battens, which looked as if they hung on
  nothing. Now a plate leaves its wall with 0.6 m/s at least, whatever hit it: of
  91 plates from a free wall 1 stays in its plane instead of 41. Plates are 10 to
  40 cm wide, not up to 60.

  Implements [[tasks/mobpit-materials]]

  * test(mobpit): say what the test of a hewn way checks

  Whoever walks through a hewn way shoves loose stones, and those may jam in it.
  The test does not check that a way is open for every walk, and says so.

  Implements [[tasks/mobpit-materials]]

  * revert(game): blur brushed steel with seven rays again

  Three rays drew ragged streaks on it from close by, and no measurement showed
  that they save time. This takes back 9e363dae8.

  Implements [[tasks/mobpit-materials]]

  * fix(game): hang banners softly and cut straw in bundles

  [[tasks/mobpit-materials]]

  * fix(game): close the hall door's gaps and calm its reeds

  By day one saw the sky over the leaves of the hall's door and between
  them, and its reeded glass drew rings where the ribs got finer than two
  pixels. A head rail and a strip cover the gaps, and the ribs fade sooner.

  Far houses went black between their lamps at night. Some of the town's
  light is now everywhere, as in a photo of a wet street. A far window of a
  hall mistook its own height for a lamp and shone white by day. The letters
  over the shops run into each other and wear gold leaf, so one can read
  them.

  Implements [[tasks/mobpit-materials]]

  * feat(game): tear walls into bricks, laths and rubble

  A bay that was knocked out left a clean gap and some boxes. Now rows of
  bricks, blocks or laths hang on to what still stands beside it, each at
  its own length, the render falls off around the hole, and splinters stick
  out of the deck. Below lies a mound of lime and crumbs with whole bricks,
  lumps of brickwork, flakes of render and broken timber on it. The clear
  way of the simulation stays free.

  Cracks turn more often the finer they are.

  Implements [[tasks/mobpit-materials]]

  * feat(game): give storm clouds dark bases and bright edges

  Rain haze hid the clouds overhead as if they were as far away as the
  mountains, so a storm was one flat grey. Those overhead now stay clear, a
  closed deck is bright where it is thin and dark where it hangs low, and
  only the clouds near the horizon melt into the haze. Also clean up what
  Clippy found.

  Implements [[tasks/mobpit-materials]]

  * fix(game): let gravel go from the slope of a heap

  A stone on a slope touches the one above it, which is higher, so all but the
  tip of a heap counted as carrying something, and hundreds of stones more
  than the limit stayed. Only what lies on a stone counts now, not what leans
  on its side. Half as much moves at once when a castle comes down.

  The test of a hewn way took the furniture away without telling the players'
  movement.

  [[tasks/mobpit-materials]]

  * fix(game): keep the snow off the city's rugs

  Only the room that the player is in counts as indoors for the weather, so
  the rugs in all other houses turned white behind their windows as soon as
  it snowed.

  Implements [[tasks/mobpit-materials]]

  * feat(game): give the cars clear coat, cabins, road dirt and snow

  Parked cars were flat colour with black windows. Their paint is deeper now
  and lies under a clear coat that mirrors the sky, the houses and the lamps
  of the street; doors lean out toward a line under the windows, so the
  picture in them bends. Through the panes one looks across the cabin over
  its seats and out again. Dirt climbs up from the sills, rain runs down the
  box of a truck, rubber is as dark as rubber, and snow settles on what lies
  flat.

  The same mirrored street serves panes and paint: `across` takes how bent
  the surface is, which runs edges and windows together. This replaces the
  houses that only cars mirrored, and a driver's shadow that never showed.

  Implements [[tasks/mobpit-materials]]

  * fix(game): crease cushions like cloth, not like wood

  The long parallel creases read as grain from across the room. They are now
  shorter, narrower and rarer.

  Implements [[tasks/mobpit-materials]]

  * feat(game): break the hall's blocks at uneven lengths

  The edges of a hole in a hall were almost straight, and blocks that had
  fallen out of the wall beside it left brown patches. Rows of blocks now
  differ by up to 40 cm as those of laths do, and heavy blocks only break.

  Implements [[tasks/mobpit-materials]]

  * fix(game): let a jammed pebble come to rest

  For the last 200 ticks of a castle's collapse one pebble of 5 kg turned on
  its spot between larger stones. Each time it had turned a little it counted
  as having got somewhere, and woke all that lay around it. After three
  seconds only the way that a thing goes counts. The castle is at rest after
  761 ticks instead of 882.

  [[tasks/mobpit-materials]]

  * fix(game): keep soot off the lit rooms of the city

  A lit room of the city had the code -2 in its vertices, and since the
  cottage has a hearth everything from -1 to -2 is soot. So every shop and
  the whole library were black. Lit rooms are -3 now.

  Implements [[tasks/mobpit-materials]]

  * fix(mobpit): give panes and shingles a thickness in the physics

  A box in the physics is 5 mm smaller on each side than the piece. A pane,
  a shingle or an iron strap is thinner than both together, so its box was
  inside out, and that of something of exactly 10 mm was empty: its density
  was infinite and its mass no number. Such a bar never fell. Two of the
  others that met could fail an assertion of parry, which ends a server that
  is built for debugging.

  What is thinner than 12.5 mm now keeps a fifth of its size.

  Implements [[tasks/mobpit-materials]]

  * fix(mobpit): take stones that became gravel out of the physics

  A blow takes a loose stone apart and gives its largest part the body that
  the stone had. If all of it became gravel there was no part, and the body
  stayed where it was: other rubble came to lie on something that nobody
  sees, and a long fight left more and more of them.

  Implements [[tasks/mobpit-materials]]

  * fix(mobpit): let a laser end in wool on the server as well

  The page ends a shot at wool and at light rubble, but the three places of
  the server that trace one left that layer out. There the beam bounced off
  a blanket and broke or killed what it met next, while the blanket stayed
  whole and the page showed the shot ending in it.

  All four now share what a laser ends at.

  Implements [[tasks/mobpit-materials]]

  * fix(mobpit): keep loose stones visible in a room with many joins

  A loose stone was entity 2000 and up, and a player is 1000 and up. Every
  join, reconnect and onlooker takes a number, so after a thousand of them
  the players of a room had the ids of its stones. Of two entities with one
  id only the first goes out, and that is the player: the stone blocked the
  way on the server, but nobody saw it.

  Stones now count from above everything else.

  Implements [[tasks/mobpit-materials]]

  * perf(game): keep the picture moving at the first shot

  The first blow of a visit stopped the picture for about 0.3 s: its dust,
  its beam and the marks where it lands each had a pipeline compiled at that
  moment. The warm-up only ran near cities, and prepared the dust without the
  shadows that a blow draws it with, which is another pipeline. They are now
  drawn once, with nothing to see, while the place loads.

  The light in a hall took 20 to 28 ms at once whenever a blow opened a wall.
  It is now worked out from 50 places a frame, after the walls are mended. The
  result is the same to the bit.

  Implements [[tasks/mobpit-materials]]

  * feat(game): break boards, bricks and timber as they do

  Every break had edges as straight and as long as a voxel. Its rim now has
  corners in between that stray, far along the grain for wood, so that boards
  tear, stone and brick crumble and timber splinters.

  Also: the back of the far board of a partition is bare paper and not painted,
  plaster that fell leaves its laths on the wall and shows their print, a coat
  keeps its colour on the floor, nothing gets earth on it indoors, bricks are
  raw red inside, gypsum is white, and torn paper reaches the edge.

  Implements [[tasks/mobpit-materials]]

  * feat(game): let the day into the shops and halls of the city

  Their light was the same everywhere, whatever windows they had. It now
  fills the grid that the cottage's shader already reads: sky light through
  the windows and torn walls of the storey one is in, and in the evening
  its lanterns. Desks and floors mirror the windows that are really there.

  Implements [[tasks/mobpit-materials]]

  * feat(game): mirror the sunny side of a street in its windows

  By day the hall's windows were black holes and its lanterns white cards.
  Panes show more of the houses and the sky across the street and some of
  the room, lanterns are dusty glass around a candle, and doors get the
  light of the room they are in. Snow and sky no longer lie on floors that
  one sees from outside.

  Implements [[tasks/mobpit-materials]]

  * fix(mobpit): keep the hold of half a stone when a room sleeps

  What has parted is kept per two seats, not per two pieces. If one half of
  a cracked stone came off, the half that still held lost its joint when the
  room woke. It then hung on nothing, and a piece like that never comes into
  balance: the solver ran at full cost on every tick, and nothing of the
  building could fall by its weight any more, not even after the next hit.

  A snapshot now leaves out a gap that some piece still spans.

  Implements [[tasks/mobpit-materials]]

  * test(mobpit): give a large ruin 40 seconds to lie still

  Since gravel leaves the physics, the castle of this test falls another way
  and lies still after 956 ticks instead of 847, past the limit of 900. That
  is chance: over six castles the mean is 765 ticks with that change and 764
  without it, three were faster and three slower, and all took from 575 to
  956. What still moves is laid down 25 seconds after it broke off, so the
  limit was never implied by the code.

  Implements [[tasks/mobpit-materials]]

  * feat(game): raise the kerbs and let the street get dirty

  The road and the pavement were one flat print. A ray that crosses the
  kerb now goes on down to the road, so that one sees the side of the
  granite from the road and loses a strip of road behind it from the
  pavement. Silt lies along the kerb, moss in the joints that nobody walks
  on, and gum and stains where they do.

  Implements [[tasks/mobpit-materials]]

  * perf(game): look for the lamps in brushed metal once, not seven times

  Each of the seven rays that draw out a reflection in brushed metal went
  through all lamps of the street. One ray is enough for lamps that small.

  Implements [[tasks/mobpit-materials]]

  * feat(game): grow crystals like minerals outdoors and in caves

  The crystals of the open rooms were six-sided limbs with a glow painted on.
  They are now shaped as quartz grows: six uneven sides, six slopes that do
  not meet in the middle, many small ones around a few tall, on a low rock.
  Light bends through them, dims with depth and is caught by healed cracks and
  a milky root; snow and soil lie on them, and at night they glow faintly.

  `Shard` is the one description of a crystal: its closed faces for a mesh and
  the few numbers a shader needs to know them all. The caves use it too.

  [[tasks/mobpit-materials]]

  * test(mobpit): say how long 48 castles take to lie still

  The text of the commit that raised this limit compares with 847 ticks,
  which was with one of the two changes to the physics already made. Without
  both the castle of this test took 761, and it takes 956 now. Large ruins
  as such are no slower. Over 48 castles, in ticks until nothing moves:

      before   mean 783, median 765, from 603 to 1027, 5 over 900
      now      mean 742, median 730, from 564 to 1004, 4 over 900

  So the old limit of 900 never held for all castles, only for this one.

  Implements [[tasks/mobpit-materials]]

  * test(game): say how long each step of the signed-in run takes

  A software renderer needs minutes for this test. When it ran out of time
  in CI, nothing told which step had taken them.

  Part of [[tasks/mobpit-materials]]

  * test(game): measure what a room costs, not what else the machine does

  The middle of seven runs came to 849 µs on a machine at a load of 80, over
  the limit of 500. The same code takes 43 µs there when it is let run.

  * perf(game): survey the mountains with one height function per stage

  The compiler puts `ground`, which is long, in wherever it is called. With
  eight calls, a software renderer took 3.7 s to compile the kernel and now
  takes 1.3 s. Running the survey takes 5.4 s instead of 7.7 s there. The
  mountains are the same.

  Implements [[tasks/mobpit-materials]]

  * perf(game): give the pieces of a town a shader of their own

  The walls of a town show many pieces each, and their materials were more
  than half of the shader that draws every building. Rooms without a town
  compiled them for nothing. On a software renderer, which translates each
  shader at its first draw, that shader now costs 22 instead of 37
  processor seconds (best of five alternating rounds).

  Implements [[tasks/mobpit-materials]]

  * perf(game): prepare a town's walls on the road that leads there

  Their shader is one of its own now, so the first look at a town would
  have to wait for it.

  Implements [[tasks/mobpit-materials]]

  * test(game): load the signed-in world five times, not seven

  Leaving the airfield already proves that a new page restores the account, and
  Bob's last visit to the field that he signs in. On a software renderer every
  page translates all shaders again, up to 90 seconds on a slow runner. Allow
  the scenario 15 minutes and the job 65.

  Implements [[tasks/mobpit-materials]]

  ---------

  Co-authored-by: Claude Opus 5.6 <noreply@anthropic.com>

* chore(game): catch up when steps come late to a room (#558) (by @patrickleet)

  * chore(game): catch up when steps come late to a room

  A client sends one input a tick and a room takes one a tick, so what a
  stalled network held up waited in the room's queue for good: after half
  a second without network, everything a player did came half a second
  late. While inputs wait there, the client now sends an eighth fewer.

  Resolves [[incidents/game-late-steps-stay-queued]]

  * chore(game): forget waiting inputs on a new connection

  What waited in the last room slowed the player down in the next one
  until its first Pong.

  Implements [[incidents/game-late-steps-stay-queued]]

  * chore(game): work off every step that waits in a room

  The pacer let one input wait on top of the rounded round trip, so a
  stall left the queue two longer than before. On a sound connection
  nothing waits at any distance from 1 to 150 ms, so it needs no slack.

  Implements [[incidents/game-late-steps-stay-queued]]

  * chore(game): let the doorway test get to its doorway

  It failed now and then for three reasons that have nothing to do with
  doorways: it was killed on the way and ran out of time, it walked square
  into a wall and stayed there, or a stone that had just come to rest in
  the middle of the room stopped it before the client knew.

  Implements [[incidents/game-demo-flakes-under-load]]

  * chore(game): do not take a longer way for a queue

  The smoothed round trip takes many seconds to notice that the way to the
  room got longer. Until then the inputs under way counted as waiting, and
  the player walked an eighth slower for more than ten seconds. The last
  round trip counts now.

  The doorway test counts a correction that starts or ends at the doorway,
  and gives up a walk after four lives.

  Implements [[incidents/game-late-steps-stay-queued]]

* chore(ci): give up on a stalled git download and try again (#557) (by @patrickleet)

  A job of the merge queue hung for ten minutes on its download of three-rs-wasm and
  was stopped by its time limit. The queue threw the pull request out for it.

  git waits for a dead connection without end. It gives up after 30 s below 1 KB/s now,
  and cargo then tries again, which it does only with git's own client.

* chore(game): furnish, overgrow and break Mob Pit (#559) (by @patrickleet)

  * chore(game): catch up when steps come late to a room

  A client sends one input a tick and a room takes one a tick, so what a
  stalled network held up waited in the room's queue for good: after half
  a second without network, everything a player did came half a second
  late. While inputs wait there, the client now sends an eighth fewer.

  Resolves [[incidents/game-late-steps-stay-queued]]

  * chore(game): forget waiting inputs on a new connection

  What waited in the last room slowed the player down in the next one
  until its first Pong.

  Implements [[incidents/game-late-steps-stay-queued]]

  * chore(game): work off every step that waits in a room

  The pacer let one input wait on top of the rounded round trip, so a
  stall left the queue two longer than before. On a sound connection
  nothing waits at any distance from 1 to 150 ms, so it needs no slack.

  Implements [[incidents/game-late-steps-stay-queued]]

  * chore(game): let the doorway test get to its doorway

  It failed now and then for three reasons that have nothing to do with
  doorways: it was killed on the way and ran out of time, it walked square
  into a wall and stayed there, or a stone that had just come to rest in
  the middle of the room stopped it before the client knew.

  Implements [[incidents/game-demo-flakes-under-load]]

  * chore(game): furnish, overgrow and break Mob Pit

  Ten finished branches in one. New are a workshop of concrete and steel,
  villages built of real pieces, furnished ruins, guardians of carved
  stone, ivy and weeds on old walls, meadows in flower, and shots that
  leave a burn. What breaks leaves crumbs, splinters and powder, which
  follow from the stored damage. Guardians walk around buildings.

  Damage goes out in parts of 64 seats, so Mob Pit's server and client
  have to go out together, and a saved room starts anew once.

  Implements [[tasks/mobpit-materials]]

  Co-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>

  * chore(game): let the worn ruin of a test be worn on every machine

  The test needs a fallen lump with worn joints. Its blast left one on a
  Mac and none on an Intel Linux, which round sines differently. It hits
  where some 25 stay now.

  Implements [[tasks/mobpit-materials]]

  * chore(game): do not take a longer way for a queue

  The smoothed round trip takes many seconds to notice that the way to the
  room got longer. Until then the inputs under way counted as waiting, and
  the player walked an eighth slower for more than ten seconds. The last
  round trip counts now.

  The doorway test counts a correction that starts or ends at the doorway,
  and gives up a walk after four lives.

  Implements [[incidents/game-late-steps-stay-queued]]

  * chore(game): show the first room sooner and keep its visitor safe

  - Mobs leave a player alone until the player can see the place. They
    could kill someone whose room was still loading.
  - The building of one's own room is built in one go, and dust has a small
    shader of its own.
  - Without a graphics card, shaders that only save time are left out, and
    the first picture waits for the controls. It was drawn without the
    player before, and kept the renderer busy for minutes.
  - The two-player test waits for that first picture to be finished.

  Implements [[tasks/mobpit-materials]]

  ---------

  Co-authored-by: Claude Opus 5.6 <noreply@anthropic.com>

* chore(game): show Mob Pit sooner and draw shots as light (#560) (by @patrickleet)

  * chore(game): draw a shot as light, for everyone in the room

  A shot looked like a flat wedge in first person, and only its shooter
  saw it. It is a thin glowing thread now that leaves the right hand, runs
  to the wall and comes back weaker when it bounces. The room tells its
  other players and those who look in from next door about it.

  Implements [[tasks/mobpit-materials]]

  * chore(game): translate shaders side by side and show a picture meanwhile

  On a first visit the page stood still and black for 17 seconds while the
  browser translated one shader after the other, and again for up to four
  whenever something new came into view. The scene's shaders are translated
  side by side now, and what needs one is left out until it is there. The
  place counts as playable once its picture is complete, and an in-game
  still covers it until then. What later pictures need is asked for after
  the first one.

  The ring of the network demo no longer lies on the grass of a world.

  Implements [[tasks/mobpit-materials]]

  * chore(game): let a fire turn leaves to rust

  Leaves of a scorched tree were mixed with soot and hung there black. Heat
  browns them, a spray at a time; only the wood gets sooty.

  [[tasks/mobpit-materials]]

  * chore(game): wait for complete pictures in the two-player test

  A place is playable and the preview rendered once all their shaders are
  translated, which takes minutes without a graphics card.

  [[tasks/mobpit-materials]]

  * chore(game): do not draw halves on a software renderer

  Without a graphics card the processor that translates the shaders also
  draws. With pictures that leave something out a world took a third more
  of it: 337 processor seconds instead of 252, measured with four of them.
  There a pipeline is made in place again, as before.

  [[tasks/mobpit-materials]]

  * chore(game): give all parts of a figure the same shader

  Each combination of colour, relief and shade maps was one more of the
  longest shaders to translate, ten on a first visit. Parts without a map
  now have a plain one, which leaves five.

  [[tasks/mobpit-materials]]

* chore(game): let far things fade into what is behind them (#561) (by @patrickleet)

  * chore(game): show blinds, curtains and gilt letters as they are

  The number of flutes took the place of a curtain's paint, which made linen
  navy. A blind was shaded like a cushion, and brass letters over the shop
  were too dark to read.

  [[tasks/mobpit-materials]]

  * chore(game): let light through blinds and curtains

  Seen from the room a blind was as dark as the wall beside it. Now the day
  shines through with the shadows of the bars, and at night the lamp glows in
  the window. The edges of shadows no longer show the steps of their map.

  [[tasks/mobpit-materials]]

  * chore(game): fade what stands on a mountain into the mountain

  A path, bushes and rocks on a slope turned as blue as the sky before they
  went out of sight, with the green slope right behind them. The renderer now
  knows how high the land reaches all around, and what is far off takes the
  colour of the slope wherever one hides the sky.

  [[tasks/mobpit-materials]]

  * chore(game): show near land as clear as it is near

  Every meadow past the end of the fog had the colour of a plain some
  kilometres off. A slope 80 m away stood in pale mist, and the cliff behind
  it did not. Level ground is now lost in the air by how far off it is, like
  the mountains. A shaded cliff gets light from the meadow before it, and
  basalt is dark grey, not black.

  Refs [[tasks/mobpit-materials]]

  * chore(game): let snow lie and meadows die back in winter

  Snow has a thickness now: it buries the joints of a path and the lowest
  plants, people stand in it, and it stops under the eaves. Two of three
  tufts of a wild meadow die back in winter, what a gardener grows does not.
  Arching blades of grass were drawn with one face across the whole arch,
  up to 480 cm2, which showed as triangles on snow.

  Refs [[tasks/mobpit-materials]]

  * chore(game): remove the paper leaves from the walls

  Every formal wall had flat green quads of 15 cm glued to it, from before
  there were creepers with leaves of their own. A second system grew moss
  on the same faces, which the shader of the stone paints by now.

  Refs [[tasks/mobpit-materials]]

  * chore(game): give near mountains their real outline

  The sheet of far land was sampled every 8 m, which made pyramids of the
  peaks beside the village. It is sampled every 2.7 m within eight rooms
  now, and looks each room up once instead of once per point: three times
  the points in half the time.

  Refs [[tasks/mobpit-materials]]

  * chore(game): fade plants into what is behind them, and thin the rain

  Grass, herbs and the trees of an old wood still went over into one fog
  colour, which left pale specks on a hillside. Rain hid a mountain within
  45 m behind haze that was brighter than the clouds. It takes hundreds of
  metres now, and the haze has the colour of the sky at that height. Fog
  lies on the ground, so summits stand out of it.

  Refs [[tasks/mobpit-materials]]

  * chore(game): let water, doorways and distant ruins fade into what is behind them

  Refs [[tasks/mobpit-materials]]

  * chore(game): show each room's own part of a shot

  A shot through a doorway was drawn over its whole range by the room it
  came from, and once more by the room beyond.

  Refs [[tasks/mobpit-materials]]

  * chore(game): let the sky behind things be grey in fog

  Refs [[tasks/mobpit-materials]]

* chore(game): weathered marble, snow in blankets, and round stones and jars (#562) (by @patrickleet)

  * chore(game): weather marble as it does, and hold bright light in the frame

  A honey coloured skin comes off the temple in scales, and a dark crust
  sits where no rain gets. The brown runs looked like the grain of wood.
  Light that is too bright for the frame levels off by its strongest
  channel: marble beside a fire ended in white.

  Refs [[tasks/mobpit-materials]]

  * chore(game): let people and animals fade into what is behind them

  They were the last to fade into the one colour of the fog, by distance
  where everything else goes by depth.

  Refs [[tasks/mobpit-materials]]

  * chore(game): old oak for a castle's gate, and splits instead of smears

  Boards that are old were one flat brown outside too. Where a beam dried
  it had wide black smears: it has the same thin splits as a log now.

  Refs [[tasks/mobpit-materials]]

  * chore(game): snow on ivy, which is darker in the cold

  It stayed the bright green of summer on a white roof.

  Refs [[tasks/mobpit-materials]]

  * chore(game): round jars, and a test that ends when something floats

  Jugs, mugs, pots, bowls and lamp globes had outlines of a few straight
  lines. The search for a building's balance never ended in its test if a
  piece had nothing to stand on: now that says which building it is.

  Refs [[tasks/mobpit-materials]]

  * chore(game): keep stones in winter, and look at the horizon from the eye

  Stones and driftwood went away with the plants that die back. The outline
  of the near mountains was looked up 20 m off to both sides.

  Refs [[tasks/mobpit-materials]]

  * chore(game): snow in caps on boulders, whose edges have gone round

  Refs [[tasks/mobpit-materials]]

  * chore(game): a blanket of snow on roofs, which thaws in patches

  Each course of a roof showed as a dark stripe through deep snow, joints
  showed too, and half of the snow was snow one could see through.

  Refs [[tasks/mobpit-materials]]

* chore(game): thick snow, whole stones, moss and ragged clouds (#563) (by @patrickleet)

  * chore(game): lay each path from one stone

  Slabs of orange, blue and teal lay side by side. They now share one
  quarry, with slate setts around the square and round crusts of lichen.

  Implements [[tasks/mobpit-materials]]

  * chore(game): cut wall stones about twice as long as high

  Blocks up to six times as long as high, each in a tone far from its
  neighbour's, looked like planks. They are shorter and closer in tone.

  Implements [[tasks/mobpit-materials]]

  * chore(game): bare soil of crumbs and small stones

  It showed a scan of cracked clay five times too large. It crumbles now
  and holds small stones where rain washed it out.

  Implements [[tasks/mobpit-materials]]

  * chore(game): whole stones along the water

  How rare stones are followed the height of each pixel, which cut those
  across the limit in two. It counts at the middle of a stone now.

  Implements [[tasks/mobpit-materials]]

  * chore(game): judge each waterline stone by its own height

  Whether a stone lies there now follows from the height of the bank at the
  middle of that stone, so none is cut off along a line of equal height.

  Implements [[tasks/mobpit-materials]]

  * chore(game): cushions of moss and a carpet of duckweed

  A moss mat was a flat polygon with a few loose triangles on it. It is now a
  low patch that bulges, with its ragged rim and shoots cut out in the shader
  like the leaves of other plants. Duckweed seen from afar is a dull carpet
  with a ragged rim, no longer a bright dithered square.

  Implements [[tasks/mobpit-materials]]

  * chore(game): clouds before the heights, hills behind far things

  A rain cloud hangs about a kilometre up, so it now hides the upper part of the mountains. What goes out of sight fades into the wooded foothills, which stand nearer than the range, and no longer shows as a pale box before them.

  Implements [[tasks/mobpit-materials]]

  * chore(game): mortar behind the stones of gate posts

  One could see through the joints.

  Implements [[tasks/mobpit-materials]]

  * chore(game): finer relief on stone and leaves

  Differences between neighbouring pixels instead of one for each four.

  Implements [[tasks/mobpit-materials]]

  * chore(game): let coastal grass die back, and keep the temple's haze

  Two notes from the review of #562: only driftwood stays in winter, and
  avatars and animals in the temple fade into its own haze.

  Implements [[tasks/mobpit-materials]]

  * chore(game): lay thick snow on walls, roofs and steps

  Seen from above a room is a grid, and each cell of it knows the topmost
  face there. On those that are not too steep lies one blanket that runs on
  over joints, is round where it ends and hangs over a little. It is laid
  again where something broke, and melts around a fire.

  Implements [[tasks/mobpit-materials]]

  * chore(game): let rain clouds hang down in rags

  Only waves a kilometre long had shaped the underside of a closed deck, so
  it looked smeared.

  Implements [[tasks/mobpit-materials]]

* chore(game): draw held guns in the living world again (#564) (by @patrickleet)

  A frame of the living world is developed like a photo into a second
  picture, and that one is shown. The gun and its workbench were drawn on
  the first one afterwards, where nobody saw them.

  Implements [[tasks/mobpit-materials]]

* fix(game): require Vesper before joining Mob Pit and retire the adventurer (#565) (by @patrickleet)

  [[tasks/mobpit-vesper-only]]


See full diff: [v5.13.3...v5.13.4](https://github.com/hops-ops/distributed/compare/v5.13.3...v5.13.4)
