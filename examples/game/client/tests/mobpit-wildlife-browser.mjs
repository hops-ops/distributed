import assert from 'node:assert/strict';
import { join } from 'node:path';
import test from 'node:test';
import { openPit, picture, startBrowserPit } from './helpers/webgpu-browser.mjs';

const screenshotDir = process.env.MOBPIT_WEBGPU_SCREENSHOTS;
// The renderer reports what it draws: [models, animals, drawn, triangles].
const drawn = () => Array.from(window.mobpit.renderer.faunaStats());

test('a habitat room has animals on its ground, and the grid has none', { timeout: 240_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await openPit(h, 'webgpu', 'Ranger', 'pit.0.0', { world: 'habitats', weather: 'clear', hour: '13' });
		await page.waitForFunction(() => window.mobpit.pit.arrival.snapshot()?.status === 'playable');
		await page.waitForFunction(() => {
			const [models, animals, shown, triangles] = window.mobpit.renderer.faunaStats();
			return window.mobpit.wildlife.animals().length >= 3 && models > 0 && shown > 0 && triangles > 0;
		}, undefined, { timeout: 120_000 });
		const species = new Set(await page.evaluate(() => window.mobpit.wildlife.animals().map((animal) => animal.key)));
		assert.ok(species.size >= 2, [...species].join());
		const before = await page.evaluate(drawn);
		assert.ok(before[3] >= before[2] * 100, before.join());
		// Feet on the renderer's floor, or wings above it.
		const heights = await page.evaluate(() => window.mobpit.wildlife.animals().filter((animal) => animal.drawn)
			.map(({ key, x, y, up }) => [key, up - window.mobpit.renderer.faunaGround(x, y)[0]]));
		for (const [key, height] of heights) assert.ok(height > -0.1 && height < 20, `${key} is ${height} m over the floor`);
		if (screenshotDir) await picture(page, { path: join(screenshotDir, 'wildlife.png') });
		assert.deepEqual(errors, []);

		const grid = await openPit(h, 'webgpu', 'Walker', 'pit.0.0', { world: 'grid' });
		await grid.page.waitForFunction(() => window.mobpit.pit.arrival.snapshot()?.status === 'playable');
		assert.equal(await grid.page.evaluate(() => window.mobpit.wildlife), undefined);
		assert.deepEqual(await grid.page.evaluate(drawn), [0, 0, 0, 0]);
		assert.deepEqual(grid.errors, []);
	} finally {
		await h.stop();
	}
});

test('a textured species is drawn in detail with its picture', { timeout: 240_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await openPit(h, 'webgpu', 'Ranger', 'pit.0.0', { world: 'habitats', weather: 'clear', hour: '13', wildlife: 'horse' });
		await page.waitForFunction(() => window.mobpit.pit.arrival.snapshot()?.status === 'playable' && window.mobpit.wildlife.animals().length > 0);
		assert.deepEqual(await page.evaluate(() => window.mobpit.wildlife.animals().map((animal) => animal.key)), ['horse', 'horse']);
		// The detailed level is for animals near the player. Stand the eye by a horse.
		await page.evaluate(() => {
			const life = window.mobpit.wildlife;
			const frame = life.frame.bind(life);
			life.frame = (view, room, conditions, dt, eye, observers) => {
				const [horse] = life.animals();
				return frame(view, room, conditions, dt, horse ? { id: 'eye', x: horse.x + 1, y: horse.y } : eye, observers);
			};
		});
		// Its near mesh has 40 940 triangles. The renderer refuses one without its picture.
		await page.waitForFunction(() => window.mobpit.renderer.faunaStats()[3] >= 40_000, undefined, { timeout: 120_000 });
		if (screenshotDir) await picture(page, { path: join(screenshotDir, 'wildlife-textured.png') });
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});
