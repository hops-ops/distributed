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

/** Two of a species alone in a room, one of them drawn in detail. `near` and
 * `far` are the triangles of its two levels. */
async function closeUp(species, near, far, shot) {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await openPit(h, 'webgpu', 'Ranger', 'pit.0.0', { world: 'habitats', weather: 'clear', hour: '13', wildlife: species });
		await page.waitForFunction(() => window.mobpit.pit.arrival.snapshot()?.status === 'playable' && window.mobpit.wildlife.animals().length > 0);
		assert.deepEqual(await page.evaluate(() => window.mobpit.wildlife.animals().map((animal) => animal.key)), [species, species]);
		// The detailed level is for animals near the player. Stand the eye by one.
		await page.evaluate(() => {
			const life = window.mobpit.wildlife;
			const frame = life.frame.bind(life);
			life.frame = (view, room, conditions, dt, eye, observers) => {
				const [animal] = life.animals();
				return frame(view, room, conditions, dt, animal ? { id: 'eye', x: animal.x + 1, y: animal.y } : eye, observers);
			};
		});
		// What is drawn is one or both of them in detail and the rest far, to the
		// triangle. A near mesh that lost its strands would not add up.
		await page.waitForFunction(([near, far]) => {
			const [, , shown, triangles] = window.mobpit.renderer.faunaStats();
			return [1, 2].some((fine) => fine <= shown && triangles === fine * near + (shown - fine) * far);
		}, [near, far], { timeout: 120_000 });
		if (screenshotDir) await picture(page, { path: join(screenshotDir, shot) });
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
}

// The renderer refuses a near mesh without its picture.
test('a textured species is drawn in detail with its picture', { timeout: 240_000 }, () => closeUp('horse', 40_940, 2_248, 'wildlife-textured.png'));

// Its near mesh has 35 184 triangles and 11 540 strands, and uvs into the
// tiles of a fleece. The renderer refuses one whose tiles it does not have.
test('a plain mammal is drawn in detail with strands and a tiled coat', { timeout: 240_000 }, () => closeUp('sheep', 35_184 + 11_540, 1_700, 'wildlife-fleece.png'));
