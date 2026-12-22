/** Real authority and two renderers, with only one player opting into habitats. */
import assert from 'node:assert/strict';
import test from 'node:test';
import { openPit, startBrowserPit } from './helpers/webgpu-browser.mjs';

test('habitat batches follow the live player across a room boundary and a renderer remount', { timeout: 90_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const zone = 'pit.23.-6';
		const guest = await openPit(h, 'webgpu', 'GridGuest', zone);
		const traveller = await openPit(h, 'webgpu', 'FieldGuest', zone, { world: 'habitats' });
		const { page } = traveller;
		await page.waitForFunction(() => window.mobpit.client.render().some((e) => e.fields.name === 'GridGuest' && !e.stale));
		assert.equal(await guest.page.evaluate(() => window.mobpit.renderer.habitatRooms()), 0);
		const check = async () => {
			await page.waitForFunction(() => window.mobpit.renderer.habitatRooms() > 0 && window.mobpit.renderer.triangles() > 0);
			// At most four 40 m tiles per axis intersect the 44 m retention radius.
			assert.ok(await page.evaluate(() => window.mobpit.renderer.habitatRooms() <= 16));
			const [count] = await page.evaluate(() => Array.from(window.mobpit.renderer.landscapeStats()));
			assert.ok(count > 0 && count < 25, `unexpected detailed room count ${count}`);
			assert.deepEqual(traveller.errors, []);
		};
		await check();
		const weather = page.locator('.habitat-heading button');
		assert.ok(await weather.isVisible());
		assert.match(await weather.textContent(), /Live/);
		await weather.click();
		await page.keyboard.press('KeyT');
		await page.waitForFunction(() => window.mobpit.renderer.landscapeStats()[1] > 0.4);
		assert.match(await weather.textContent(), /rain/);
		await page.keyboard.press('KeyT');
		await page.keyboard.press('KeyT');
		await page.waitForFunction(() => window.mobpit.renderer.landscapeStats()[2] > 0.7);
		assert.match(await weather.textContent(), /snow/);
		assert.deepEqual(await guest.page.evaluate(() => Array.from(window.mobpit.renderer.landscapeStats())), [0, 0, 0]);
		await page.keyboard.press('KeyO');
		assert.ok(await page.locator('.webgpu-hud').isVisible());
		await page.keyboard.press('KeyO');
		assert.ok(await weather.isVisible());
		// These colonnades have an unobstructed east-west lane at y = 0.
		const y = () => page.evaluate(() => window.mobpit.pit.me().fields.y);
		const deadline = Date.now() + 10_000;
		while (Math.abs(await y()) > 0.55 && Date.now() < deadline) {
			await page.keyboard.press((await y()) > 0 ? 'KeyS' : 'KeyW', { delay: 100 });
		}
		await page.keyboard.down('KeyD');
		try {
			await page.waitForFunction(() => window.mobpit.pit.room() === 'pit.24.-6' && window.mobpit.client.predictor?.active);
		} finally {
			await page.keyboard.up('KeyD');
		}
		await check();
		await page.evaluate(() => window.mobpit.remountRenderer());
		await check();
		await page.waitForFunction(() => window.mobpit.renderer.landscapeStats()[2] > 0.7);
		const before = await page.evaluate(() => window.mobpit.pit.rangedStats.shots);
		await page.keyboard.press('KeyR');
		await page.waitForFunction((n) => window.mobpit.pit.rangedStats.shots > n, before);
		assert.deepEqual(traveller.errors, []);
	} finally {
		await h.stop();
	}
});
