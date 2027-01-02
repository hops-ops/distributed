import assert from 'node:assert/strict';
import { test } from 'node:test';

import { openPit, picture, startBrowserPit } from './helpers/webgpu-browser.mjs';

const zone = 'pit.23.-6';
const options = { world: 'grid' };

/** Record only top-level navigations, to catch unexpected redirects. */
function navigations(page) {
	const paths = [];
	page.on('framenavigated', (frame) => {
		if (frame === page.mainFrame()) paths.push(new URL(frame.url()).pathname);
	});
	return paths;
}

async function gpuReady(page) {
	await page.waitForFunction(() => window.mobpit?.renderer?.triangles() > 0 && window.mobpit.pit.me()?.predicted && window.mobpit.pit.arrival.snapshot()?.status === 'playable');
	assert.ok(await page.evaluate(() => {
		const { renderer, pit } = window.mobpit;
		const at = pit.position();
		return renderer.project(at.x, pit.me().fields.z + 1.2, at.y).length === 2;
	}), 'the initial playable frame has the player in view');
	return page.evaluate(() => window.mobpit.api.last.principal);
}

async function websocketCleanup(page) {
	// Wrap the existing SDK close operation inside the test and observe it
	// across the document navigation. This verifies explicit teardown in
	// addition to the browser's automatic socket cleanup on unload.
	await page.evaluate(() => {
		const { client } = window.mobpit;
		const close = client.close.bind(client);
		client.close = () => {
			sessionStorage.setItem('recovery.test.clientClosed', String(Number(sessionStorage.getItem('recovery.test.clientClosed') ?? '0') + 1));
			close();
		};
	});
}

async function assertClosedOnce(page) {
	assert.equal(await page.evaluate(() => sessionStorage.getItem('recovery.test.clientClosed')), '1');
}

test('WebGPU failure closes the client without changing pages', { timeout: 240_000 }, async (t) => {
	const h = await startBrowserPit();
	try {
		await t.test('device loss stops the session once', async () => {
			const { page, errors } = await openPit(h, 'DeviceLoss', zone, options);
			await gpuReady(page);
			const paths = navigations(page);
			await websocketCleanup(page);
			await page.evaluate(() => document.querySelector('#stage').getContext('webgpu').getConfiguration().device.destroy());
			await page.locator('#webgpu-status').waitFor();
			assert.match(await page.locator('#webgpu-status').innerText(), /WebGPU.*Reload/);
			await assertClosedOnce(page);
			assert.deepEqual(paths, []);
			assert.deepEqual(errors, []);
			await page.close();
		});

		await t.test('normal navigation closes the WebGPU client without a fallback', async () => {
			const { page, errors } = await openPit(h, 'NormalTeardown', zone, options);
			try {
				await gpuReady(page);
				const paths = navigations(page);
				await websocketCleanup(page);
				await page.goto(h.url);
				await assertClosedOnce(page);
				assert.deepEqual(paths, ['/']);
				assert.deepEqual(errors, []);
			} finally {
				await page.close();
			}
		});
	} finally {
		await h.stop();
	}
});

test('WebGPU renders incandescent fissures below the grounded player', { timeout: 90_000 }, async () => {
	const h = await startBrowserPit();
	const zone = 'pit.-6.0';
	try {
		const { page, errors } = await openPit(h, 'FissureWalker', zone, {
			world: 'habitats', toward: 'west', weather: 'clear', hour: '18.8'
		});
		await gpuReady(page);
		await page.waitForFunction(() => window.mobpit.renderer.forwardX() < -0.9 && window.mobpit.renderer.habitatRooms() > 0);
		await page.keyboard.down('KeyW');
		try {
			await page.waitForFunction(() => window.mobpit.pit.me().fields.x <= -10.5, null, { timeout: 15_000 });
		} finally {
			await page.keyboard.up('KeyW');
		}
		await page.waitForFunction(() => {
			const p = window.mobpit.pit.me().fields;
			return p.air === 0 && Math.hypot(p.vx, p.vy) < 0.1;
		});
		const position = await page.evaluate(() => window.mobpit.pit.me().fields);
		assert.ok(!position.dead && position.z > -1, 'alive and supported on the bed beside the fissure');
		await page.keyboard.press('KeyH');
		const previous = await page.evaluate(() => {
			const g = window.mobpit;
			g.setCamera(g.cameraState()[0], 0.45, 12);
			return g.feel().pacing.submitted;
		});
		// project() uses the last rendered view. A busy GPU can skip both
		// animation callbacks after setCamera, leaving the old projection.
		await page.waitForFunction(previous => {
			const { submitted, inFlight } = window.mobpit.feel().pacing;
			return submitted - inFlight >= previous + 2;
		}, previous);
		// Sample along the seeded western trench at the elevation of its molten
		// sheet. Wide coverage along the channel excludes individual braziers,
		// short-lived combat effects and the nearby sunset-lit ground.
		const sections = await page.evaluate(() => {
			const { pit, renderer } = window.mobpit;
			const hello = pit.hello();
			const p = pit.me().fields;
			const at = pit.position();
			const { holes } = pit.pures.pitRoom({ seed: hello.seed, x: hello.roomX, y: hello.roomY });
			const cut = holes.find(h => h.x1 < p.x && h.y1 - h.y0 > h.x1 - h.x0);
			if (!cut) throw new Error('Western trench missing from seeded room');
			const sections = [];
			for (let offset = -3; offset <= 3; offset++) {
				const points = [];
				for (let along = -4; along <= 4; along++) {
					for (let across = 3; across <= 17; across++) {
						const x = at.x - p.x + cut.x0 + (cut.x1 - cut.x0) * across / 20;
						const y = at.y + 2 * offset + along / 5;
						const point = Array.from(renderer.project(x, -1.65, y));
						if (point.length === 2) points.push(point);
					}
				}
				sections.push(points);
			}
			return sections;
		});
		const capture = await picture(page);
		const coverage = await page.evaluate(async ({ image, sections }) => {
			const bitmap = await createImageBitmap(await (await fetch(`data:image/png;base64,${image}`)).blob());
			const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
			const ctx = canvas.getContext('2d');
			ctx.drawImage(bitmap, 0, 0);
			bitmap.close();
			const data = ctx.getImageData(0, 0, canvas.width, canvas.height).data;
			return sections.map(points => {
				let hot = 0;
				let visible = 0;
				for (const [px, py] of points) {
					const x = Math.round(px);
					const y = Math.round(py);
					if (x < 0 || x >= canvas.width || y < 0 || y >= canvas.height) continue;
					visible++;
					const i = 4 * (y * canvas.width + x);
					const [r, g, b] = data.subarray(i, i + 3);
					if (r > 170 && r - g > 55 && r - b > 120) hot++;
				}
				return { hot, visible };
			});
		}, { image: capture.toString('base64'), sections });
		assert.ok(coverage.filter(({ hot, visible }) => visible >= 60 && hot / visible > 0.1).length >= 4, `expected continuous glowing channel, got ${JSON.stringify(coverage)}`);
		assert.equal(await page.evaluate(() => window.mobpit.pit.room()), zone);
		assert.equal(new URL(page.url()).pathname, '/mobpit/');
		assert.ok(await page.evaluate(() => {
			const { renderer, pit } = window.mobpit;
			const p = pit.me().fields;
			return renderer.triangles() > 0 && pit.arrival.snapshot().status === 'playable' && !p.dead && p.air === 0 && p.z > -1;
		}), 'WebGPU remains playable and the player stays grounded');
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});
