# distributed_game_babylon

Babylon.js client renderer for [`distributed_game`](../distributed_game)
titles. The zone runtime and `@hops-ops/distributed/game` stay
renderer-agnostic; a game that wants Babylon depends on this package.

`@babylonjs/core` is a peer dependency (the demos pin `9.30.0`). The
package exports TypeScript source so Vite can bundle it with the game.

| Module | What it owns |
|---|---|
| `coords` | Game `(x, y, height)` ↔ Babylon `(x, height, y)` |
| `stage` | Engine, scene, lights, grid floor, orbit / first-person camera, frame loop |
| `labels` | HTML labels that follow meshes |
| `material` | Matte StandardMaterial and a floor ring |
| `lod` | Three-level instancing with a hysteresis band |
| `cull` | View-frustum sphere tests |

`createStage` takes an optional `lookStick` callback. Gamepad sampling
stays in the game (`examples/game/client/src/shared/input.ts`).

Use `stage.setView('first', { yaw, pitch })` to resume a first-person
view after replacing a renderer. The angles match `stage.aim()` in
radians, with yaw measured from +x and positive pitch looking up.
Omit the angles to face the current orbit direction.

For uneven terrain, `stage.follow(x, y, dtMs, feet, orbitHeight)` uses
the foot elevation for the first-person eye and eases the orbit target
toward an absolute elevation. Both elevations default to zero. In linked
Vite apps, add `@babylonjs/core` to `resolve.dedupe` so the stage and the
app share Babylon classes and shader registrations.

```ts
import { createStage, toWorld } from '@hops-ops/distributed-game-babylon';

const stage = createStage(canvas, { half: 20, background: '#120f14' });
stage.follow(0, 0, 16);
const at = toWorld(1, 2, 0.5);
```

```sh
cd distributed_game_babylon
npm ci
npm run quality   # tsc --noEmit and unit tests
```

Mob Pit's Babylon page is `examples/game/client` (`/mobpit/`). Room
layout, combat VFX and the HUD stay in that demo.
