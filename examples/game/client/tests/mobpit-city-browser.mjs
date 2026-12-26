import assert from 'node:assert/strict';
import test from 'node:test';
import { openPit, startBrowserPit } from './helpers/webgpu-browser.mjs';

const market = 'pit.20.-60';
const conditions = { world: 'habitats', season: 'summer', weather: 'clear', hour: '16.5' };

async function enter(h, name) {
	const guest = await openPit(h, 'webgpu', name, market, conditions,
		page => page.setViewportSize({ width: 800, height: 450 }));
	const { page } = guest;
	await page.waitForFunction(() => {
		const { pit, renderer } = window.mobpit;
		return pit.arrival.snapshot()?.status === 'playable' && renderer.landscapeStats()[0] > 0;
	});
	assert.match(await page.evaluate(() => window.mobpit.renderer.info()), /three-rs-wasm.*WebGPU/i);
	if (await page.locator('dialog.vr').isVisible()) await page.keyboard.press('Escape');
	return guest;
}

function damage() {
	const { client, pit } = window.mobpit;
	const room = client.render().find(e => e.kind === 4 && e.zoneId === pit.room());
	const bytes = room?.fields.city_damage;
	return bytes?.some(v => v !== 0) ? Array.from(bytes) : undefined;
}

// Steer with ordinary movement. The test never writes a position or injects
// damage. The streamed room, predictor and renderer must agree on the route.
async function walk(page, x, y, z) {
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
	// Check the latest server snapshot too. A prediction which walks through
	// an intact wall or misses a stair will be corrected on reconciliation.
	await page.waitForFunction(([x, y, z]) => {
		const { pit, client } = window.mobpit;
		return [pit.me()?.fields, client.predictor?.authoritative()].every(p =>
			p && Math.hypot(p.x - x, p.y - y) < 0.64 && Math.abs(p.z - z) < 0.05);
	}, [x, y, z], { timeout: 6000 });
}

test('Coppercross shares a new entrance, upstairs route and collapse with a late arrival', { timeout: 120_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await enter(h, 'Builder');

		// Walk into the stone bay west of the compass, well clear of the door.
		await walk(page, 8.75, 2, 0);
		await page.evaluate(() => window.mobpit.renderer.setCamera(-Math.PI / 2, 1.42, 4.6));
		await page.keyboard.down('KeyW');
		try {
			await page.waitForFunction(() => {
				const p = window.mobpit.pit.me().fields;
				return p.y > 4.51 && p.y < 4.69 && Math.abs(p.vy) < 0.01;
			});
			await page.keyboard.press('KeyR');
			await page.waitForFunction(damage);
			assert.ok(await page.evaluate(() => window.mobpit.pit.me().fields.y < 5));
			await page.keyboard.down('Space');
			await page.waitForFunction(() => window.mobpit.pit.me().fields.y > 6.6);
		} finally {
			await page.keyboard.up('Space');
			await page.keyboard.up('KeyW');
		}

		// Ascend the short west flight, cross the open gallery and climb
		// the taller east flight in the opposite direction.
		await walk(page, 8.75, 8, 0);
		const map = page.locator('.pit-rooms canvas').first();
		const floor = label => page.waitForFunction(name =>
			document.querySelector('.pit-rooms canvas')?.dataset.floor === name, `Guild Hall · ${label}`);
		await floor('Ground');
		await walk(page, 6.45, 8, 0);
		await walk(page, 6.45, 15.42, 2.52);
		await floor('Gallery');
		await walk(page, 15.71, 15.42, 2.52);
		await walk(page, 15.71, 8.86, 5.64);
		await walk(page, 11, 8.86, 5.64);
		await floor('Floor I');
		await page.keyboard.press('KeyM');
		await page.locator('.pit-rooms.chart-open').waitFor();
		assert.equal(await map.getAttribute('data-floor'), null);
		await page.keyboard.press('Escape');
		await floor('Floor I');
		assert.equal(await page.evaluate(() => window.mobpit.pit.room()), market);
		assert.ok(await page.evaluate(() => window.mobpit.client.predictor.active));
		// A newly admitted player must see and walk through the same bay
		// without firing or swinging, even while the builder is upstairs.
		const visitor = await enter(h, 'Visitor');
		const opening = await page.evaluate(damage);
		assert.ok(opening);
		await visitor.page.waitForFunction(damage);
		assert.deepEqual(await visitor.page.evaluate(damage), opening);
		await walk(visitor.page, 8.75, 2, 0);
		await walk(visitor.page, 8.75, 8, 0);
		// Break the first ceiling from below. The builder must fall, lose
		// the upstairs map and agree with both the server and the visitor.
		await visitor.page.keyboard.press('KeyV');
		await visitor.page.waitForFunction(() => window.mobpit.renderer.view() === 'first');
		await visitor.page.evaluate(() => window.mobpit.renderer.look(0, -512));
		for (let shot = 0; shot < 3; shot++) {
			if (shot) await visitor.page.waitForTimeout(700); // beyond the weapon cooldown
			await visitor.page.keyboard.press('KeyR');
		}
		await page.waitForFunction(() => {
			const { pit, client } = window.mobpit;
			return [pit.me()?.fields, client.predictor?.authoritative()].every(p =>
				p && p.z < 0.04 && p.hp > 0 && Math.hypot(p.x - 11, p.y - 8.86) < 0.8);
		});
		await floor('Ground');
		const collapse = await page.evaluate(damage);
		assert.notDeepEqual(collapse, opening);
		assert.deepEqual(await visitor.page.evaluate(damage), collapse);
		assert.deepEqual([...errors, ...visitor.errors], []);
	} finally {
		await h.stop();
	}
});
