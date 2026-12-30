import assert from 'node:assert/strict';
import test from 'node:test';
import { PIT_WORLD } from '../src/generated/mobpit/constants.ts';
import { compactAdapter, picture, startBrowserPit } from './helpers/webgpu-browser.mjs';
import { enter, market, walk } from './helpers/coppercross.mjs';

test('a loose stone in the grid follows its joint in both directions', { timeout: 90_000 }, async () => {
	const h = await startBrowserPit();
	try {
		// Keep the camera and clock fixed while supplying two poses of the
		// same stone. An invisible batch still contributes to the draw count.
		const page = await h.browser.newPage({ viewport: { width: 600, height: 400 } });
		await page.route(h.url + '/', route => route.fulfill({
			contentType: 'text/html', body: '<canvas style="width:600px;height:400px"></canvas>'
		}));
		await page.goto(h.url);
		const moved = await page.evaluate(async ({ defaultSeed, roomSize }) => {
			const glue = await import('/mobpit-renderer/mobpit_renderer.js');
			await glue.default();
			const r = await glue.PitRenderer.mount(document.querySelector('canvas'), false);
			const rx = 2, ry = -2;
			r.setCamera(-Math.PI / 2, 0.65, 6);
			r.setFocus(defaultSeed, rx, ry);
			r.setFollow(rx * roomSize, 1, ry * roomSize, 2000);
			for (let i = 0; i < 3; i++) r.render(0);
			const capture = async x => {
				// A complete first seat is just its little-endian index.
				const loose = [{ id: 1, still: false, pieces: [0, 0], at: [x, 0, 1], turn: [0, 0, 0, 1] }];
				r.observePieces(JSON.stringify([{ rx, ry, damage: [], loose }]));
				r.render(0);
				return r.readback();
			};
			const left = await capture(-1);
			const right = await capture(1);
			const back = await capture(-1);
			return left.reduce((n, v, i) => n + Number(v === back[i] && Math.abs(v - right[i]) > 10), 0);
		}, PIT_WORLD);
		assert.ok(moved > 100, `expected the stone to move and return, saw ${moved} changed channels`);
	} finally {
		await h.stop();
	}
});

function damage() {
	const { client, pit } = window.mobpit;
	const room = client.render().find(e => e.kind === 4 && e.zoneId === pit.room());
	const bytes = room?.fields.city_damage;
	return bytes?.some(v => v !== 0) ? Array.from(bytes) : undefined;
}

test('Coppercross shares a new entrance, upstairs route and collapse with a late arrival', { timeout: 120_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await enter(h, 'Builder');

		// Walk into the stone bay west of the compass, well clear of the door.
		await walk(page, 8.75, 2, 0);
		await page.evaluate(() => window.mobpit.renderer.setCamera(-Math.PI / 2, 1.42, 4.6));
		await page.keyboard.down('KeyW');
		try {
			await page.waitForFunction(() => {
				const p = window.mobpit.pit.me().fields;
				return p.y > 4.51 && p.y < 4.69 && Math.abs(p.vy) < 0.01;
			});
			await page.keyboard.press('KeyR');
			await page.waitForFunction(damage);
			assert.ok(await page.evaluate(() => window.mobpit.pit.me().fields.y < 5));
			await page.keyboard.down('Space');
			await page.waitForFunction(() => window.mobpit.pit.me().fields.y > 6.6);
		} finally {
			await page.keyboard.up('Space');
			await page.keyboard.up('KeyW');
		}

		// Ascend the short west flight, cross the open gallery and climb
		// the taller east flight in the opposite direction.
		await walk(page, 8.75, 8, 0);
		const map = page.locator('.pit-rooms canvas').first();
		const floor = label => page.waitForFunction(name =>
			document.querySelector('.pit-rooms canvas')?.dataset.floor === name, `Guild Hall · ${label}`);
		await floor('Ground');
		await walk(page, 6.45, 8, 0);
		await walk(page, 6.45, 15.42, 2.52);
		await floor('Gallery');
		await walk(page, 15.71, 15.42, 2.52);
		await walk(page, 15.71, 8.86, 5.64);
		await walk(page, 11, 8.86, 5.64);
		await floor('Floor I');
		await page.keyboard.press('KeyM');
		await page.locator('.pit-rooms.chart-open').waitFor();
		const entrance = page.getByRole('link', { name: 'Return to entrance' });
		const exit = new URL(await entrance.getAttribute('href'));
		assert.equal(exit.searchParams.get('zone'), 'pit.0.0');
		assert.equal(exit.searchParams.get('name'), new URL(page.url()).searchParams.get('name'));
		const way = page.getByRole('button', { name: /Coppercross.*Track/ });
		await way.click();
		assert.equal(await page.locator('.chart-market').getAttribute('aria-pressed'), 'true');
		assert.equal(await map.getAttribute('data-floor'), null);
		await page.keyboard.press('Escape');
		await floor('Floor I');
		assert.equal(await page.evaluate(() => window.mobpit.pit.room()), market);
		assert.ok(await page.evaluate(() => window.mobpit.client.predictor.active));
		// A newly admitted player must see and walk through the same bay
		// without firing or swinging, even while the builder is upstairs.
		const visitor = await enter(h, 'Visitor');
		const opening = await page.evaluate(damage);
		assert.ok(opening);
		await visitor.page.waitForFunction(damage);
		assert.deepEqual(await visitor.page.evaluate(damage), opening);
		await walk(visitor.page, 8.75, 2, 0);
		await walk(visitor.page, 8.75, 8, 0);
		// Break the first ceiling from below. The builder must fall, lose
		// the upstairs map and agree with both the server and the visitor.
		await visitor.page.keyboard.press('KeyV');
		await visitor.page.waitForFunction(() => window.mobpit.renderer.view() === 'first');
		await visitor.page.evaluate(() => window.mobpit.renderer.look(0, -512));
		for (let shot = 0; shot < 3; shot++) {
			if (shot) await visitor.page.waitForTimeout(700); // beyond the weapon cooldown
			await visitor.page.keyboard.press('KeyR');
		}
		await page.waitForFunction(() => {
			const { pit, client } = window.mobpit;
			return [pit.me()?.fields, client.predictor?.authoritative()].every(p =>
				p && p.z < 0.04 && p.hp > 0 && Math.hypot(p.x - 11, p.y - 8.86) < 0.8);
		});
		await floor('Ground');
		const collapse = await page.evaluate(damage);
		assert.notDeepEqual(collapse, opening);
		assert.deepEqual(await visitor.page.evaluate(damage), collapse);
		// The first three courses settled below the missing deck. Walk
		// up over them without jumping, then come down into the aisle.
		await visitor.page.keyboard.press('KeyV');
		await walk(visitor.page, 8.65, 11.85);
		await walk(visitor.page, 8.65, 14.36, 0.78);
		await walk(visitor.page, 8.65, 11.78);
		assert.deepEqual([...errors, ...visitor.errors], []);
	} finally {
		await h.stop();
	}
});

