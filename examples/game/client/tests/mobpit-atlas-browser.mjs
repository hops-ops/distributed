/** The atlas surveys the exact terrain without creating a game session.
 * The clicked bearing then has to resolve in the actual streamed room. */
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { AIRFIELD_ZONE, PIT_WORLD, createMobpitPures } from '#mobpit';
import { atlasName } from '../src/mobpit/map-topography.ts';
import { startBrowserPit } from './helpers/webgpu-browser.mjs';

test('world atlas discovers rooms without admission and carries real bearings into play', { timeout: 180_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const page = await h.browser.newPage({ viewport: { width: 1280, height: 750 } });
		const errors = [], workers = [], sockets = [];
		page.on('pageerror', e => errors.push(e.message));
		page.on('worker', w => workers.push(w.url()));
		page.on('websocket', socket => {
			if (socket.url().includes('/zones/')) sockets.push(socket.url());
		});
		await page.goto(h.url);
		const linkFor = async name => new URL(await page.getByRole('link', { name }).evaluate(n => n.href));
		const start = await linkFor(/Enter Meadow Ford/);
		assert.equal(start.searchParams.get('weather'), 'live');
		assert.equal(start.searchParams.has('season'), false);
		const cards = await page.locator('a[href*="zone=pit."] strong').evaluateAll(nodes =>
			nodes.map(n => {
				const query = new URL(n.closest('a').href).searchParams;
				return [query.get('zone'), query.get('toward'), n.textContent.trim()];
			}));
		assert.equal(cards.length, 38);
		const field = await linkFor(/^Airfield$/);
		assert.equal(field.pathname, '/mobpit/webgpu/');
		assert.equal(field.searchParams.get('zone'), AIRFIELD_ZONE);
		assert.ok(cards.some(([zone, , name]) => zone === AIRFIELD_ZONE && name === 'Kestrel Sound'));
		for (const [zone, toward, name] of cards) {
			const [, x, y] = zone.split('.').map(Number);
			const nameAt = x => atlasName({ seed: PIT_WORLD.defaultSeed, x, y });
			// The card of a world or a cavern starts next door, facing its gate.
			assert.equal(nameAt(x) ?? nameAt(x + ({ east: 1, west: -1 }[toward] ?? 0)), name);
		}
		const follow = page.getByLabel('Use live weather');
		const strand = await linkFor(/Shell Strand/);
		assert.equal(strand.searchParams.get('sea'), 'windsea');
		await follow.check();
		for (const name of [/Shell Strand/, /Storm Road/, /Snowline/]) {
			const url = await linkFor(name);
			assert.equal(url.searchParams.get('weather'), 'live');
			assert.ok(['season', 'sea', 'clouds'].every(k => !url.searchParams.has(k)));
			assert.ok(url.searchParams.has('zone') && url.searchParams.has('hour'));
		}
		await follow.uncheck();
		assert.equal((await linkFor(/Shell Strand/)).href, strand.href);
		await page.evaluate(() => localStorage.setItem('game-demos.name', 'Surveyor'));
		assert.equal(workers.length, 0);
		await page.getByRole('button', { name: 'Explore map' }).click();
		const dialog = page.getByRole('dialog');
		const canvas = dialog.locator('canvas');
		const input = dialog.getByRole('textbox');
		const launch = dialog.getByRole('link');
		const search = async address => {
			await input.fill(address);
			await input.press('Enter');
			await dialog.locator('.journey-stats').filter({ hasText: '% water' }).waitFor();
		};
		const chosen = site => dialog.locator('[data-site="' + site + '"][aria-pressed="true"]');
		await dialog.locator('.journey-sites button').first().waitFor();
		assert.equal(workers.length, 1);
		await input.fill('1000001, 2');
		await input.press('Enter');
		assert.equal(await input.evaluate(el => el.validity.customError), true);
		await search('−1000000, 1000000');
		await chosen('smithy').waitFor();
		await canvas.press('ArrowUp');
		assert.equal(await input.inputValue(), '-1000000, 1000000');
		await canvas.press('ArrowRight');
		assert.equal(await input.inputValue(), '-999999, 1000000');
		await search('0, 2');
		assert.equal(await dialog.locator('.journey-sites button').count(), 5);
		await dialog.getByRole('button', { name: 'Zoom out' }).click();
		await dialog.getByRole('button', { name: 'Zoom in' }).click();
		const bounds = await canvas.boundingBox();
		const x = bounds.x + bounds.width / 2, y = bounds.y + bounds.height / 2;
		await page.mouse.move(x, y);
		await page.mouse.down();
		await page.mouse.move(x - 145, y, { steps: 10 });
		await page.mouse.up();
		assert.equal(await input.inputValue(), '0, 2', 'dragging keeps the existing selection');
		await page.mouse.click(x, y);
		assert.equal(await input.inputValue(), '1, 2');
		await page.setViewportSize({ width: 320, height: 650 });
		await search('0,2');
		assert.ok(await dialog.evaluate(d => d.scrollWidth <= d.clientWidth && d.scrollHeight <= d.clientHeight));
		await page.setViewportSize({ width: 1280, height: 750 });
		assert.equal(sockets.length, 0, 'surveying never joins a zone');

		for (const [x, y, site, bearing] of [[4, -17, 'smithy', 'Foundry'], [-7, -12, 'deep', 'Dive site']]) {
			await dialog.getByRole('combobox').selectOption(site);
			await search(x + ', ' + y);
			await chosen(site).waitFor();
			const url = new URL(await launch.getAttribute('href'), h.url);
			const zone = 'pit.' + x + '.' + y;
			assert.equal(url.searchParams.get('zone'), zone);
			assert.equal(url.searchParams.get('find'), site);
			assert.equal(url.searchParams.get('weather'), 'live');
			const name = await dialog.locator('.journey-head strong').textContent();
			assert.equal(name, site === 'deep' ? 'Shoreline' : 'Ember Foundry');
			await launch.click();
			// The driver translates every shader anew for a fresh browser: 4 to
			// 19 seconds for the same place, by how busy the machine is.
			await page.waitForFunction(zone => window.mobpit?.pit?.room() === zone &&
				window.mobpit.pit.arrival.snapshot()?.status === 'playable', zone, { timeout: 60_000 });
			await page.locator('.habitat-heading h1').filter({ hasText: name }).waitFor();
			// A real tornado temporarily takes priority over the bearing.
			await page.locator('.field-bearing').filter({ hasText: bearing }).waitFor({ state: 'attached' });
			if (site === 'deep') {
				const deep = await page.evaluate(() => window.mobpit.feel().world.deep);
				assert.equal(deep.length, 2);
				assert.ok(deep.every(v => Number.isFinite(v) && Math.abs(v) < 20));
			} else {
				await page.locator('.field-use').filter({ hasText: 'Light furnace' }).waitFor();
			}
			await page.goBack();
			await chosen(site).waitFor();
			assert.equal(await input.inputValue(), x + ', ' + y);
		}
		await page.keyboard.press('Escape');
		// The close event follows the browser hiding the dialog by a frame.
		await page.locator('dialog').waitFor({ state: 'detached' });
		assert.equal(new URL(page.url()).hash, '');
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});

