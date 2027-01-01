import assert from 'node:assert/strict';
import test from 'node:test';
import { choose } from '../src/mobpit/outfit.ts';
import { openPit, startBrowserPit } from './helpers/webgpu-browser.mjs';

async function expectPlayers(page, kael, lyra) {
	await page.waitForFunction(([k, l]) => {
		const [total, visibleKael, visibleLyra] = window.mobpit.renderer.avatarStats();
		return total === k + l && visibleKael === k && visibleLyra === l;
	}, [kael, lyra]);
}

test('WebGPU waits for Vesper before joining and retries a failed or damaged download in place', { timeout: 90_000 }, async () => {
	const h = await startBrowserPit();
	const pending = Promise.withResolvers();
	try {
		const page = await h.browser.newPage();
		const errors = [];
		const zones = [];
		const downloads = [];
		page.on('pageerror', error => errors.push(error.message));
		page.on('websocket', socket => {
			const path = new URL(socket.url()).pathname;
			if (path.startsWith('/zones/')) zones.push(path);
		});
		let broken = { status: 503, body: 'Offline' };
		await page.route('**/mobpit-renderer/vesper/*', async route => {
			const asset = new URL(route.request().url()).pathname.split('/').pop();
			downloads.push(asset);
			if (!broken) return route.continue();
			await pending.promise;
			await route.fulfill(broken);
		});
		await page.goto(h.url + '/mobpit/webgpu/?name=Kael&zone=pit.0.0', { waitUntil: 'domcontentloaded' });
		await page.getByText('Loading your character…').waitFor();
		assert.deepEqual(zones, []);
		pending.resolve();
		const retry = page.getByRole('button', { name: 'Retry', exact: true });
		await retry.waitFor();
		assert.deepEqual(zones, []);
		assert.equal(await page.evaluate(() => !!window.mobpit?.pit), false);
		assert.deepEqual(downloads, ['vesper-v3.zst']);
		broken = { status: 200, body: 'Not a bundle' };
		await Promise.all([page.waitForRequest('**/vesper-v3.zst'), retry.click()]);
		await retry.waitFor();
		assert.deepEqual(zones, []);
		broken = undefined;
		await retry.click();
		await page.waitForFunction(() => window.mobpit?.pit.arrival.snapshot()?.status === 'playable');
		await expectPlayers(page, 1, 0);
		assert.equal(new URL(page.url()).pathname, '/mobpit/webgpu/');
		assert.ok(zones.includes('/zones/pit.0.0'));
		assert.equal(await retry.count(), 0);
		assert.deepEqual(downloads, Array(3).fill('vesper-v3.zst'));
		assert.deepEqual(errors, []);
	} finally {
		pending.resolve();
		await h.stop();
	}
});

test('habitat hair retains its pigment between lightning flashes', { timeout: 90_000 }, async t => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await openPit(h, 'webgpu', 'Kael', 'pit.0.0', {
			world: 'habitats', camera: 'close', hour: 16, weather: 'clear'
		});
		await expectPlayers(page, 1, 0);
		await page.waitForFunction(() => window.mobpit.pit.arrival.snapshot()?.status === 'playable');
		const catalog = await page.evaluate(() => JSON.parse(window.mobpit.renderer.wardrobeCatalog()));
		const hair = catalog.features.find(f => f.key === 'hairColor');
		const looks = [0, 5].map(color => choose(catalog.starters[0], hair, color));
		const changed = await page.evaluate(([dark, light]) => {
			// Face away so beard and brows cannot account for the difference.
			// The fitting room has no lightning source, so draw the real scene.
			const view = window.mobpit.renderer;
			const canvas = document.getElementById('stage');
			const ctx = new OffscreenCanvas(256, 256).getContext('2d', { willReadFrequently: true });
			const draw = look => {
				view.setCamera(Math.PI, 1.39, 2.9);
				view.setFollow(4.5, 1.2, 4.5, 10_000);
				view.shake(0, 0, 0);
				view.sync(JSON.stringify([{
					k: 'sample', kind: 'player', mine: true, look, hp: 100, rx: 0, ry: 0, x: 4.5, y: 4.5
				}]), 0);
				view.render(0);
				const size = canvas.height / 2;
				ctx.drawImage(canvas, (canvas.width - size) / 2, 0, size, size, 0, 0, 256, 256);
				return ctx.getImageData(0, 0, 256, 256).data;
			};
			// Count pixels that lighten and darken again in the same frame,
			// excluding changes in moving grass and the sky.
			draw(dark);
			const a = draw(dark), b = draw(light), c = draw(dark);
			let pixels = 0;
			for (let i = 0; i < b.length; i += 4) {
				if (b[i] - Math.max(a[i], c[i]) > 40 && b[i + 1] - Math.max(a[i + 1], c[i + 1]) > 25) pixels++;
			}
			return pixels;
		}, looks);
		t.diagnostic(`${changed} pixels responded to hair color`);
		assert.ok(changed > 120, 'Hair pigment must affect a visible area of the crown');
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});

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

		// Cross the old 45 m mesh switch with LOD enabled. Feed the same
		// replicated peer to the renderer on both sides of the boundary.
		const models = await kael.page.evaluate(() => {
			const view = window.mobpit.renderer;
			view.setLod(true);
			const peer = { k: 'peer', kind: 'player', avatar: 1, hp: 100, ry: 0, x: 0, y: 0 };
			return [0, 2, 0].map(rx => {
				view.sync(JSON.stringify([{ ...peer, rx }]), 16);
				return Array.from(view.avatarStats().slice(0, 3));
			});
		});
		assert.deepEqual(models, [[1, 0, 1], [1, 0, 1], [1, 0, 1]]);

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
		await Promise.all(tabs.map(({ page }) =>
			page.waitForFunction(() => window.mobpit.pit.arrival.snapshot()?.status === 'playable')
		));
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
			// The mobs may have her down for a moment, and a shot has to cool before
			// the next. A press is lost then, so press again until both have seen it.
			let waiting = true;
			const seen = observe(counter).finally(() => { waiting = false; });
			while (waiting) await lyra.page.keyboard.press(key, { delay: 100 });
			await seen;
		}
		// The run comes last. It goes on until the slower tab has seen it, and the room
		// does not replicate a player who is more than 24 m away.
		await kael.page.keyboard.down('KeyD');
		try {
			await observe(3);
			await kael.page.keyboard.down('KeyE');
			await observe(6);
		} finally {
			await kael.page.keyboard.up('KeyE');
			await kael.page.keyboard.up('KeyD');
		}
		await kael.page.evaluate(() => window.mobpit.remountRenderer());
		await expectPlayers(kael.page, 1, 1);
		assert.deepEqual(requests, ['vesper-v3.zst']);
		for (const tab of tabs) assert.deepEqual(tab.errors, []);
	} finally {
		await h.stop();
	}
});
