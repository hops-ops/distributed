/** Exercise the actual material menu against a resident smithy. Contrasting
 * synthetic packs make the foundation's framebuffer response measurable
 * independently of the original masonry texture. */
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import test from 'node:test';
import { PIT_WORLD } from '../src/generated/mobpit/constants.ts';
import { openPit, picture, startBrowserPit } from './helpers/webgpu-browser.mjs';

// Each wait has a limit of its own. All of them together take five times as long on a busy machine.
const timeout = 180_000;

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
	// The arrival is over when the camera has shown the player.
	await page.waitForFunction(() => window.mobpit.pit.arrival.snapshot()?.status === 'playable');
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
	return picture(page, {
		clip: { x: Math.round(center[0] - 65), y: Math.round(center[1] - 29), width: 130, height: 58 }
	});
}

async function redToBlue(page, first, second) {
	return page.evaluate(async ([a, b]) => {
		// Send one string per PNG. Serializing each byte as a separate
		// Playwright value can cost more than the remount under test.
		const decode = async png => {
			const bytes = Uint8Array.from(atob(png), c => c.charCodeAt(0));
			const image = await createImageBitmap(new Blob([bytes], { type: 'image/png' }));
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
	}, [first.toString('base64'), second.toString('base64')]);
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

test('a streamed smithy updates its tagged masonry when finishes change and a concept is restored', { timeout }, async () => {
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

/** Strongly contrasted input textiles exercise actual source sampling rather
 * than replacing texture URLs. Score pixels through the real material pass. */
async function cloth(page, warm) {
	const data = await page.evaluate(warm => {
		const canvas = document.createElement('canvas');
		canvas.width = 128;
		canvas.height = 104;
		const ctx = canvas.getContext('2d');
		for (let y = 0; y < canvas.height; y += 4) {
			for (let x = 0; x < canvas.width; x += 4) {
				const weave = 161 + ((x * 13 + y * 5) % 59);
				ctx.fillStyle = warm ? 'rgb(' + weave + ',65,36)' : 'rgb(36,85,' + weave + ')';
				ctx.fillRect(x, y, 4, 4);
			}
		}
		return canvas.toDataURL(warm ? 'image/png' : 'image/jpeg', .94).split(',')[1];
	}, warm);
	return { name: warm ? 'rust.png' : 'indigo.jpg', mimeType: warm ? 'image/png' : 'image/jpeg', buffer: Buffer.from(data, 'base64') };
}

async function groundShot(page) {
	await page.waitForFunction(() => window.mobpit.feel().world?.epoch > 0 && window.mobpit.renderer.habitatRooms() > 0);
	await page.evaluate(async roomSize => {
		document.activeElement?.blur();
		const g = window.mobpit;
		const [rx, ry] = g.pit.room().split('.').slice(1).map(Number);
		const { x, y, z } = g.pit.me().fields;
		g.setCamera(-1.1, 0.57, 13);
		g.renderer.setReducedMotion(true);
		// Align the reference and remounted views on the same patch of
		// soil regardless of when the actor's first position arrived.
		g.renderer.setFollow(rx * roomSize + x, z + 1.2, ry * roomSize + y, 2000);
		for (let i = 0; i < 10; i++) await new Promise(requestAnimationFrame);
	}, PIT_WORLD.roomSize);
	const { width, height } = page.viewportSize();
	return picture(page, { clip: { x: Math.floor(width / 2) - 117, y: Math.floor(height / 2) - 76, width: 234, height: 152 } });
}

test('one local image changes a region, recovers on remount and restores the previous materials', { timeout }, async () => {
	const harness = await startBrowserPit();
	try {
		const { page, errors } = await openPit(harness, 'webgpu', 'RegionalArtist', 'pit.-18.10', {
			world: 'habitats', controls: '1', weather: 'clear', hour: '14', season: 'summer'
		});
		await page.waitForFunction(() => window.mobpit.renderer.habitatRooms() > 0);
		await openLand(page);
		const details = panel(page).locator('details.region');
		await details.locator('summary').click();
		const input = details.locator('[name=region]');
		const compare = details.locator('.region-compare');
		const before = await groundShot(page);
		async function importImage(warm) {
			const file = await cloth(page, warm);
			await input.setInputFiles(file);
			await page.waitForFunction(name => document.querySelector('.region .concept-filename')?.textContent === name, file.name);
		}
		await importImage(true);
		assert.equal(await details.locator('.region-samples button').count(), 5);
		await details.getByRole('button', { name: 'Show timber sample' }).click();
		assert.match(await details.locator('canvas').getAttribute('aria-label'), /^Timber/);
		const hot = await groundShot(page);
		await importImage(false);
		const cool = await groundShot(page);
		const delta = await redToBlue(page, hot, cool);
		console.error('Regional material response', delta);
		assert.ok(delta.mean > 25 && delta.fraction > 0.14, JSON.stringify(delta));
		await compare.click();
		const original = await groundShot(page);
		assert.ok(Math.abs((await redToBlue(page, before, original)).mean) < 16);
		await compare.click();
		const status = details.locator('.region-status');
		await input.setInputFiles({ name: 'missing.png', mimeType: 'image/png', buffer: Buffer.from([1, 2]) });
		await page.waitForFunction(() => document.querySelector('.region-status').value.includes('PNG'));
		assert.match(await status.textContent(), /JPEG/);
		assert.ok(await page.evaluate(() => {
			try { window.mobpit.renderer.setRegion(new Uint8Array(24), 1); } catch { return true; }
			return false;
		}));
		const kept = await groundShot(page);
		assert.ok(Math.abs((await redToBlue(page, cool, kept)).mean) < 16);
		await page.evaluate(() => window.mobpit.remountRenderer());
		await page.waitForFunction(() => window.mobpit.renderer.habitatRooms() > 0);
		assert.ok((await redToBlue(page, hot, await groundShot(page))).mean > 25);
		await details.locator('[name=region-strength]').fill('0');
		assert.ok(Math.abs((await redToBlue(page, before, await groundShot(page))).mean) < 16);
		await details.locator('.region-clear').click();
		assert.equal(await details.locator('.region-studio').isVisible(), false);
		assert.equal(await input.inputValue(), '');
		assert.deepEqual(errors, []);
	} finally {
		await harness.stop();
	}
});