test('the live storm map leads into the same moving vortex in play', { timeout: 120_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const page = await h.browser.newPage({ viewport: { width: 390, height: 844 } });
		const errors = [], sessions = [];
		page.on('pageerror', e => errors.push(e.message));
		page.on('websocket', socket => {
			if (socket.url().includes('/zones/')) sessions.push(socket.url());
		});
		const pures = createMobpitPures(readFileSync(new URL('../src/generated/mobpit/wasm/mobpit.wasm', import.meta.url)));
		await pures.ready;
		await page.goto(h.url + '/#map/22/-16/storm');
		await page.evaluate(() => localStorage.setItem('game-demos.name', 'Watcher'));
		const dialog = page.getByRole('dialog');
		const toggle = dialog.getByRole('button', { name: 'Storms' });
		await dialog.locator('.journey-reading').filter({ hasText: 'Wind' }).waitFor();
		assert.equal(await toggle.getAttribute('aria-pressed'), 'true');
		assert.ok(await dialog.evaluate(d => d.scrollWidth <= d.clientWidth && d.scrollHeight <= d.clientHeight));
		await page.setViewportSize({ width: 1280, height: 750 });
		await dialog.getByRole('button', { name: 'Find a lookout' }).click();
		await dialog.locator('.journey-distance').filter({ hasText: 'of the room centre' }).waitFor();
		const bearing = await dialog.locator('.journey-distance').innerText();
		assert.ok(parseInt(bearing) > 35 && parseInt(bearing) <= 110, bearing);
		const launch = dialog.getByRole('link');
		const link = new URL(await launch.getAttribute('href'), h.url);
		const zone = link.searchParams.get('zone');
		const [, x, y] = zone.split('.').map(Number);
		assert.equal(link.searchParams.get('find'), 'storm');
		assert.equal(link.searchParams.get('weather'), 'live');
		assert.equal(sessions.length, 0);
		await launch.click();
		await page.waitForFunction(zone => window.mobpit?.pit?.room() === zone &&
			window.mobpit.pit.arrival.snapshot()?.status === 'playable' &&
			window.mobpit.feel().world?.storm, zone, { timeout: 60_000 });
		const { storm, storms, epoch } = await page.evaluate(() => window.mobpit.feel().world);
		assert.equal(storms, 1);
		assert.ok(Math.abs(Date.now() / 1000 - epoch) < 10, 'live bearings wait for the room clock');
		// The renderer uses fractional server seconds. Compare against the
		// nearest whole chart sample, allowing half a second of travel.
		const chart = pures.stormChart({ seed: PIT_WORLD.defaultSeed, x, y, second: Math.round(epoch) });
		const eye = chart.paths[0].points[0];
		assert.ok(Math.hypot(eye.x / 10 - storm[0], eye.y / 10 - storm[1]) < 2.2, JSON.stringify({ zone, epoch, storm, eye }));
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});

