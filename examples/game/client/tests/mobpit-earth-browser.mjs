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
			chartDepth: () => {
				const tile = JSON.parse(renderer.chartSurvey()).find(t => t.x === roomX && t.y === roomY);
				const { minX, minY, cell, nx } = pit.pures.terrain({ seed, x: roomX, y: roomY });
				const index = ((4.5 - minY) / cell) * nx + (-0.5 - minX) / cell;
				return Math.abs(tile.earth.find(([k]) => k === index)[1]);
			},
			ground: () => pit.pures.floorPatch({ seed, roomX, roomY, x: -0.5, y: 4.5, radius: 0, rings: 1, segments: 4 })[0],
			report: () => Array.from(client.render().find(row => !row.stale && row.kind === 4 && row.zoneId === pit.room())?.fields.earth ?? [])
		};
		// Face west from the first spawn, across five metres of forest road.
		renderer.setCamera(0, 0.83, 8);
	});
	return tab;
}

test('orbit and first-person charges cut the same road for both players', { timeout: 120_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const first = await join(h, 'Dig');
		const { page } = first;
		const before = await page.evaluate(() => window.earth.ground());
		assert.deepEqual(await page.evaluate(() => window.earth.report()), []);
		// Weather, chart and editor shortcuts must never fire the weapon.
		await page.keyboard.press('KeyT');
		await page.keyboard.press('Control+KeyZ');
		await page.keyboard.press('KeyM');
		await page.waitForSelector('.pit-rooms.chart-open');
		await page.keyboard.press('KeyZ');
		await page.keyboard.press('KeyM');
		await page.waitForSelector('.pit-rooms.chart-open', { state: 'detached' });
		await page.waitForTimeout(650);
		assert.deepEqual(await page.evaluate(() => window.earth.shots), []);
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
		const lost = await page.evaluate(() => window.earth.chartDepth());
		assert.ok(Math.abs(before - ground - lost) < 1e-4);
		assert.ok(Math.hypot(shots[0].x + 0.5, shots[0].y - 4.5) < 0.12);
		assert.ok(report.length > 0 && report.length < 256);
		const late = await join(h, 'Survey');
		await late.page.waitForFunction(z => window.earth.ground() === z, ground);
		assert.deepEqual(await late.page.evaluate(() => window.earth.report()), report);
		assert.deepEqual(await late.page.evaluate(() => window.earth.shots), []);
		assert.equal(await late.page.evaluate(() => window.earth.chartDepth()), lost);
		// Aim down at the player's feet using the controller. Leave D-pad Up held
		// for longer than cooldown and check the live observer also updates.
		await late.page.bringToFront();
		await late.page.keyboard.press('KeyV');
		await late.page.waitForFunction(() => window.mobpit.renderer.view() === 'first');
		const source = await late.page.evaluate(async () => {
			const { renderer, pit } = window.mobpit;
			renderer.look(0, 1.15 / 0.0025);
			const { x, y } = pit.me().fields;
			const pad = { id: 'test', index: 0, mapping: 'standard', connected: true,
				axes: [0, 0, 0, 0], buttons: Array.from({ length: 17 }, () => ({ pressed: false, value: 0 })) };
			Object.defineProperty(navigator, 'getGamepads', { value: () => [pad], configurable: true });
			// Let the game see the neutral state first. Connecting a pad
			// with a button held must never fire an impact charge.
			await new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done)));
			pad.buttons[12] = { pressed: true, value: 1 };
			return { x, y };
		});
		await late.page.waitForFunction(n => window.earth.shots.length && window.earth.report().length > n, report.length);
		const update = await late.page.evaluate(() => window.earth.report());
		await page.waitForFunction(n => window.earth.shots.length > 1 && window.earth.report().length === n, update.length);
		assert.deepEqual(await page.evaluate(() => window.earth.report()), update);
		await late.page.waitForTimeout(650);
		const live = await late.page.evaluate(() => window.earth.shots);
		assert.equal(live.length, 1);
		assert.ok(Math.hypot(live[0].x - source.x, live[0].y - source.y) < 1.45);
		assert.deepEqual(await page.evaluate(() => window.earth.shots.slice(1)), live);
		assert.deepEqual([...first.errors, ...late.errors], []);
	} finally {
		await h.stop();
	}
});
