### What's changed in v5.18.0

* chore(game): fire bowls of stone, iron and charcoal that come apart (#603) (by @patrickleet)

  * chore(game): fire bowls of stone, iron and charcoal that come apart

  The fires in the rooms were one mesh that nothing could break. Each is now a
  bowl of iron with logs in it on a pedestal of stone, on a step or two, as the
  other small buildings are. Pellets do not fell it, a demolition charge does, and
  the flames go where the logs go. They come last in the plan of a room, so that
  damage that was saved stays where it is. On a steep bank a building stands in
  the ground on one side rather than above it on the other. The fallback page draws
  the bowls as well.

  Logs in all fires are charcoal that cracked, black or grey with ash, and glow
  in the cracks.

  The content test asked two rooms one after the other whether they are frozen. On
  a busy machine the second one was already running on the new pack, which is as
  good. It takes the notices as they come and accepts either. A corner stone of a
  ramp needs 13 cm for its broken corners.

  Implements [[tasks/mobpit-materials]]

  Co-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>

  * chore(game): no stand-ins inside of buildings in the grid world

  The grid world drew a drum or a boulder for every plot, also where a
  house, a column or a fire bowl of pieces stands. The picture test found
  it: it compares rooms with few buildings now, with a lower limit, and
  asks for points in the world, not in the room.

  Refs [[tasks/mobpit-materials]]

  Co-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>

  * chore(game): coals without seams, and black in the simple page too

  The cracks in charcoal looked for the second closest lump in too few
  places, so that their glow jumped along straight lines.

  Refs [[tasks/mobpit-materials]]

  Co-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>

  ---------

  Co-authored-by: Claude Opus 5.6 <noreply@anthropic.com>

* feat(game): fly loops, rolls and inverted passes over Kestrel Sound (#611) (by @patrickleet)

  * feat(game): fly in local winds, recover from stalls and bring a damaged aircraft down at Kestrel

  Implements [[tasks/mobpit-flight-refinement]]

  * perf(game): build Kestrel pipelines together and reuse the terrain survey for the forest

  Implements [[tasks/mobpit-flight-refinement]]

  * feat(game): form aircraft sheet metal on WebGPU and fit twin turbine nacelles

  Implements [[tasks/mobpit-flight-refinement]]

  * feat(game): seat pilots through a guided climb with articulated hand and foot contacts

  Implements [[tasks/mobpit-flight-refinement]]

  * feat(game): put engine and flight condition on the physical instrument panel

  Implements [[tasks/mobpit-flight-refinement]]

  * feat(game): fly the western passage to Breakwater and Coppercross

  Implements [[tasks/mobpit-flight-refinement]]

  * perf(game): page canopy shadows on WebGPU and cull distant flight scenery

  Implements [[tasks/mobpit-flight-refinement]]

  * feat(game): loft the NX cowling and fit the cabin floors and running gear

  Implements [[tasks/mobpit-flight-refinement]]

  * feat(game): fly through mapped rain showers with gusts and swept cockpit glass

  Implements [[tasks/mobpit-flight-refinement]]

  * feat(game): trace the full rotor sweep and banked wing through the field

  Implements [[tasks/mobpit-flight-refinement]]

  * perf(game): pace WebGPU flight and cast distant shadows from the airfield and market

  Implements [[tasks/mobpit-flight-refinement]]

  * feat(game): light dusk flights from the cockpit to the runway and split WebGPU materials

  Implements [[tasks/mobpit-flight-refinement]]

  * fix(game): guide the pilot’s free hand outside the glazing and clear the boarding camera

  Implements [[tasks/mobpit-flight-refinement]]

  * fix(game): guide a stranded pilot through cooling and restart before taxiing clear

  Implements [[tasks/mobpit-flight-refinement]]

  * docs(game): add short flights and Coppercross arrivals to the Mob Pit play guide

  Implements [[tasks/mobpit-flight-refinement]]

  * feat(game): settle damaged landing gear and trace WebGPU impact effects from first contact

  Implements [[tasks/mobpit-flight-refinement]]

  * fix(game): let a powered helicopter lift off a roof and recover stalled aircraft from obstacles

  Implements [[tasks/mobpit-flight-refinement]]

  * fix(game): fade through rescue without sweeping the camera across the islands

  Implements [[tasks/mobpit-flight-refinement]]

  * fix(game): preserve the walk back to a parked aircraft from Coppercross arrivals

  Implements [[tasks/mobpit-flight-refinement]]

  * fix(game): guide Coppercross pilots back from arrivals to an available door

  Implements [[tasks/mobpit-flight-refinement]]

  * perf(game): prepare silent output while the airfield loads and unlock on a gesture

  Implements [[tasks/mobpit-flight-refinement]]

  * fix(game): retain the returning guest and separate flight cues on narrow screens

  Implements [[tasks/mobpit-flight-refinement]]

  * fix(game): show the boarding control only within reach of a free pilot door

  Implements [[tasks/mobpit-flight-refinement]]

  * fix(game): keep compact cockpit readouts off the moving map

  Implements [[tasks/mobpit-flight-refinement]]

  * feat(game): separate aircraft power, yaw and stick on controllers, keyboards and mouse

  Implements [[tasks/mobpit-aerobatics]]

  * feat(game): integrate NX 42 body rates and airspeed through rolls, loops and inverted flight

  Implements [[tasks/mobpit-aerobatics]]

  * feat(game): carry helicopter momentum through powered rolls and cyclic flips

  Implements [[tasks/mobpit-aerobatics]]

  * feat(game): follow the aircraft through vertical flight and keep pilot grips on the moving stick

  Implements [[tasks/mobpit-aerobatics]]

  * feat(game): reproject scene depth for speed-sensitive WebGPU flight motion blur

  Implements [[tasks/mobpit-aerobatics]]

  * fix(game): share the reduced motion event across gameplay and WebGPU

  Implements [[tasks/mobpit-aerobatics]]

  * feat(game): synthesize wind loading, slip and ground rush in the flight mixer

  Implements [[tasks/mobpit-aerobatics]]

  * feat(game): draw load-sensitive GPU vortices along the rolling plane’s wing paths

  Implements [[tasks/mobpit-aerobatics]]

  * feat(game): accelerate fast passes and recover into forward flight after helicopter rolls

  Implements [[tasks/mobpit-aerobatics]]

  * feat(game): check behind without leaving the cockpit and switch motion blur independently

  Implements [[tasks/mobpit-aerobatics]]

  * feat(game): teach powered maneuvers and show attitude through rolling and vertical flight

  Implements [[tasks/mobpit-aerobatics]]

  * test(game): observe flight through both poles, inversion, rear view and motion preferences

  Implements [[tasks/mobpit-aerobatics]]

  * docs(game): explain flight controls, inverted trim and recovery at Kestrel Sound

  Implements [[tasks/mobpit-aerobatics]]

  * fix(game): frame the helicopter tail and swept rotor throughout a flip

  Implements [[tasks/mobpit-aerobatics]]

  * fix(game): guide pilots to the spare when another flyer takes the runway plane

  Implements [[tasks/mobpit-aerobatics]]

  * fix(game): teach power starts and leveling the plane before loop speed

  Implements [[tasks/mobpit-aerobatics]]

  * test(game): cover simultaneous throttle, rudder, roll and pitch on a standard pad

  Implements [[tasks/mobpit-aerobatics]]

  * refactor(game): keep motion preference changes in the media listener

  Implements [[tasks/mobpit-aerobatics]]

  * test(game): require an observer to see the full loop in sequence

  Implements [[tasks/mobpit-aerobatics]]

  * test(game): mark the Coppercross terminal entrance above ground

  The tunnel work added a surface choice to parked players. Match the airfield on-foot fixture when testing the return from the market.

  Implements [[tasks/mobpit-flight-integration]]


See full diff: [v5.17.1...v5.18.0](https://github.com/hops-ops/distributed/compare/v5.17.1...v5.18.0)
