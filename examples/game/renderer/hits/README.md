# Combat hit flipbooks

These sheets come from [TsubuNova](https://github.com/HarukiExplorer/tsubunova)
v5.1.0, MIT licensed. See `LICENSE`.

`atlas.webp` stacks two 8×8 sheets of 128 px premultiplied frames:

| Layer | Role | Source sheet |
| --- | --- | --- |
| 0 | Blade and heavy hits | Volcanic Blow |
| 1 | Parry and block | Cross Parry |

Each play window is cropped to the slash, then resized. Frames outside that
window are left empty. Volcanic Blow frames 24–29 keep the gold slash and
sparks; the preview dummy and the circular platform from the source sheet
are removed. The renderer plays that window as a camera-facing card, pulled
1.15 m toward the eye so a grunt or a brute does not hide it. The pull stops
on the hit side of a pillar or other room obstacle, so the card cannot jump
through the wall and draw on top of it. Depth testing still lets a closer
wall or body cover the card. A
classic strike drops about 34, so the heavy size is reserved for combo 3.
Blocks reuse the parry sheet for a shorter flash. Fire Dance, Neon Duel, Solar Flurry, Ash Plume and the
other flipbooks were dropped: they read as magic orbs, neon props, platforms
or preview dummies, and looked worse than the existing hit-stop. The
original archive is not committed.

Classic melee has no hit event. A card plays when a mob's replicated HP
drops and a nearby player still has a replicated swing or combo, or when a
kill event names that mob and the killer was in a melee chain. The kill
card waits one combat observation, because the server broadcasts the kill
before the gunfire or bash report. That report cancels the blade. A later
melee drop still gets its own card. Block and parry play from the
replicated defense byte. The play clock starts when the
card is presented, so a slow frame still shows the hit.

`?hits=0` turns the cards off so the older hit-stop can be compared.
