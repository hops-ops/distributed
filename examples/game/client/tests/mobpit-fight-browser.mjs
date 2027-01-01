// Real zone, actual accepted combat inputs, both Vesper actors on WebGPU.
import assert from 'node:assert/strict';
import test from 'node:test';
import { ARENA, isFight } from '#mobpit';
import { delayRoomAdmission, openPit, startBrowserPit } from './helpers/webgpu-browser.mjs';

const arena = ARENA.nearest;
const match = (page, mode) => page.waitForFunction(m => window.mobpit.fight()?.mode === m, mode);
const action = (page, move) => page.waitForFunction(name => window.mobpit.fight()?.action[0] === name, move);
const keys = async (page, chord) => {
	for (const code of chord) await page.keyboard.down(code);
	for (const code of chord.toReversed()) await page.keyboard.up(code);
};
const button = (page, name) => page.locator('.fight-options [data-action=' + name + ']').click();
const waitForExit = page => page.waitForFunction(() => !window.mobpit.fight() && !document.body.classList.contains('in-fight'));

function addController(page) {
	return page.addInitScript(() => {
		window.contacts = [];
		const pad = { vibrationActuator: { playEffect: async (kind, effect) => window.contacts.push([kind, effect.duration]) },
			id: 'Xbox test pad', index: 0, mapping: 'standard', connected: true, axes: [0, 0, 0, 0],
			buttons: Array.from({ length: 17 }, () => ({ value: 0, pressed: false, touched: false })) };
		Object.defineProperty(navigator, 'getGamepads', { value: () => [pad] });
		window.setController = (buttons, y, right = 0) => {
			pad.axes[1] = y;
			pad.axes[2] = right;
			pad.buttons.forEach((button, index) => {
				button.value = Number(button.pressed = button.touched = buttons.includes(index));
			});
		};
	});
}

// Span an actual display read, even on the software adapter.
const press = (page, buttons, y = 0, right = 0) => page.evaluate(async ([buttons, y, right]) => {
	window.setController(buttons, y, right);
	await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
	window.setController([], 0);
	await new Promise(resolve => requestAnimationFrame(resolve));
}, [buttons, y, right]);

test('in-room wrestling takes keyboard and standard pad presses, survives a spectator join and hands control back', { timeout: 150_000 }, async t => {
	const h = await startBrowserPit();
	t.after(() => h.stop());
	const downloads = [];
	const { page, errors } = await openPit(h, 'webgpu', 'Kael', arena, { fight: 'spar', world: 'grid' }, async p => {
		p.on('request', r => { if (r.url().includes('sparring/poses.bin')) downloads.push(r.url()); });
		await addController(p);
		await delayRoomAdmission(p, arena, 640, { onDemand: true });
	});
	await match(page, 2);
	assert.deepEqual(await page.evaluate(() => Array.from(window.mobpit.renderer.avatarStats().slice(0, 3))), [2, 1, 1]);
	assert.equal(await page.evaluate(() => window.mobpit.fight().tick), 0);
	await page.keyboard.press('l');
	await keys(page, ['w', 'k']);
	await action(page, 'Slam');
	await page.waitForFunction(() => window.mobpit.fight()?.event.kind === 'Landed');
	assert.deepEqual(await page.evaluate(() => window.mobpit.fight().health), [100, 72]);
	await page.keyboard.press('l');
	await action(page, 'Mount');
	await page.keyboard.press('j');
	await action(page, 'Ground');
	await page.waitForFunction(() => window.mobpit.fight()?.event.action === 'Ground');
	assert.equal(await page.evaluate(() => window.mobpit.pit.me().fields.hp), 100);

	// Browse the options without feeding a camera toggle or a movement
	// button into the next session. A held flick must move exactly once.
	await press(page, [], 0, 1);
	assert.equal(await page.locator('.pad-focus').getAttribute('data-action'), 'practice');
	await press(page, [11]);
	await match(page, 0);
	assert.equal(await page.evaluate(() => window.mobpit.renderer.view()), 'third');
	await button(page, 'sound');
	await page.waitForFunction(() => window.mobpit.firearms().audio);
	const originalCues = await page.evaluate(() => window.mobpit.firearms().cues);
	// Batch the updates around hand contact. Receiving the first closed
	// grip several ticks late still produces one click and a light pulse.
	await page.evaluate(() => window.holdRoomUpdates());
	await press(page, [1]); // B
	await action(page, 'Clinch');
	await press(page, [0], -1); // Up + A
	await action(page, 'Slam');
	await page.waitForFunction(() => window.mobpit.fight()?.event.kind === 'Landed');
	await action(page, 'Rise');
	// One grip, one landing, no extra cues while replaying recent ticks.
	assert.deepEqual(await page.evaluate(() => window.contacts), [['dual-rumble', 70], ['dual-rumble', 160]]);
	assert.equal(await page.evaluate(() => window.mobpit.firearms().cues), originalCues + 2);
	await button(page, 'sound');
	await page.keyboard.press('r');
	await page.waitForFunction(() => window.mobpit.fight()?.tick === 0);
	await press(page, [1]);
	await press(page, [1]);
	await action(page, 'Whip');
	await page.keyboard.press('r');
	await page.waitForFunction(() => window.mobpit.fight()?.tick === 0);
	await keys(page, ['s', 'l']);
	await action(page, 'Control');
	await page.keyboard.press('j');
	await action(page, 'Ground');

	await page.keyboard.press('r');
	await page.waitForFunction(() => window.mobpit.fight()?.tick === 0);
	const guard = page.locator('.fight-keys button').filter({ hasText: 'Reverse' });
	const point = await guard.boundingBox();
	await page.mouse.move(point.x + 4, point.y + 4);
	await page.mouse.down();
	await action(page, 'Slip');
	await page.mouse.up();

	await button(page, 'counter');
	await match(page, 1);
	await page.waitForFunction(() => document.querySelector('.fight-prompt')?.innerText === 'Reverse now');
	await page.keyboard.press('u');
	await page.waitForFunction(() => window.mobpit.fight()?.event.kind === 'Parried');
	await page.keyboard.press('g');
	await page.waitForFunction(() => window.mobpit.fight()?.armed);
	await page.keyboard.press('k');
	await action(page, 'Cleave');
	await page.keyboard.down('u');
	await action(page, 'Cover');
	await page.keyboard.up('u');
	await action(page, 'Ready');
	assert.equal(await page.evaluate(() => window.mobpit.fight().event.serial), 0);
	await press(page, [7, 2]); // RT + X
	await page.waitForFunction(() => window.mobpit.fight()?.event.kind === 'Landed');
	assert.equal(await page.evaluate(() => window.mobpit.fight().event.action), 'Cleave');
	assert.equal(downloads.length, 1);

	// A newcomer sees the same room pair without taking either role.
	const other = await openPit(h, 'webgpu', 'Lyra', arena, { world: 'grid', cull: '0' });
	await other.page.waitForFunction(() => window.mobpit.renderer.avatarStats()[0] === 3);
	assert.equal(await other.page.evaluate(() => window.mobpit.fight()), undefined);
	const kinds = await other.page.evaluate(() => window.mobpit.client.authority.replica.entities().map(e => ({ kind: e.kind })));
	assert.equal(kinds.filter(isFight).length, 1);
	await page.bringToFront();
	await page.keyboard.press('Tab');
	await waitForExit(page);
	await other.page.waitForFunction(() => window.mobpit.renderer.avatarStats()[0] === 2);
	const start = await page.evaluate(() => window.mobpit.pit.me().fields.x);
	await page.keyboard.down('d');
	await page.waitForFunction(x => Math.abs(window.mobpit.pit.me().fields.x - x) > 0.1, start);
	await page.keyboard.up('d');
	assert.deepEqual([...errors, ...other.errors], []);
});

