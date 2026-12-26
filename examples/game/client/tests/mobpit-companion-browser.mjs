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
		// Admission can precede the first HUD frame or the peer's first snapshot.
		await selection(0);
		await page.keyboard.press('Digit7');
		await selection(1);
		const call = page.locator('.pit-companion button').first();
		assert.match(await call.textContent(), /Ember/);
		await page.keyboard.press('Digit8');
		await page.waitForFunction(() => (window.mobpit.pit.me().fields.pet_status >> 8 & 15) > 0);
		assert.equal(await page.locator('.pit-companion button').last().isDisabled(), true);
		await peer.page.waitForFunction(() => window.mobpit.client.render()
			.some(e => e.fields.name === 'Scout' && (e.fields.pet_status >> 8 & 15) > 0));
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
		for (const [kind, name] of [[3, /Bramble/], [4, /Miso/], [5, /Flint/]]) {
			await page.keyboard.press('Digit7');
			await selection(kind);
			assert.match(await call.textContent(), name);
			await peer.page.waitForFunction(kind => window.mobpit.client.render().some(e =>
				e.fields.name === 'Scout' && e.fields.pet === kind && e.fields.pet_offset !== 0), kind);
		}
		await page.keyboard.press('Digit7');
		await selection(0);
		await page.getByRole('button', { name: 'Choose companion' }).click();
		await page.getByRole('button', { name: /Miso · Cat/ }).click();
		await selection(4);
		const orbit = await page.evaluate(() => window.mobpit.cameraState().slice(0, 3));
		await page.keyboard.press('Digit0');
		await page.waitForFunction(() => Math.abs(window.mobpit.cameraState()[2] - 3.05) < 0.001);
		assert.equal(await page.locator('.pet-camera').getAttribute('aria-pressed'), 'true');
		await page.keyboard.press('Escape');
		await page.waitForFunction(prior => prior.every((v, i) =>
			Math.abs(v - window.mobpit.cameraState()[i]) < 0.001), orbit);
		await page.keyboard.press('Digit9');
		await page.keyboard.press('ArrowUp');
		await page.keyboard.press('Enter');
		await selection(3);
		await page.keyboard.press('Digit9');
		await page.getByRole('button', { name: 'Recall companion' }).click();
		await selection(0);
		assert.deepEqual([...owner.errors, ...peer.errors], []);
	} finally {
		await h.stop();
	}
});
