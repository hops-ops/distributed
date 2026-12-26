import assert from 'node:assert/strict';
import test from 'node:test';
import { startBrowserPit } from './helpers/webgpu-browser.mjs';
import { enter, walk } from './helpers/coppercross.mjs';

async function board(page, id, name) {
	await page.waitForFunction(name => window.mobpit.renderer.streetRide() === name, name);
	await page.keyboard.press('KeyF');
	await expectDriver(page, id);
	await page.waitForFunction(id => {
		const sound = window.mobpit.renderer.soundFrame();
		return sound.length === 91 && sound.every(Number.isFinite) && sound[75] === id && sound[76] > 0;
	}, id);
	await page.locator('.field-wheels:not([hidden])').waitFor();
	assert.equal(await page.locator('.field-wheels strong').textContent(), name);
}

async function findOnMap(page, { x, y }, label) {
	await page.keyboard.press('KeyM');
	const map = page.locator('.pit-rooms.chart-open canvas');
	await map.waitFor();
	const player = await page.evaluate(() => {
		const { x, y } = window.mobpit.pit.me().fields;
		return { x, y };
	});
	// The opening scale is three 40 m rooms. Hit the live vehicle itself.
	const box = await map.boundingBox();
	await page.mouse.move(box.x + box.width * (0.5 + (x - player.x) / 120),
		box.y + box.height * (0.5 - (y - player.y) / 120));
	await page.waitForFunction(label => document.querySelector('.chart-key b').textContent === 'Here · ' + label, label);
	await page.keyboard.press('KeyM');
}

async function expectDriver(page, id) {
	await page.waitForFunction(id => {
		const { pit, renderer, client } = window.mobpit;
		const predicted = pit.me()?.fields;
		const snapshot = client.predictor.authoritative();
		return predicted && snapshot && [predicted.drive, snapshot.drive, renderer.streetStats()[4]]
			.every(word => typeof word === 'number' && (word & 255) === id);
	}, id);
}

async function stopAndPark(page) {
	await page.keyboard.up('KeyW');
	await page.keyboard.down('Space');
	try {
		await page.waitForFunction(() => {
			const { pit, client } = window.mobpit;
			return [pit.me()?.fields, client.predictor.authoritative()]
				.every(p => p?.drive && Math.hypot(p.vx, p.vy) < 0.09);
		});
	} finally {
		await page.keyboard.up('Space');
	}
	const { x, y } = await page.evaluate(() => window.mobpit.client.predictor.authoritative());
	await page.keyboard.press('KeyF');
	await expectDriver(page, 0);
	await page.waitForFunction(() => window.mobpit.renderer.soundFrame()[75] === 0);
	await page.locator('.field-wheels').waitFor({ state: 'hidden' });
	return { x, y };
}

async function centre(page) {
	const x = await page.evaluate(() => window.mobpit.pit.me().fields.x);
	if (Math.abs(x) > 4) await walk(page, x, 0);
	await walk(page, 0, 0);
}