test('the atlas can still survey the chosen room when workers are blocked', { timeout: 40_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const page = await h.browser.newPage();
		await page.addInitScript(() => {
			window.Worker = class { constructor() { throw new Error('No workers'); } };
		});
		await page.goto(h.url + '/#map/-7/-12/deep');
		await page.locator('dialog [data-site=deep][aria-pressed=true]').waitFor({ timeout: 10_000 });
		assert.match(await page.locator('.journey-stats').innerText(), /% water/);
		const storms = page.getByRole('button', { name: 'Storms' });
		await storms.click();
		await page.locator('.journey-reading').filter({ hasText: 'Wind' }).waitFor({ timeout: 6000 });
		await storms.click();
		assert.equal(await storms.getAttribute('aria-pressed'), 'false');
		assert.ok(await page.locator('.journey-sites').isVisible());
		await page.getByRole('button', { name: 'Close atlas' }).click();
		await page.locator('dialog').waitFor({ state: 'detached' });
	} finally {
		await h.stop();
	}
});


test('dry fuel forecast selects a live orchard and preserves ordinary map navigation when none is available', { timeout: 35_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const page = await h.browser.newPage({ viewport: { width: 390, height: 844 } });
		const errors = [], sessions = [];
		page.on('pageerror', error => errors.push(error.message));
		page.on('websocket', socket => { if (socket.url().includes('/zones/')) sessions.push(socket.url()); });
		const pures = createMobpitPures(readFileSync(new URL('../src/generated/mobpit/wasm/mobpit.wasm', import.meta.url)));
		await pures.ready;
		const query = { seed: PIT_WORLD.defaultSeed, x: -88, y: -94, second: 1_798_011_322 };
		const expected = pures.dryFuel(query);
		assert.ok(expected.found && expected.drySeconds > 0);
		await page.clock.setFixedTime(new Date(query.second * 1000));
		await page.goto(h.url + '/#map/-88/-94/tree');
		const dialog = page.getByRole('dialog');
		const search = dialog.getByRole('button', { name: 'Find dry fuel' });
		await search.click();
		const result = dialog.locator('.journey-fuel-status');
		await result.filter({ hasText: 'Forecast suggests dry fuel' }).waitFor();
		assert.match(await result.innerText(), /Check for fresh burns when you arrive/);
		const input = dialog.getByRole('textbox', { name: /Room coordinates/ });
		assert.equal(await input.inputValue(), `${expected.x}, ${expected.y}`);
		const launch = dialog.getByRole('link');
		const target = new URL(await launch.getAttribute('href'), h.url);
		assert.equal(target.searchParams.get('zone'), `pit.${expected.x}.${expected.y}`);
		assert.equal(target.searchParams.get('find'), 'tree');
		assert.equal(target.searchParams.get('weather'), 'live');
		assert.ok(await dialog.evaluate(d => d.scrollWidth <= d.clientWidth));

		// At the wire epoch limit there can be no positive forecast window.
		// Use the real pure, and leave the manually selected room available.
		const expired = { ...query, second: 0xffffffff };
		assert.equal(pures.dryFuel(expired).found, false);
		await page.clock.setFixedTime(new Date(expired.second * 1000));
		await input.fill('-88, -94');
		await dialog.getByRole('button', { name: 'Go', exact: true }).click();
		await search.click();
		await result.filter({ hasText: 'No dry orchard in this area' }).waitFor();
		assert.equal(await input.inputValue(), '-88, -94');
		assert.equal(new URL(await launch.getAttribute('href'), h.url).searchParams.get('zone'), 'pit.-88.-94');
		assert.deepEqual(errors, []);
		assert.deepEqual(sessions, []);
	} finally {
		await h.stop();
	}
});