test('a failed motion download gives first person back and a retry starts a clean round', { timeout: 90_000 }, async t => {
	const h = await startBrowserPit();
	t.after(() => h.stop());
	const { page, errors } = await openPit(h, 'webgpu', 'Kael', arena, { world: 'grid' }, p =>
		p.route('**/sparring/poses.bin*', route => route.fulfill({ status: 503 }), { times: 1 }));
	await page.locator('button.fight-enter').waitFor();
	await page.keyboard.press('v');
	const view = () => page.evaluate(() => window.mobpit.renderer.view());
	assert.equal(await view(), 'first');
	await page.keyboard.press('Tab');
	await page.locator('.fight-note').filter({ hasText: 'Could not load' }).waitFor();
	assert.equal(await view(), 'first');
	await page.keyboard.press('Tab');
	await match(page, 2);
	assert.equal(await view(), 'third');
	assert.equal(await page.evaluate(() => window.mobpit.fight().tick), 0);
	await page.keyboard.press('Escape');
	await waitForExit(page);
	assert.equal(await view(), 'first');
	assert.deepEqual(errors, []);
});

test('a live wave uses the same fists and records a room kill before the next focus', { timeout: 120_000 }, async t => {
	const h = await startBrowserPit();
	t.after(() => h.stop());
	const { page, errors } = await openPit(h, 'webgpu', 'Lyra', arena, { fight: 'spar', world: 'habitats', weather: 'clear', hour: '16' });
	await match(page, 2);
	await page.keyboard.press('Enter');
	await match(page, 4);
	// The room closes the last few metres and must remember the throw
	// chosen during the approach, before the grapple makes contact.
	await page.waitForFunction(() => window.mobpit.fight()?.gap < 4150);
	await page.keyboard.press('l');
	await keys(page, ['w', 'k']);
	await action(page, 'Slam');
	const statuses = await page.evaluate(async () => {
		const seen = new Set();
		const until = performance.now() + 25_000;
		while (performance.now() < until) {
			const state = window.mobpit.fight();
			if (state?.mode === 4) {
				seen.add(state.action[0]);
				if (state.action[0] === 'Ready') {
					for (const type of ['keydown', 'keyup']) document.body.dispatchEvent(new KeyboardEvent(type, { key: 'k', code: 'KeyK', bubbles: true }));
				}
				if (state.winner === 0 && !state.health[1]) break;
			}
			await new Promise(resolve => setTimeout(resolve, 65));
		}
		return { actions: [...seen], winner: window.mobpit.fight()?.winner, kills: window.mobpit.client.authority.replica.entities().find(e => e.fields.run !== undefined)?.fields.kills };
	});
	assert.ok(statuses.actions.includes('Uppercut'), JSON.stringify(statuses));
	assert.equal(statuses.winner, 0);
	assert.equal(statuses.kills, 1);
	// The first frame after the room releases the defeated raider may
	// still be waiting on the next claim. Keep the close camera and HUD.
	const transition = await page.waitForFunction(() => {
		if (window.mobpit.fight()?.winner === 0) return;
		return { focused: document.body.classList.contains('in-fight') };
	});
	assert.equal((await transition.jsonValue()).focused, true);
	await page.waitForFunction(() => {
		const s = window.mobpit.fight();
		return s?.mode === 4 && s.winner === null && s.health[1] > 0;
	});
	await page.keyboard.press('Escape');
	await waitForExit(page);
	assert.deepEqual(errors, []);
});
