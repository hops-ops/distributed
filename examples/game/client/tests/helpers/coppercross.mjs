import assert from 'node:assert/strict';
import { openPit } from './webgpu-browser.mjs';

export const market = 'pit.20.-60';
const conditions = { world: 'habitats', season: 'summer', weather: 'clear', hour: '16.5' };

export async function enter(h, name, room = market, init, options = {}) {
	const guest = await openPit(h, 'webgpu', name, room, { ...conditions, ...options },
		async page => {
			await page.setViewportSize({ width: 800, height: 450 });
			if (init) await init(page);
		});
	const { page } = guest;
	await page.waitForFunction(() => {
		const { pit, renderer } = window.mobpit;
		return pit.arrival.snapshot()?.status === 'playable' && renderer.landscapeStats()[0] > 0;
	});
	assert.match(await page.evaluate(() => window.mobpit.renderer.info()), /three-rs-wasm.*WebGPU/i);
	if (await page.locator('dialog.vr').isVisible()) await page.keyboard.press('Escape');
	return guest;
}

// Steer with ordinary movement. The test never writes a position or injects
// damage. The streamed room, predictor and renderer must agree on the route.
export async function walk(page, x, y, z = 0) {
	// Key-up can be delayed while a new block is being uploaded. If
	// inertia carries us past a waypoint, turn back and walk the last
	// few centimetres. Still require agreement with the server below.
	for (let attempt = 0; attempt < 3; attempt++) {
		await page.evaluate(([x, y]) => {
			const { pit, renderer } = window.mobpit;
			const p = pit.me().fields;
			renderer.setCamera(Math.atan2(p.y - y, p.x - x), 1.32, 4.2);
		}, [x, y]);
		await page.keyboard.down('KeyW');
		try {
			await page.waitForFunction(([x, y]) => {
				const { pit, renderer } = window.mobpit;
				const p = pit.me()?.fields;
				if (!p) return false;
				const dx = p.x - x, dy = p.y - y;
				renderer.setCamera(Math.atan2(dy, dx), 1.32, 4.2);
				return Math.hypot(dx, dy) < 0.32;
			}, [x, y], { timeout: 12_000 });
		} finally {
			await page.keyboard.up('KeyW');
		}
		// The predictor can stop while the room is still processing the
		// last strides. Let both settle before deciding to stop steering.
		const settled = await page.waitForFunction(([x, y]) => {
			const { pit, client } = window.mobpit;
			const positions = [pit.me()?.fields, client.predictor?.authoritative()];
			if (!positions.every(p => p && Math.hypot(p.vx, p.vy) < 0.05)) return false;
			return { near: positions.every(p => Math.hypot(p.x - x, p.y - y) < 0.58) };
		}, [x, y], { timeout: 6000 });
		const { near } = await settled.jsonValue();
		await settled.dispose();
		if (near) break;
	}
	// Check the latest server snapshot too. A prediction which walks through
	// an intact wall or misses a stair will be corrected on reconciliation.
	await page.waitForFunction(([x, y, z]) => {
		const { pit, client } = window.mobpit;
		return [pit.me()?.fields, client.predictor?.authoritative()].every(p =>
			p && Math.hypot(p.x - x, p.y - y) < 0.64 && Math.abs(p.z - z) < 0.05);
	}, [x, y, z], { timeout: 6000 });
}
