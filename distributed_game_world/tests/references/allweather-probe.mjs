// Run with a local checkout of the original MIT-licensed AllWeatherJS:
// node distributed_game_world/tests/references/allweather-probe.mjs /path/to/AllWeatherJS
// This probes only renderer-free upstream modules. No dependencies or model
// assets are copied into the Rust tree. The printed values back native tests
// in weather/{channel,directed,vortex,precipitation,runoff,clouds}.rs.
import { pathToFileURL } from 'node:url';
import { resolve } from 'node:path';

const root = process.argv[2];
if (!root) throw new Error('Pass the path to a checkout of AllWeatherJS');
const from = async (path) => import(pathToFileURL(resolve(root, path)).href);
const { buildChannel, buildStrike } = await from('src/weather/channel.js');
const { createStrikeTimeline } = await from('src/weather/strikes.js');
const { createVortex, column, windAt, debrisAt } = await from('src/weather/vortex.js');
const { createPrecipitationField } = await from('src/precipitation-core.js');
const { createLeafRunoff } = await from('src/runoff.js');
const { coverageMap } = await from('src/weather/coverage.js');
const { columnAt, rainSource } = await from('src/weather/column.js');
const { makeCloudNoise } = await from('src/clouds/noise.js');

const atmospheric = buildChannel({ id: 36, x: -145.25, y: 524, z: 82.75 }, 77, 14.5);
const geometry = { start: { x: -40, y: 340, z: -300 }, end: { x: 5, y: 2, z: -90 }, seed: 4, ground: true };
const direct = buildStrike(geometry);
const timeline = createStrikeTimeline({ strikes: [{ ...geometry, time: 1 }], lightPoints: 4 });
const vortex = createVortex({
  seed: 3, lean: { x: -90, z: -30 },
  path: [{ time: 0, x: 150, z: -600 }, { time: 5, x: 90, z: -520 }, { time: 12, x: 20, z: -470 }],
  life: [{ time: 0, wind: 26, radius: 30 }, { time: 5, wind: 64, radius: 34 }, { time: 12, wind: 84, radius: 44 }],
});
const now = vortex.at(7.3);

const precip = createPrecipitationField({ seed: -41, quality: 'low' });
const mixed = { rain: .84, snow: .65, wetness: 1, wind: .7, windX: 3, windZ: -2 };
for (let i = 0; i < 80; i++) precip.update({ x: i / 12, y: 1.65, z: -i / 9 }, { ...mixed, time: i / 60 });

function blade(options) {
  return {
    x: 0, y: .4, z: 0, tilt: 0, skew: 0, ...options,
    surface(u, v, out) {
      const length = (v - .5) * .16;
      out.x = this.x + (u - .5) * .08 + this.skew * length;
      out.y = this.y - this.tilt * length;
      out.z = this.z + length;
    },
  };
}
const runoff = createLeafRunoff({ leaves: [blade({ tilt: .4 }), blade({ y: .22, z: .08 })], seed: -42 });
for (let i = 0; i < 100; i++) runoff.update({ rain: 1, windX: 2, windZ: -1, leafWater: .9 }, .05);

const map = coverageMap();
const noise = makeCloudNoise(8);
console.log(JSON.stringify({
  atmospheric: { segments: atmospheric.length, counts: [0, 1, 2, 3].map(level => atmospheric.filter(s => s.level === level).length), sample12: atmospheric[12], sample500: atmospheric[500] },
  directed: { length: direct.length, paths: direct.paths.map(p => [p.level, p.points.length]), trunk17: direct.paths[0].points[17], branch10: direct.paths[1].points[10], time17: direct.paths[0].times[17], cooling17: direct.paths[0].cooling[17], light: timeline.sample(1.15, 0) },
  vortex: { state: now, column: column(now, 60), wind: windAt(now, 80, 10, -500), debris: debrisAt(vortex, 12, 11, vortex.at(11)) },
  precipitation: { stats: precip.stats, rain0: precip.rain.slots[0], snow0: precip.snow.slots[0], impact0: precip.impacts[0] },
  runoff: { stats: runoff.stats, drop0: runoff.drops[0] },
  clouds: { coverageFirst16: Array.from(map.data.slice(0, 16)), column: columnAt(map, 723, 307, -521), source: rainSource(map, 83, -231, { x: 13, y: 17, z: -6 }, 3, -2), noiseFirst24: Array.from(noise.slice(0, 24)), noiseLast24: Array.from(noise.slice(-24)) },
}, null, 2));
