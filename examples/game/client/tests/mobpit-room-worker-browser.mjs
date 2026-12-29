/** Standalone worker cache and fallback checks. */
import assert from 'node:assert/strict';
import test from 'node:test';
import { alignWithDoorway, openPit, startBrowserPit } from './helpers/webgpu-browser.mjs';

// Keep the framebuffer small on software GPUs.
const viewport = { width: 640, height: 360 };

test('Habitats transfers guardian meshes and remounts with a blocked or stalled worker', { timeout: 120_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await openPit(h, 'webgpu', 'Carver', 'pit.0.0', { world: 'habitats' }, page =>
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
			const { page, errors } = await openPit(h, 'webgpu', 'TerrainBrowser', 'pit.23.-6', {}, async page => {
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

test('the room worker reuses cached terrain across reload and handoff', { timeout: 120_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const source = 'pit.23.-6';
		const target = 'pit.24.-6';
		const { page, errors } = await openPit(h, 'babylon', 'ArrivalBrowser', source);
		await page.setViewportSize(viewport);
		await page.waitForFunction(() => window.mobpit.pit.arrival.snapshot()?.status === 'playable', null, { timeout: 30_000 });
		const prepared = () => page.evaluate(() => window.mobpit.preparation());
		await page.waitForFunction(() => {
			const stats = window.mobpit.preparation();
			return stats.ready > 0 && stats.ready === stats.predicted && stats.disk?.writes > 0;
		});
		const cold = await prepared();
		assert.ok(cold.retained <= 20);
		// A new document has a new worker. Only the bounded persistent grid
		// cache survives, with the exact same seed and WASM generator.
		await page.reload();
		await page.waitForFunction(() => {
			const g = window.mobpit;
			const stats = g?.preparation();
			return stats?.disk?.hits > 0 && stats.ready === stats.predicted && g.pit.arrival.snapshot()?.status === 'playable';
		});
		const warm = await prepared();
		assert.equal(warm.disk.corrupt, 0);
		assert.equal(warm.memoryHits, 0);
		assert.equal(warm.target, cold.target);
		await alignWithDoorway(page);
		await page.keyboard.down('KeyD');
		try {
			await page.waitForFunction((zone) => {
				const p = window.mobpit.pit;
				return p.room() === zone && p.client.predictor.active && p.arrival.snapshot()?.status === 'playable';
			}, target, { timeout: 30_000 });
		} finally {
			await page.keyboard.up('KeyD');
		}
		const crossed = await prepared();
		assert.equal(crossed.memoryHits, 5, 'consumed the prepared leading edge of the 5×5 visible area');
		assert.notEqual(crossed.target, warm.target);
		assert.ok(crossed.retained <= 20);
		// Compare an actual prepared mesh with direct execution of the generated pure.
		assert.equal(await page.evaluate(async () => {
			const { visibleTerrain } = await import('/src/mobpit/presentation.ts');
			const { pit, scene } = window.mobpit;
			const at = { seed: pit.hello().seed, x: 26, y: -6 };
			const expected = visibleTerrain(pit.pures.terrain(at)).positions;
			const actual = scene.getMeshByName('pit.26.-6-terrain').getVerticesData('position');
			return actual.length === expected.length && actual.every((v, i) => Math.fround(v) === Math.fround(expected[i]));
		}), true, 'the worker and synchronous room surfaces agree');
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});

test('a blocked room worker still lets Babylon render and accept authoritative input', { timeout: 60_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const page = await h.browser.newPage();
		const errors = [];
		page.on('pageerror', error => errors.push(error.message));
		await page.route('**/mobpit/room-worker.ts*', route => route.abort());
		await page.goto(h.url + '/mobpit/?name=NoWorker&zone=pit.23.-6');
		await page.waitForFunction(() => {
			const g = window.mobpit;
			return g?.preparation().unavailable && g.pit.arrival.snapshot()?.status === 'playable';
		});
		assert.equal(await page.evaluate(() => window.mobpit.preparation().memoryHits), 0);
		const before = await page.evaluate(() => window.mobpit.pit.me().fields.x);
		await page.keyboard.down('KeyD');
		try {
			await page.waitForFunction(x => {
				const p = window.mobpit.pit;
				return p.client.authority.replica.get(p.hello().entity)?.fields.x > x + 0.5;
			}, before);
		} finally {
			await page.keyboard.up('KeyD');
		}
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});
