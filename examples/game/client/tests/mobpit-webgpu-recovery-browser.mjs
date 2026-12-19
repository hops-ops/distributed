import assert from 'node:assert/strict';
import { test } from 'node:test';

import { PIT_RULES } from '../src/generated/mobpit/index.ts';
import { openPit, startBrowserPit } from './helpers/webgpu-browser.mjs';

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

async function webglReady(page, harness, expectedZone, principal) {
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
				await page.goto(`${h.url}/mobpit/webgpu/?${new URLSearchParams({ name: 'StartupRecovery', zone, ...options })}`, { waitUntil: 'commit' });
				await webglReady(page, h, zone, principal);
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
				await page.evaluate(() => {
					window.mobpit.renderer.setFocus = () => { throw new Error('Scene update failed'); };
				});
				await webglReady(page, h, zone, principal);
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
				// The seeded colonnades have an open east-west lane at y=0.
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
