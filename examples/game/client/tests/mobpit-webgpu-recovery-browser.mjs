import assert from 'node:assert/strict';
import { test } from 'node:test';

import { PIT_RULES } from '../src/generated/mobpit/index.ts';
import { openPit, picture, startBrowserPit } from './helpers/webgpu-browser.mjs';

const zone = 'pit.23.-6';
const options = { player: 'recovery', debug: '0', admin: 'private-admin', ticket: 'private-ticket', guest: 'private-guest' };

/** Record only top-level navigations, to prove a failure made one transition. */
function navigations(page) {
	const paths = [];
	page.on('framenavigated', (frame) => {
		if (frame === page.mainFrame()) paths.push(new URL(frame.url()).pathname);
	});
	return paths;
}

async function webglReady(page, harness, expectedZone, principal, aim) {
	await page.waitForURL((url) => url.origin === harness.url && url.pathname === '/mobpit/', { timeout: 30_000 });
	await page.waitForFunction(
		(zone) => {
			const g = window.mobpit;
			return g?.pit.room() === zone && g.pit.hello() && g.pit.me()?.predicted && g.scene?.getActiveIndices() > 0 && g.pit.arrival.snapshot()?.status === 'playable';
		},
		expectedZone,
		{ timeout: 30_000 }
	);
	const url = new URL(page.url());
	assert.equal(url.origin, harness.url);
	assert.equal(url.searchParams.get('zone'), expectedZone);
	for (const [key, value] of Object.entries(options)) {
		if (key === 'player' || key === 'debug') assert.equal(url.searchParams.get(key), value);
		else assert.ok(!url.searchParams.has(key), `${key} must not travel in the fallback URL`);
	}
	assert.equal(await page.evaluate(() => window.mobpit.api.last.principal), principal, 'same signed guest identity');
	assert.ok(await page.evaluate(() => {
		const canvas = document.querySelector('#stage');
		return Boolean(canvas.getContext('webgl2') || canvas.getContext('webgl'));
	}), 'real WebGL context');

	// Rendering continues, and the fallback responds to camera and firing input.
	const before = await page.evaluate(() => ({ frame: window.mobpit.scene.getFrameId(), camera: window.mobpit.scene.activeCamera.name }));
	if (aim) {
		assert.equal(before.camera, 'eye');
		const actual = await page.evaluate(() => {
			const { x, y } = window.mobpit.scene.activeCamera.rotation;
			return [Math.PI / 2 - y, -x];
		});
		assert.ok(aim.every((value, i) => Math.abs(value - actual[i]) < 1e-5), JSON.stringify({ aim, actual }));
	}
	await page.keyboard.press('KeyV');
	await page.waitForFunction((before) => {
		const { scene } = window.mobpit;
		return scene.getFrameId() > before.frame && scene.activeCamera.name !== before.camera;
	}, before);
	await page.keyboard.press('KeyV');
	// Mob Pit ignores fire requests during the initial weapon cooldown.
	await page.waitForFunction(ms => performance.now() >= ms, PIT_RULES.fireCooldown * 1000 / 30);
	await page.keyboard.press('KeyR');
	await page.waitForFunction(() => window.mobpit.pit.rangedStats.resolved > 0, null, { timeout: 15_000 });
	assert.equal(new URL(page.url()).pathname, '/mobpit/');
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

test('Mob Pit recovers to WebGL after startup or runtime WebGPU failure', { timeout: 240_000 }, async (t) => {
	const h = await startBrowserPit();
	try {
		await t.test('renderer asset fails to load; previous player resumes', async () => {
			const { page, errors } = await openPit(h, 'babylon', 'StartupRecovery', zone, options);
			try {
				const principal = await page.evaluate(() => window.mobpit.api.last.principal);
				const paths = navigations(page);
				await page.route('**/mobpit-renderer/mobpit_renderer.js', (route) => route.abort());
				await page.goto(`${h.url}/mobpit/webgpu/?${new URLSearchParams({ name: 'StartupRecovery', zone, toward: 'east', ...options })}`, { waitUntil: 'commit' });
				await webglReady(page, h, zone, principal);
				assert.equal(new URL(page.url()).searchParams.get('toward'), 'east');
				assert.ok(await page.evaluate(() => -Math.cos(window.mobpit.cameraState()[0]) > 0.9));
				assert.deepEqual(paths, ['/mobpit/webgpu/', '/mobpit/']);
				assert.deepEqual(errors, []);
			} finally {
				await page.close();
			}
		});

		await t.test('exception before rendering the frame; current player resumes', async () => {
			const { page, errors } = await openPit(h, 'webgpu', 'FrameRecovery', zone, options);
			try {
				const principal = await gpuReady(page);
				const paths = navigations(page);
				await websocketCleanup(page);
				// A scene update outside the old sync/render try/catch fails.
				const aim = await page.evaluate(() => {
					const { renderer } = window.mobpit;
					renderer.setView('first');
					renderer.look(175, -88);
					renderer.setFocus = () => { throw new Error('Scene update failed'); };
					return [renderer.aimYaw(), renderer.aimPitch()];
				});
				await webglReady(page, h, zone, principal, aim);
				await assertClosedOnce(page);
				assert.deepEqual(paths, ['/mobpit/']);
				assert.deepEqual(errors, []);
			} finally {
				await page.close();
			}
		});

		await t.test('actual GPU device loss after a doorway handoff; new room resumes', async () => {
			const { page, errors } = await openPit(h, 'webgpu', 'DeviceRecovery', zone, options);
			try {
				const principal = await gpuReady(page);
				const position = () => page.evaluate(() => window.mobpit.pit.me().fields.y);
				// The seeded coastal rooms have an open east-west lane at y=0.
				const deadline = Date.now() + 10_000;
				while (Math.abs(await position()) > 0.55 && Date.now() < deadline) {
					const key = (await position()) > 0 ? 'KeyS' : 'KeyW';
					await page.keyboard.down(key);
					await page.waitForTimeout(100);
					await page.keyboard.up(key);
				}
				assert.ok(Math.abs(await position()) <= 1.5, 'aligned with the doorway');
				const target = 'pit.24.-6';
				await page.keyboard.down('KeyD');
				try {
					await page.waitForFunction((zone) => {
						const p = window.mobpit.pit;
						const arrival = p.arrival.snapshot();
						return p.room() === zone && p.client.predictor?.active && arrival.kind === 'handoff' &&
							arrival.destination === zone && arrival.status === 'playable';
					}, target, { timeout: 30_000 });
				} finally {
					await page.keyboard.up('KeyD');
				}
				const paths = navigations(page);
				await websocketCleanup(page);
				await page.evaluate(() => {
					const context = document.querySelector('#stage').getContext('webgpu');
					context.getConfiguration().device.destroy();
				});
				await webglReady(page, h, target, principal);
				await assertClosedOnce(page);
				assert.deepEqual(paths, ['/mobpit/']);
				assert.deepEqual(errors, []);
			} finally {
				await page.close();
			}
		});

		await t.test('normal navigation closes the WebGPU client without a fallback', async () => {
			const { page, errors } = await openPit(h, 'webgpu', 'NormalTeardown', zone, options);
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
		const { page, errors } = await openPit(h, 'webgpu', 'FissureWalker', zone, {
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
		assert.equal(new URL(page.url()).pathname, '/mobpit/webgpu/');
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