test('compact terrain keeps the street snowy and the Guild Hall rug visible', { timeout: 120_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await enter(h, 'SnowVisitor', market, compactAdapter,
			{ season: 'winter', weather: 'snow', hour: '13' });
		// Measure the ground around the visitor's feet, clear of labels and the HUD.
		// A dry rug material is insufficient if the snow mesh rises through it.
		const floor = async () => {
			await page.evaluate(() => window.mobpit.renderer.setCamera(-Math.PI / 2, 0.93, 3.6));
			const { width, height } = page.viewportSize();
			const clip = { x: width * 0.28, y: height * 0.55, width: width * 0.44, height: height * 0.23 };
			const image = await picture(page, { clip });
			return page.evaluate(async png => {
				const bytes = Uint8Array.from(atob(png), c => c.charCodeAt(0));
				const bitmap = await createImageBitmap(new Blob([bytes], { type: 'image/png' }));
				const { width, height } = bitmap;
				const ctx = new OffscreenCanvas(width, height).getContext('2d');
				ctx.drawImage(bitmap, 0, 0);
				bitmap.close();
				const pixels = ctx.getImageData(0, 0, width, height).data;
				let snow = 0, rug = 0;
				for (let i = 0; i < pixels.length; i += 4) {
					const r = pixels[i], g = pixels[i + 1], b = pixels[i + 2];
					if (r > 150 && g > 155 && b > 160 && b >= r - 8) snow++;
					if (r > 80 && r > 1.8 * Math.max(g, b)) rug++;
				}
				return { snow: snow / (width * height), rug: rug / (width * height) };
			}, image.toString('base64'));
		};
		await walk(page, 11, 2);
		const outside = await floor();
		assert.ok(outside.snow > 0.4, JSON.stringify(outside));
		await walk(page, 11, 4.23);
		await page.waitForFunction(() => window.mobpit.renderer.streetPose()[12] > 0);
		await walk(page, 11, 8);
		const inside = await floor();
		assert.ok(inside.snow < 0.1 && inside.rug > 0.15, JSON.stringify(inside));
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});

test('the Guild Hall doors swing both ways and latch after the visitor clears the opening', { timeout: 100_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await enter(h, 'HallVisitor');
		await walk(page, 11, 2);
		await page.waitForFunction(() => window.mobpit.renderer.streetPose()[12] === 0);
		await page.evaluate(() => {
			window.hallSounds = new Set();
			const listen = () => {
				const frame = window.mobpit.renderer.soundFrame();
				for (const i of [99, 104, 109]) {
					if (frame[i] && [7, 8].includes(frame[i + 1]) && frame[i + 3] < 5) window.hallSounds.add(frame[i + 1]);
				}
				if (window.hallSounds.size < 2) requestAnimationFrame(listen);
			};
			listen();
		});
		for (const [threshold, beyond] of [[4.23, 8], [5.93, 2]]) {
			await walk(page, 11, threshold);
			await page.waitForFunction(() => window.mobpit.renderer.streetPose()[12] > 0);
			await walk(page, 11, beyond);
			await page.waitForFunction(() => window.mobpit.renderer.streetPose()[12] === 0);
		}
		await page.waitForFunction(() => window.hallSounds.has(7) && window.hallSounds.has(8));
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});
