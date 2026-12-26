import assert from 'node:assert/strict';
import test from 'node:test';
import { openPit, startBrowserPit } from './helpers/webgpu-browser.mjs';

// Use both scene configurations. The shadow pass is only present in Habitats.
test('summon, swap and recall follow the owner on both WebGPU clients', { timeout: 120_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const [owner, peer] = await Promise.all([
			openPit(h, 'webgpu', 'Scout', 'pit.0.0', { world: 'habitats', camera: 'close' }),
			openPit(h, 'webgpu', 'Walker', 'pit.0.0')
		]);
		const { page } = owner;
		const selection = async kind => {
			await page.locator(`.pit-companion[data-pet="${kind}"]`).waitFor();
			await peer.page.waitForFunction(kind =>
				window.mobpit.client.render().some(e => e.fields.name === 'Scout' && e.fields.pet === kind), kind);
			assert.equal(await peer.page.evaluate(() => window.mobpit.pit.me().fields.pet), 0);
		};
		await page.keyboard.press('Digit4');
		await selection(1);
		const call = page.locator('.pit-companion button').first();
		assert.match(await call.textContent(), /Ember/);
		await page.keyboard.press('Digit5');
		await page.waitForFunction(() => window.mobpit.pit.me().fields.pet_cd > 0);
		assert.equal(await page.locator('.pit-companion button').last().isDisabled(), true);
		await peer.page.waitForFunction(() => window.mobpit.client.render()
			.some(e => e.fields.name === 'Scout' && e.fields.pet_cd > 0));
		const start = await page.evaluate(() => window.mobpit.pit.me().fields);
		await page.keyboard.down('KeyW');
		try {
			await page.waitForFunction(({x, y}) => {
				const me = window.mobpit.pit.me().fields;
				return me.pet === 1 && Math.hypot(me.x - x, me.y - y) > 0.5;
			}, start);
		} finally {
			await page.keyboard.up('KeyW');
		}
		await call.click();
		await selection(2);
		assert.match(await call.textContent(), /Rime/);
		await page.keyboard.press('Digit4');
		await selection(0);
		assert.deepEqual([...owner.errors, ...peer.errors], []);
	} finally {
		await h.stop();
	}
});
