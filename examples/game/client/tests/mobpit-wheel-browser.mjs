// The weapon wheel, the sprint and the rocket launcher on a controller: the real page
// and the room that decides. Only the gamepad is made up.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { BUTTON } from '../src/generated/mobpit/index.ts';
import { openPit, startBrowserPit } from './helpers/webgpu-browser.mjs';

const [RT, LB, RB, L3, RIGHT] = [7, 4, 5, 10, 15];

async function plug(page) {
	await page.evaluate(() => {
		const pad = {
			connected: true, mapping: 'standard', id: 'Test controller', index: 0, axes: [0, 0, 0, 0],
			buttons: Array.from({ length: 17 }, () => ({ pressed: false, value: 0 }))
		};
		Object.defineProperty(navigator, 'getGamepads', { configurable: true, value: () => [pad] });
		const { client, pit } = window.mobpit;
		const sent = [], bursts = [];
		const send = client.sendInput.bind(client);
		client.sendInput = (input, ...rest) => {
			sent.push(input.buttons);
			return send(input, ...rest);
		};
		pit.on('blast', (b) => bursts.push(b));
		window.test = { pad, sent, bursts };
	});
}
/** Set sticks and buttons, and let the page and the room see it for a few commands. */
async function pad(page, { axes, down = [], up = [] }, commands = 4) {
	const from = await page.evaluate(({ axes, down, up }) => {
		const { pad, sent } = window.test;
		if (axes) pad.axes = axes;
		for (const i of down) pad.buttons[i] = { pressed: true, value: 1 };
		for (const i of up) pad.buttons[i] = { pressed: false, value: 0 };
		return sent.length;
	}, { axes, down, up });
	await page.waitForFunction((n) => window.test.sent.length >= n, from + commands);
	return page.evaluate((n) => window.test.sent.slice(n), from);
}
const look = (page) => page.evaluate(() => [window.mobpit.renderer.aimYaw(), window.mobpit.renderer.aimPitch()]);
const wheel = (page) => page.evaluate(() => {
	const el = document.querySelector('.wheel');
	return el.hidden ? null : [el.querySelector('.wheel-hub small').textContent, el.querySelector('.wheel-hub b').textContent];
});
const hand = (page) => page.evaluate(() => window.mobpit.firearms().id ?? document.querySelector('.wheel-chip:not([hidden]) span')?.textContent);

test('a controller sprints, and takes a charge and the rocket launcher from the wheel', { timeout: 240_000 }, async () => {
	const server = await startBrowserPit();
	try {
		const { page, errors } = await openPit(server, 'Gunner', 'pit.0.0', { world: 'grid', explore: '1', debug: '0' });
		await page.waitForFunction(() => window.mobpit.pit.arrival.snapshot()?.status === 'playable', null, { timeout: 60_000 });
		await plug(page);
		await pad(page, {});

		// A click of the left stick runs for as long as the stick leans. Back and
		// forth, as a busy machine walks further between two commands of this test.
		const pace = () => page.evaluate(() => { const { vx, vy } = window.mobpit.pit.me().fields; return Math.hypot(vx, vy); });
		await pad(page, { axes: [0, -1, 0, 0] }, 12);
		const walk = await pace();
		await pad(page, { axes: [0, 1, 0, 0], down: [L3] });
		await pad(page, { up: [L3] }, 12);
		const run = await pace();
		assert.ok(walk > 1 && run > walk * 1.2, `${run} m/s after ${walk}`);
		await pad(page, { axes: [0, 0, 0, 0] });
		await pad(page, { axes: [0, -1, 0, 0] }, 12);
		assert.ok((await pace()) < walk * 1.1, 'the run ends in the middle');
		await pad(page, { axes: [0, 0, 0, 0] });

		// A tap of LB does nothing at all.
		const tap = [...await pad(page, { down: [LB] }, 2), ...await pad(page, { up: [LB] })];
		assert.ok(tap.every((b) => !(b & (BUTTON.attack | BUTTON.fire | BUTTON.dash))), `${tap}`);
		assert.deepEqual([await wheel(page), await hand(page)], [null, undefined]);

		// Held, the right stick points instead of looking, and the feet go on.
		await pad(page, { down: [LB] });
		assert.deepEqual(await wheel(page), ['Unarmed', 'Hands and blade']);
		const before = await look(page);
		await pad(page, { axes: [0, 1, -0.7, -0.7] });
		assert.deepEqual(await wheel(page), ['Charges and thrown', 'Small charge']);
		await pad(page, { down: [RIGHT] });
		await pad(page, { up: [RIGHT] });
		assert.deepEqual(await wheel(page), ['Charges and thrown', 'Demolition charge']);
		assert.ok((await pace()) > walk * 0.8);
		// The trigger belongs to the wheel until it has come up again.
		const open = await pad(page, { down: [RT] }, 8);
		const after = await pad(page, { axes: [0, 0, 0, 0], up: [LB] }, 8);
		assert.ok([...open, ...after].every((b) => !(b & BUTTON.fire)), `${open} ${after}`);
		assert.deepEqual(await look(page), before);
		assert.deepEqual([await wheel(page), await hand(page)], [null, 'Demolition charge']);
		await pad(page, { up: [RT] });
		await pad(page, { down: [RT] });
		await page.waitForFunction(() => window.test.bursts.length);
		await pad(page, { up: [RT] });
		assert.ok((await page.evaluate(() => window.test.bursts.splice(0)))[0].size > 3);

		// Building puts the charge away, and what the wheel gives ends building.
		await page.keyboard.press('KeyC');
		await page.waitForFunction(() => !document.querySelector('.build-bar').hidden && document.querySelector('.wheel-chip').hidden);

		// The launcher, and its one rocket.
		await pad(page, { down: [LB], axes: [0, 0, 0.7, 0.7] });
		assert.deepEqual(await wheel(page), ['Heavy', 'DW-84 Longshore']);
		await pad(page, { up: [LB], axes: [0, 0, 0, 0] });
		await page.waitForFunction(() => window.mobpit.firearms().id === 'launcher');
		assert.ok(await page.evaluate(() => document.querySelector('.build-bar').hidden));
		// Across the room: one that leaves it goes up in the next one.
		await page.evaluate(() => {
			const r = window.mobpit.renderer;
			r.look(Math.PI / 0.0025, (r.aimPitch() + 0.12) / 0.0025);
		});
		// It fires once it is on the shoulder. The room counts that in commands. When a
		// busy machine sends few of them, it turns down a rocket that the page let go.
		while (!(await page.evaluate(() => window.test.bursts.length))) {
			await pad(page, { down: [RT] });
			await pad(page, { up: [RT] });
		}
		const [{ size }] = await page.evaluate(() => window.test.bursts);
		assert.ok(size > 1.5 && size < 2, `${size}`);
		// A drawn firearm reserves RB for grenades. Only LB reopens the wheel.
		await pad(page, { down: [RB] }, 2);
		assert.equal(await wheel(page), null);
		await pad(page, { up: [RB] });
		await pad(page, { down: [LB] });
		assert.deepEqual(await wheel(page), ['Heavy', 'DW-84 Longshore']);
		await pad(page, { up: [LB] });
		assert.deepEqual(errors, []);
	} finally {
		await server.stop();
	}
});
