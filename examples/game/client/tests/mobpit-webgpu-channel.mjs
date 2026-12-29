/** Opt-in long route through dense seabed cover. Drive the real room client
 * with W and camera steering. Never teleport, override time or fake a socket.
 * Hardware timings are observations. Route continuity is an assertion. */
import assert from 'node:assert/strict';
import test from 'node:test';
import { PIT_WORLD } from '../src/generated/mobpit/constants.ts';
import { openPit, startBrowserPit } from './helpers/webgpu-browser.mjs';

const trips = Number(process.env.MOBPIT_CHANNEL_TRIPS ?? 3);
assert.ok(Number.isSafeInteger(trips) && trips > 0, 'MOBPIT_CHANNEL_TRIPS must be a positive integer');

test('a skiff can row repeated round trips through the open channel', { timeout: 100_000 * trips }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await openPit(h, 'webgpu', 'Channel', 'pit.6.8', {
			world: 'habitats', weather: 'clear', hour: '15.39',
			toward: 'north', sea: 'windsea', clouds: 'cloudStreets'
		}, p => p.setViewportSize({ width: 1440, height: 810 }));
		// The world can advertise the boat under the arrival screen, while
		// the client is still sending idle input to the server.
		await page.waitForFunction(() => window.mobpit.pit.arrival.snapshot()?.status === 'playable'
			&& window.mobpit.feel().world?.action?.includes('Board skiff'));
		await page.keyboard.press('KeyF', { delay: 100 });
		await page.waitForFunction(() => window.mobpit.renderer.skiffStats().length === 15
			&& window.mobpit.feel().world?.mode === 3);
		await page.waitForTimeout(1100);
		const row = () => page.evaluate(async ({ half, trips }) => {
			const g = window.mobpit;
			const wasm = await (await import('/mobpit-renderer/mobpit_renderer.js')).default();
			const mib = () => +(wasm.memory.buffer.byteLength / 1048576).toFixed(2);
			const rooms = [];
			const turnMemoryMiB = [];
			const turnPlantRooms = [];
			const intervals = [];
			let direction = 1;
			let previous;
			let progress;
			let entered;
			let longestAfterGate = 0;
			let history = 0;
			let peakTriangles = 0;
			let minHp = Infinity;
			for (;;) {
				const now = await new Promise(requestAnimationFrame);
				const room = g.pit.room();
				const me = g.pit.me()?.fields;
				const pose = g.renderer.skiffStats();
				if (!me || me.hp <= 0 || (me.travel & 7) !== 3 || pose.length !== 15 || !pose.every(Number.isFinite))
					throw new Error('Lost player or skiff in ' + room);
				if (pose[3] < history || pose[5] >= 1e-5 || pose[6] >= 1e-7 || pose[13] < 0.99)
					throw new Error('Lost wake, rider alignment or hull clearance in ' + room);
				history = pose[3];
				minHp = Math.min(minHp, me.hp);
				peakTriangles = Math.max(peakTriangles, g.renderer.triangles());
				if (room !== rooms.at(-1)) {
					rooms.push(room);
					entered = progress = now;
				}
				if (previous !== undefined) {
					intervals.push(now - previous);
					if (rooms.length > 1 && now - entered < 1000)
						longestAfterGate = Math.max(longestAfterGate, now - previous);
				}
				previous = now;
				if (now - progress > 25_000 || rooms.length > 1 + trips * 4)
					throw new Error('Lost the channel at ' + JSON.stringify({ rooms, x: me.x, y: me.y }));
				// Wait for the authority to admit the boat and row well clear
				// of the door before turning back through the same rooms.
				const atEnd = direction > 0 ? room === 'pit.6.10' && me.y >= -3 : room === 'pit.6.8' && me.y <= 3;
				if (atEnd && g.client.predictor.active) {
					turnMemoryMiB.push(mib());
					turnPlantRooms.push(g.renderer.habitatRooms());
					if (turnMemoryMiB.length === trips * 2) break;
					direction *= -1;
					progress = now;
				}
				const along = direction > 0 ? Math.min(-2, me.y - half) : Math.max(2, me.y + half);
				g.setCamera(Math.atan2(along, me.x), 1.13, 10.8);
			}
			intervals.sort((a, b) => a - b);
			const quantile = q => +intervals[Math.floor((intervals.length - 1) * q)].toFixed(2);
			return {
				rooms, turnMemoryMiB, turnPlantRooms, minHp, peakTriangles, samples: intervals.length,
				medianMs: quantile(0.5), p95Ms: quantile(0.95), p99Ms: quantile(0.99),
				maxMs: quantile(1), gateMaxMs: +longestAfterGate.toFixed(2),
				over17_5ms: intervals.filter(t => t > 17.5).length
			};
		}, { half: PIT_WORLD.roomSize / 2, trips });
		await page.keyboard.down('KeyW');
		let result;
		try {
			result = await row();
		} finally {
			await page.keyboard.up('KeyW');
		}
		console.log('channel round trips', JSON.stringify(result));
		const outAndBack = ['pit.6.9', 'pit.6.10', 'pit.6.9', 'pit.6.8'];
		assert.deepEqual(result.rooms, ['pit.6.8', ...Array(trips).fill(outAndBack).flat()]);
		assert.equal(result.turnMemoryMiB.length, trips * 2);
		assert.ok(result.turnPlantRooms.every(n => n > 0), 'seabed cover missing after rowing into a new room');
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});