test('field guide routes work without loading the renderer or joining a room', { timeout: 40_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const page = await h.browser.newPage({ viewport: { width: 1280, height: 800 } });
		const errors = [], requests = [];
		page.on('pageerror', e => errors.push(e.message));
		page.on('request', r => { if (r.url().includes('.wasm')) requests.push(r.url()); });
		page.on('websocket', s => { if (s.url().includes('/zones/')) requests.push(s.url()); });
		await page.goto(h.url);
		await page.getByRole('link', { name: /Field guide/ }).click();
		const chapters = page.locator('#chapters a');
		await chapters.first().waitFor();
		assert.equal(await chapters.count(), 16);
		for (const link of await chapters.all()) {
			await link.click();
			const hash = await link.getAttribute('href');
			await page.locator('#chapters a[aria-current][href="' + hash + '"]').waitFor();
			await page.locator('#art').evaluate(image => image.decode());
			const action = new URL(await page.locator('#play').getAttribute('href'), h.url);
			assert.equal(await page.locator('#flight-controls').isVisible(), hash === '#airfield');
			assert.equal(await page.locator('#world-controls').isVisible(), hash !== '#airfield');
			if (hash === '#airfield') {
				assert.equal(action.searchParams.get('zone'), AIRFIELD_ZONE);
				assert.equal(await page.locator('#observe kbd').first().textContent(), 'Space');
			}
			if (action.hash.startsWith('#map/')) {
				assert.equal(action.hash, '#map/-88/-94/tree');
			} else {
				assert.equal(action.pathname, '/mobpit/webgpu/');
				assert.equal(action.searchParams.get('world'), 'habitats');
				assert.match(action.searchParams.get('zone'), /^pit\.-?\d+\.-?\d+$/);
			}
		}
		await page.setViewportSize({ width: 320, height: 650 });
		const select = page.getByRole('combobox', { name: 'Choose a destination' });
		await select.selectOption('reef');
		await page.waitForURL('**/guide/#reef');
		await page.getByRole('heading', { name: 'Reef Garden' }).waitFor();
		assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
		await page.goBack();
		await page.getByRole('heading', { name: 'Reference house' }).waitFor();
		assert.deepEqual(requests, []);
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});
