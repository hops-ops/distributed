import assert from 'node:assert/strict';
import test from 'node:test';
import { openPit, startBrowserPit } from './helpers/webgpu-browser.mjs';

async function expectPlayers(page, kael, lyra) {
	await page.waitForFunction(([k, l]) => {
		const [total, visibleKael, visibleLyra] = window.mobpit.renderer.avatarStats();
		return total === k + l && visibleKael === k && visibleLyra === l;
	}, [kael, lyra]);
}

test('WebGPU peers agree on player models, camera visibility and replicated actions', { timeout: 180_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const requests = [];
		const tabs = await Promise.all([
			openPit(h, 'webgpu', 'Kael', 'pit.0.0', { world: 'habitats', camera: 'close' }, page => {
				page.on('request', request => {
					const path = new URL(request.url()).pathname;
					if (path.startsWith('/mobpit-renderer/vesper/')) requests.push(path.split('/').pop());
				});
			}),
			openPit(h, 'webgpu', 'Lyra', 'pit.0.0')
		]);
		const [kael, lyra] = tabs;
		await Promise.all(tabs.map(async ({ page }) => {
			// Facing away from the other spawn should not remove it from the test.
			await page.keyboard.press('KeyK');
			await expectPlayers(page, 1, 1);
		}));

		const creditPath = await kael.page.getByText('Animation credits', { exact: true }).getAttribute('href');
		const notices = await kael.page.request.get(new URL(creditPath, h.url).href);
		assert.ok(notices.ok());
		assert.match(await notices.text(), /100STYLE Dataset/);

		// Each first-person view must keep the other player's model.
		for (const [{ page }, visibleKael, visibleLyra] of [[kael, 0, 1], [lyra, 1, 0]]) {
			await page.keyboard.press('KeyV');
			await expectPlayers(page, visibleKael, visibleLyra);
			await page.keyboard.press('KeyV');
			await expectPlayers(page, 1, 1);
		}

		// Wait for both prediction and replication, without assuming a frame rate.
		const observe = counter => Promise.all(tabs.map(({ page }) =>
			page.waitForFunction(index => window.mobpit.renderer.avatarStats()[index] === 1, counter)
		));
		await kael.page.keyboard.down('KeyD');
		try {
			await observe(3);
			await kael.page.keyboard.down('KeyE');
			await observe(6);
		} finally {
			await kael.page.keyboard.up('KeyE');
			await kael.page.keyboard.up('KeyD');
		}
		await kael.page.keyboard.down('ShiftLeft');
		try {
			await observe(11);
			await kael.page.waitForFunction(() => document.querySelector('.pit-combat span')?.textContent === 'Guard');
			for (const { page } of tabs) assert.equal(await page.evaluate(() => window.mobpit.renderer.avatarStats()[4]), 0);
		} finally {
			await kael.page.keyboard.up('ShiftLeft');
		}
		await Promise.all(tabs.map(({ page }) => page.waitForFunction(() => window.mobpit.renderer.avatarStats()[11] === 0)));
		await lyra.page.keyboard.down('Space');
		try {
			await Promise.all([4, 8, 9, 10].map(observe));
		} finally {
			await lyra.page.keyboard.up('Space');
		}
		for (const [key, counter] of [['KeyQ', 5], ['KeyR', 7]]) {
			await lyra.page.keyboard.down(key);
			try {
				await observe(counter);
			} finally {
				await lyra.page.keyboard.up(key);
			}
		}
		await kael.page.evaluate(() => window.mobpit.remountRenderer());
		await expectPlayers(kael.page, 1, 1);
		assert.deepEqual(requests.sort(), ['kael.glb', 'lyra.glb']);
		for (const tab of tabs) assert.deepEqual(tab.errors, []);
	} finally {
		await h.stop();
	}
});
