/** The atlas surveys the exact terrain without creating a game session.
 * The clicked bearing then has to resolve in the actual streamed room. */
import assert from 'node:assert/strict';
import test from 'node:test';
import { startBrowserPit } from './helpers/webgpu-browser.mjs';

test('world atlas discovers rooms without admission and carries real bearings into play', { timeout: 100_000 }, async () => {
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
		await chosen('vent').waitFor();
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
			await launch.click();
			await page.waitForFunction(zone => window.mobpit?.pit?.room() === zone &&
				window.mobpit.pit.arrival.snapshot()?.status === 'playable', zone, { timeout: 22_000 });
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
		await page.getByRole('button', { name: 'Close atlas' }).click();
		await page.locator('dialog').waitFor({ state: 'detached' });
	} finally {
		await h.stop();
	}
});
