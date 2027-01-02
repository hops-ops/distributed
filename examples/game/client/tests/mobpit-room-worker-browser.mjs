/** Standalone worker cache and fallback checks. */
import assert from 'node:assert/strict';
import test from 'node:test';
import { alignWithDoorway, openPit, startBrowserPit } from './helpers/webgpu-browser.mjs';

// Keep the framebuffer small on software GPUs.
const viewport = { width: 640, height: 360 };

test('Habitats transfers guardian meshes and remounts with a blocked or stalled worker', { timeout: 120_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await openPit(h, 'Carver', 'pit.0.0', { world: 'habitats' }, page =>
			page.addInitScript(() => {
				window.carving = { jobs: 0, variants: 0 };
				window.Worker = class extends Worker {
					constructor(url, ...options) {
						const carving = String(url).includes('guardian-worker');
						if (carving && ++window.carving.jobs === 2) throw new Error('Worker unavailable on remount');
						super(url, ...options);
						if (carving && window.carving.jobs === 3) {
							this.postMessage = () => {};
							this.terminate = () => {
								super.terminate();
								window.carving.terminated = true;
							};
						}
						if (carving) this.addEventListener('message', ({ data }) => {
							window.carving.variants = data.value?.filter(streams =>
								streams.every(s => ArrayBuffer.isView(s) && s.byteLength > 0)).length;
						});
					}
				};
			}), { viewport });
		await page.waitForFunction(() => window.mobpit.pit.arrival.snapshot()?.status === 'playable');
		assert.deepEqual(await page.evaluate(() => window.carving), { jobs: 1, variants: 12 });
		await page.evaluate(() => window.mobpit.remountRenderer());
		await page.waitForFunction(() => window.mobpit.renderer?.triangles() > 0);
		assert.equal(await page.evaluate(() => window.carving.jobs), 2);
		await page.evaluate(() => window.mobpit.remountRenderer());
		await page.waitForFunction(() => window.mobpit.renderer?.triangles() > 0);
		assert.deepEqual(await page.evaluate(() => window.carving), { jobs: 3, variants: 12, terminated: true });
		assert.deepEqual(errors, []);
		await page.close();
	} finally {
		await h.stop();
	}
});

test('WebGPU uses the next terrain strip when ready and crosses without a worker', { timeout: 150_000 }, async () => {
	const h = await startBrowserPit();
	try {
		for (const blocked of [false, true]) {
			const { page, errors } = await openPit(h, 'TerrainBrowser', 'pit.23.-6', { world: 'grid' }, async page => {
				if (blocked) await page.route('**/mobpit/terrain-worker.ts*', route => route.abort());
			}, { viewport });
			await page.waitForFunction(() => {
				const g = window.mobpit;
				const stats = g.preparation();
				return g.pit.arrival.snapshot()?.status === 'playable' && (stats.unavailable || stats.ready === 20);
			});
			const prepared = () => page.evaluate(() => window.mobpit.preparation());
			const before = await prepared();
			assert.equal(before.unavailable, blocked);
			await alignWithDoorway(page);
			await page.keyboard.down('KeyD');
			try {
				await page.waitForFunction(() => {
					const { pit, renderer } = window.mobpit;
					return pit.room() === 'pit.24.-6' && pit.client.predictor.active
						&& pit.arrival.snapshot()?.status === 'playable' && renderer.triangles() > 0;
				});
			} finally {
				await page.keyboard.up('KeyD');
			}
			const crossed = await prepared();
			assert.equal(crossed.staged - before.staged, blocked ? 0 : 5);
			assert.ok(crossed.resident <= 25 && crossed.retained <= 20);
			if (!blocked) {
				await page.evaluate(() => window.mobpit.remountRenderer());
				await page.waitForFunction(() => window.mobpit.renderer?.triangles() > 0);
				const recovered = await prepared();
				assert.equal(recovered.reused - crossed.reused, crossed.resident);
			}
			assert.deepEqual(errors, []);
			await page.close();
		}
	} finally {
		await h.stop();
	}
});
