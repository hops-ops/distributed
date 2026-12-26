# Mob Pit firearms

## Source

This is a source port of the author's FPS work from PatrickLeet/Meridian
at `08014995`, made for this MIT-licensed project at the author's request.
The port covers the firearm simulation, tuning tables, handling, control
options, feedback and their tests. Meridian is a separate, private project.
This port grants no license to its other content.

The construction techniques, weapon-space dimensions and grips are adapted
from the original procedural field arms in Dungeon Crawler's FPS lab
(`07a9bfcf`, tools/arms_*.py and tools/hardsurface.py). See the
[MIT notice](../FPS-LAB-LICENSE.txt). The renderer generates the surfaces,
fittings and gloved arms at runtime. The sound engine synthesizes its own
waveforms. Building and running this feature requires no other checkout,
private exports, models, recordings, texture sets or DCC tools.
