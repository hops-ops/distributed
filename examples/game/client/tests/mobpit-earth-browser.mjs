/** Two independent clients join a fresh celld room. Exercise the command,
 * transient effect, persistent replica and both Wasm prediction surfaces. */
import assert from 'node:assert/strict';
import test from 'node:test';
import { openPit, startBrowserPit } from './helpers/webgpu-browser.mjs';

async function join(h, name) {
	const tab = await openPit(h, 'webgpu', name, 'pit.4.0',
		{ world: 'habitats', season: 'summer', weather: 'fair', hour: '15', grass: 'lush' });
	const { page } = tab;
	await page.waitForFunction(() => window.mobpit.pit.arrival.snapshot()?.status === 'playable'
		&& window.mobpit.renderer.grassStats()[4] > 0);
	await page.evaluate(() => {
		const { renderer, client, pit } = window.mobpit;
		const { seed, roomX, roomY } = pit.hello();
		const shots = [];
		pit.on('blast', b => shots.push(b));
		window.earth = {
			shots,
			ground: () => pit.pures.floorPatch({ seed, roomX, roomY, x: -0.5, y: 4.5, radius: 0, rings: 1, segments: 4 })[0],
			report: () => Array.from(client.render().find(row => !row.stale && row.kind === 4 && row.zoneId === pit.room())?.fields.earth ?? [])
		};
		// Face west from the first spawn, across five metres of open meadow.
		renderer.setCamera(0, 0.83, 8);
	});
	return tab;
}

test('a charge recuts the meadow once and a late arrival sees the same ground', { timeout: 120_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const first = await join(h, 'Dig');
		const { page } = first;
		const before = await page.evaluate(() => window.earth.ground());
		assert.deepEqual(await page.evaluate(() => window.earth.report()), []);
		await page.keyboard.down('KeyZ');
		try {
			await page.waitForFunction(z => window.earth.shots.length > 0 && window.earth.ground() < z - 1, before);
			// An auto-repeat keydown must not trigger another blast after cooldown.
			await page.waitForTimeout(650);
			await page.keyboard.down('KeyZ');
			await page.waitForTimeout(450);
		} finally {
			await page.keyboard.up('KeyZ');
		}
		const { shots, ground, report } = await page.evaluate(() => ({
			shots: window.earth.shots, ground: window.earth.ground(), report: window.earth.report()
		}));
		assert.equal(shots.length, 1);
		assert.ok(Math.hypot(shots[0].x + 0.5, shots[0].y - 4.5) < 0.12);
		assert.ok(report.length > 0 && report.length < 256);
		const late = await join(h, 'Survey');
		await late.page.waitForFunction(z => window.earth.ground() === z, ground);
		assert.deepEqual(await late.page.evaluate(() => window.earth.report()), report);
		assert.deepEqual(await late.page.evaluate(() => window.earth.shots), []);
		assert.deepEqual([...first.errors, ...late.errors], []);
	} finally {
		await h.stop();
	}
});