test('a car crosses a live boundary and a second driver takes the parked car', { timeout: 130_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await enter(h, 'Northbound');
		await page.waitForFunction(() => {
			const [parked, drivers, people, moving, , outfits, dressed] = window.mobpit.renderer.streetStats();
			return parked >= 7 && drivers === 0 && people >= 8 && moving && outfits >= 7 && dressed >= 6;
		});
		await findOnMap(page, { x: -2.89, y: 6.87 }, 'Inline skates');
		await walk(page, 3.51, 8.68);
		await board(page, 121, 'Car');
		await page.keyboard.press('KeyV');
		await page.waitForFunction(() => window.mobpit.renderer.view() === 'first');
		await page.keyboard.press('KeyV');
		// Deliberately look across the street. Forward stays north.
		await page.evaluate(() => window.mobpit.renderer.setCamera(0, 1.28, 7));
		await page.keyboard.down('KeyW');
		await page.waitForFunction(() => Number(document.querySelector('.field-wheels output')?.textContent) > 8);
		const north = 'pit.20.-59';
		// All selected residents are within 26 m, well inside the avatar
		// detail range even from this offset camera. Check every frame across
		// the origin change, including the first few metres in the new block.
		await page.waitForFunction(room => {
			const { pit, renderer } = window.mobpit;
			const [, , people, , , , dressed] = renderer.streetStats();
			if (dressed !== people) throw Error(`Lost resident rigs during a handoff (${dressed}/${people})`);
			return pit.room() === room && pit.me()?.fields.y > -17;
		}, north);
		const parked = await stopAndPark(page);
		assert.ok(Math.abs(parked.x - 2.06) < 0.05 && parked.y < 0 && parked.y > -18);
		assert.equal(await page.evaluate(() => window.mobpit.client.predictor.active), true);
		// Only the destination has this car now. A fresh browser gets the
		// parked coordinates from the room without a local boarding history.
		const other = await enter(h, 'ReturnTrip', north);
		await findOnMap(other.page, parked, 'Car');
		await centre(other.page);
		await walk(other.page, parked.x - 1.54, parked.y);
		await board(other.page, 121, 'Car');
		await other.page.keyboard.down('KeyS');
		await other.page.waitForFunction(() => window.mobpit.client.predictor.authoritative()?.vy < -0.75);
		await other.page.keyboard.up('KeyS');
		await stopAndPark(other.page);
		assert.deepEqual([...errors, ...other.errors], []);
	} finally {
		await h.stop();
	}
});

test('every other market ride accelerates, brakes and returns to the street', { timeout: 200_000 }, async () => {
	const h = await startBrowserPit();
	try {
		for (const [id, kind, x, y] of [
			[122, 'Truck', -10.60, 0.51], [123, 'Motorcycle', -1.29, -8.1],
			[124, 'Bicycle', 7.52, -1.5], [125, 'Moped', 13.76, -1.41],
			[126, 'Skateboard', 2.02, -6.90], [127, 'Inline skates', -1.94, 6.87]
		]) {
			const { page, errors } = await enter(h, 'Rider' + id);
			await centre(page);
			await walk(page, x, y);
			await board(page, id, kind);
			await page.keyboard.down('KeyW');
			await page.waitForFunction(id => {
				const p = window.mobpit.client.predictor.authoritative();
				return (p?.drive & 255) === id && Math.hypot(p.vx, p.vy) > 1.1;
			}, id);
			await stopAndPark(page);
			assert.deepEqual(errors, [], kind);
			await page.close();
		}
	} finally {
		await h.stop();
	}
});

test('standard pad meters throttle while steering, reverses and parks on the server', { timeout: 75_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await enter(h, 'Pedals');
		await walk(page, 3.51, 8.68);
		await page.waitForFunction(() => window.mobpit.renderer.streetRide() === 'Car');
		const pad = (steer, pressed) => page.evaluate(([steer, pressed]) => {
			const buttons = Array.from({ length: 17 }, (_, i) => ({
				pressed: (pressed[i] ?? 0) > 0.5, value: pressed[i] ?? 0
			}));
			const pad = { index: 0, id: 'test', connected: true, mapping: 'standard', axes: [steer, 0, 0, 0], buttons };
			Object.defineProperty(navigator, 'getGamepads', { configurable: true, value: () => [pad] });
		}, [steer, pressed]);
		await pad(0, { 3: 1 });
		await expectDriver(page, 121);
		await page.locator('.wheel-keys').filter({ hasText: 'RT LT' }).waitFor();
		await pad(-0.31, { 7: 0.55 });
		await page.waitForFunction(() => {
			const p = window.mobpit.client.predictor.authoritative();
			return p?.vy > 1.25 && p.vx < -0.08 && ((p.drive << 3) >> 25) > 12;
		});
		await pad(0, { 6: 0.85 });
		await page.waitForFunction(() => window.mobpit.client.predictor.authoritative()?.vy < -0.5);
		await pad(0, { 2: 1 });
		await page.waitForFunction(() => {
			const p = window.mobpit.client.predictor.authoritative();
			return p?.drive && Math.hypot(p.vx, p.vy) < 0.1 && (p.drive & (1 << 29));
		});
		await page.locator('.field-use').filter({ hasText: 'Y Get out' }).waitFor();
		await pad(0, { 3: 1 });
		await page.waitForFunction(() => window.mobpit.client.predictor.authoritative()?.drive === 0);
		await pad(0, {});
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});
