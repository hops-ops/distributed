/** Exercise the actual material menu against a resident smithy. Contrasting
 * synthetic packs make the foundation's framebuffer response measurable
 * independently of the original masonry texture. */
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import test from 'node:test';
import { openPit, startBrowserPit } from './helpers/webgpu-browser.mjs';

const panel = page => page.locator('#habitat-controls');
const finish = page => panel(page).locator('[name=finish]');

function flatPack(side, color) {
	const count = side * side;
	const pack = Buffer.alloc(12 * count);
	for (let i = 0; i < count; i++) {
		pack.set([...color, 128], 4 * i);
		pack.set([128, 128, 255, 255], 4 * (count + i));
		pack.set([255, 190, 0, 255], 4 * (count * 2 + i));
	}
	return pack;
}

async function openLand(page) {
	if (!(await panel(page).isVisible())) await page.keyboard.press('KeyB');
	await panel(page).getByRole('tab', { name: 'Land' }).click();
	await page.waitForFunction(() => !document.querySelector('#habitat-controls [name=finish]')?.disabled);
}

async function choose(page, id) {
	await openLand(page);
	await finish(page).selectOption(id);
	await page.waitForFunction(id => document.querySelector('#habitat-controls [name=finish]')?.dataset.applied === id, id);
}

// The camera follows the static workshop for this measurement. The actual
// resident meshes, animation, menu requests and material uploads run normally.
async function frameWorkshop(page) {
	await page.evaluate(() => {
		const game = window.mobpit;
		const view = game.renderer;
		const [x, y] = game.pit.room().split('.').slice(1).map(Number);
		const info = JSON.parse(view.worldInfo());
		const [sx, sy] = info.smithy;
		const { x: px, y: py, z: ground } = game.pit.me().fields;
		const world = [x * 40 + sx, y * 40 + sy];
		const follow = view.setFollow.bind(view);
		view.setFollow = (_x, _up, _y, dt) => follow(world[0], ground + 0.8, world[1], dt);
		follow(world[0], ground + 0.8, world[1], 2000);
		const bearing = Math.atan2(py - sy, px - sx) + Math.PI / 2;
		view.setCamera(bearing, 1.04, 5.8);
		view.setReducedMotion(true);
		window.workshopSample = [world[0], ground + 0.05, world[1]];
	});
}

async function capture(page) {
	if (await panel(page).isVisible()) await page.keyboard.press('Escape');
	await page.evaluate(async () => {
		document.activeElement?.blur();
		for (let i = 0; i < 12; i++) await new Promise(requestAnimationFrame);
	});
	const center = await page.evaluate(() => [...window.mobpit.renderer.project(...window.workshopSample)]);
	assert.equal(center.length, 2);
	return page.screenshot({
		clip: { x: Math.round(center[0] - 65), y: Math.round(center[1] - 29), width: 130, height: 58 }
	});
}

async function redToBlue(page, first, second) {
	return page.evaluate(async ([a, b]) => {
		const decode = async bytes => {
			const image = await createImageBitmap(new Blob([Uint8Array.from(bytes)], { type: 'image/png' }));
			try {
				const canvas = new OffscreenCanvas(image.width, image.height);
				const context = canvas.getContext('2d');
				context.drawImage(image, 0, 0);
				return context.getImageData(0, 0, canvas.width, canvas.height).data;
			} finally {
				image.close();
			}
		};
		const [red, blue] = await Promise.all([decode(a), decode(b)]);
		let changed = 0;
		let total = 0;
		for (let i = 0; i < red.length; i += 4) {
			const delta = (red[i] - red[i + 2]) - (blue[i] - blue[i + 2]);
			changed += Number(delta > 70);
			total += delta;
		}
		return { fraction: changed / (red.length / 4), mean: total / (red.length / 4) };
	}, [[...first], [...second]]);
}

async function referenceImage(page) {
	const png = await page.evaluate(() => {
		const canvas = document.createElement('canvas');
		canvas.width = 180;
		canvas.height = 144;
		const c = canvas.getContext('2d');
		c.fillStyle = '#b6c7ce';
		c.fillRect(0, 0, 180, 144);
		c.fillStyle = '#b5a382';
		c.fillRect(35, 56, 112, 80);
		c.fillStyle = '#65513a';
		c.beginPath();
		c.moveTo(32, 56); c.lineTo(91, 17); c.lineTo(150, 56);
		c.closePath(); c.fill();
		c.fillStyle = '#334559';
		for (const x of [45, 78, 111]) c.fillRect(x, 73, 16, 29);
		return canvas.toDataURL('image/png').split(',')[1];
	});
	return { name: 'facade.png', mimeType: 'image/png', buffer: Buffer.from(png, 'base64') };
}

test('a streamed smithy updates its tagged masonry when finishes change and a concept is restored', { timeout: 120_000 }, async () => {
	const catalog = JSON.parse(await readFile(new URL('../public/mobpit-renderer/materials/manifest.json', import.meta.url)));
	const harness = await startBrowserPit();
	try {
		const { page, errors } = await openPit(harness, 'webgpu', 'MaterialSurvey', 'pit.4.-17', {
			world: 'habitats', controls: '1', find: 'smithy', weather: 'clear', hour: '14', flashes: '0', fire: 'off'
		});
		await page.waitForFunction(() => {
			const game = window.mobpit;
			return game.renderer.habitatRooms() > 0 && game.feel().world?.smithy && game.feel().world?.stage === 0;
		});
		for (const [tag, color] of [['slate', [230, 30, 30]], ['marble', [30, 30, 230]]]) {
			const entry = catalog.materials.find(m => m.id === tag);
			assert.ok(entry);
			await page.route('**/mobpit-renderer/materials/' + entry.file, route => route.fulfill({
				contentType: 'application/octet-stream',
				body: flatPack(catalog.size, color)
			}));
		}
		await frameWorkshop(page);
		const regional = await capture(page);
		await choose(page, 'slate');
		const red = await capture(page);
		await choose(page, 'marble');
		const blue = await capture(page);
		const changed = await redToBlue(page, red, blue);
		assert.ok(changed.fraction > 0.08 && changed.mean > 10,
			'resident foundation responds to the selected pack: ' + JSON.stringify(changed));

		// Concept mode uses the regional appearance on workshop geometry,
		// while restoring the original selection brings its blue finish back.
		await openLand(page);
		await panel(page).locator('details.concept summary').click();
		await panel(page).locator('[name=concept]').setInputFiles(await referenceImage(page));
		await page.waitForFunction(() => document.querySelector('#habitat-controls [name=finish]')?.dataset.applied === 'concept');
		const concept = await capture(page);
		const concepts = await redToBlue(page, concept, blue);
		assert.ok(concepts.fraction > 0.04, 'concept restores regional workshop stone: ' + JSON.stringify(concepts));
		await openLand(page);
		await panel(page).locator('.concept-remove').click();
		await page.waitForFunction(() => document.querySelector('#habitat-controls [name=finish]')?.dataset.applied === 'marble');
		const restored = await capture(page);
		assert.ok((await redToBlue(page, red, restored)).fraction > 0.08);
		await choose(page, 'auto');
		const reset = await capture(page);
		const resetDifference = await redToBlue(page, regional, reset);
		assert.ok(Math.abs(resetDifference.mean) < 20, 'regional workshop appearance restored: ' + JSON.stringify(resetDifference));
		assert.deepEqual(errors, []);
	} finally {
		await harness.stop();
	}
});
