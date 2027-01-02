// The normal Coppercross room with real traffic, city positions and controls.
import assert from 'node:assert/strict';
import test from 'node:test';
import { delayRoomAdmission, openPit, startBrowserPit } from './helpers/webgpu-browser.mjs';
import { market } from './helpers/coppercross.mjs';
import { CUE } from '../src/mobpit/habitat-sound.ts';
import { KIND } from '../src/generated/mobpit/index.ts';

const city = { world: 'habitats', weather: 'clear', hour: '16', season: 'summer' };
const street = page => page.evaluate(() => window.mobpit.fight());
const playable = page => page.waitForFunction(() => {
	const m = window.mobpit, s = m?.fight?.();
	return s?.loaded && s.people.length && m.pit.arrival.snapshot()?.status === 'playable';
}, null, { timeout: 45_000 });
const action = (page, move) => page.waitForFunction(
	name => window.mobpit.fight()?.status?.action[0] === name, move, { timeout: 10_000 });
const position = page => page.evaluate(() => {
	const p = window.mobpit.client.predictor.authoritative();
	return [p.x, p.y];
});

// Use the street clock, never a mocked position. Choose someone close to the
// market corner and turn the camera, just as a player would with the stick.
async function look(page, distance = 3.7, setup = 'walk') {
	await page.waitForFunction(([max, setup]) => {
		const { renderer, pit, fight } = window.mobpit, s = fight();
		const me = pit.me().fields;
		// For the full slam and mount, meet someone arriving at the
		// open crossing. The narrow sidewalk beside the parked cars can
		// legitimately leave room for a grip but no room for a lift.
		const nearby = s.people.filter(p => p.available && p.distance <= max);
		if ((setup === 'switch' || setup === 'handoff') && nearby.length < 2) return false;
		// Choose a close grip while a second person is still in cycling range.
		if (setup === 'handoff') {
			nearby.sort((a, b) => a.distance - b.distance);
			if (nearby[0].distance > 1.55) return false;
		}
		const crossing = setup === 'throw' || setup === 'walkup' || setup === 'strike';
		const p = nearby.find(p => !crossing ||
			Math.max(Math.abs(p.x), Math.abs(p.y)) < 5 &&
			(p.x - me.x) * p.vx + (p.y - me.y) * p.vy <= (setup === 'walkup' ? -0.1 : 0) &&
			(setup === 'throw' || Math.abs(p.z - me.z) < 0.2));
		if (!p) return false;
		renderer.setCameraBearing(Math.atan2(me.y - p.y, me.x - p.x) + 0.42);
		return s.near === p.id;
	}, [distance, setup], { timeout: setup === 'handoff' ? 52_000 : 30_000 });
}

// Observe spatial cues sent to the real AudioWorklet. Return to the
// street with Escape, leaving Tab available to focus a pedestrian.
async function listen(page) {
	await page.evaluate(() => {
		window.fightCues = [];
		const post = MessagePort.prototype.postMessage;
		MessagePort.prototype.postMessage = function (data, ...rest) {
			if (data?.type === 'cue') window.fightCues.push(data);
			return post.call(this, data, ...rest);
		};
	});
	await page.keyboard.press('b');
	await page.locator('#play-tab').click();
	await page.locator('#habitat-controls [name=sound]').check();
	await page.waitForFunction(() => document.querySelector('#habitat-audio-status')?.textContent === '');
	await page.keyboard.press('Escape');
	await page.locator('#play-tab').waitFor({ state: 'hidden' });
}

async function landing(page) {
	const cues = await page.evaluate(() => window.fightCues);
	const floor = cues.filter(cue => cue.id === CUE.fightFloor);
	assert.equal(floor.length, 1);
	assert.ok(cues.some(cue => cue.id === CUE.fightHurt));
	assert.ok(!cues.some(cue => cue.id === CUE.bashHit));
	return floor[0];
}

function addController(page) {
	return page.addInitScript(() => {
		window.contacts = [];
		const pad = { vibrationActuator: { playEffect: async (kind, effect) => window.contacts.push([kind, effect.duration]) },
			id: 'Xbox test pad', index: 0, mapping: 'standard', connected: true, axes: [0, 0, 0, 0],
			buttons: Array.from({ length: 17 }, () => ({ value: 0, pressed: false, touched: false })) };
		window.padReads = 0;
		Object.defineProperty(navigator, 'getGamepads', { value: () => {
			window.padReads++;
			return [pad];
		} });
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
	const sampled = async () => {
		const prior = window.padReads;
		do { await new Promise(resolve => requestAnimationFrame(resolve)); }
		while (window.padReads === prior);
	};
	window.setController(buttons, y, right);
	await sampled();
	window.setController([], 0);
	await sampled();
}, [buttons, y, right]);

test('a walk-up grapple, slam and mount keep both players in the same live street', { timeout: 155_000 }, async t => {
	const h = await startBrowserPit();
	t.after(() => h.stop());
	const page = await h.browser.newPage({ viewport: { width: 1280, height: 800 } });
	const errors = [], downloads = [];
	page.on('pageerror', e => errors.push(e.message));
	page.on('request', r => { if (r.url().includes('sparring/poses.bin')) downloads.push(r.url()); });
	// The direct play link works without a name, explicit zone or mode picker.
	await page.goto(h.url + '/mobpit/?fight=street&weather=clear&hour=16');
	await playable(page);
	assert.equal((await street(page)).zone, market);
	assert.equal((await street(page)).locked, 0);
	assert.equal((await street(page)).status, undefined);
	assert.equal(await page.evaluate(() => window.mobpit.renderer.view()), 'third');
	// A passerby streaming in must not turn the opening view away
	// from the direction the player's body is facing.
	assert.equal(await page.evaluate(() => window.mobpit.renderer.cameraPreset()), 'exploration');
	assert.equal(await page.evaluate(() => window.mobpit.renderer.cameraState()[2]), 1.95);
	assert.ok(await page.evaluate(() => {
		const { renderer, pit } = window.mobpit;
		return Math.cos(renderer.cameraState()[0] - pit.me().fields.face) < -0.999;
	}));
	assert.equal(await page.locator('.fight-options, .fight-enter, .in-fight').count(), 0);
	await listen(page);
	const other = await openPit(await h.newBrowser(), 'Witness', market, city);
	await playable(other.page);
	await listen(other.page);
	// Capture exact authoritative landings even if the spectator's next
	// display frame skips past a short-lived health value.
	await other.page.evaluate(kind => {
		const m = window.mobpit;
		window.witnessLandings = new Set();
		m.client.on('delta', zone => {
			if (zone !== m.client.authority?.zoneId || m.fight().status) return;
			for (const e of m.client.authority.replica.entities()) {
				if (e.kind === kind && e.fields.owner && e.fields.action && e.fields.playback.length && e.fields.hp === 72) {
					window.witnessLandings.add(e.fields.rival);
				}
			}
		});
	}, KIND.fight);
	await page.bringToFront();
	const initial = await position(page);
	// Choose a close, approaching walker with room at the crossing.
	// Do not spend the approach window waiting for the other browser.
	await look(page, 2.25, 'walkup');
	await page.keyboard.press('Tab');
	await page.locator('#street-fight-target[data-locked=true]').waitFor();
	const { locked: focus, status } = await street(page);
	assert.ok(focus > 0);
	assert.equal(status, undefined);
	const seen = other.page.waitForFunction(id => window.witnessLandings.has(id), focus,
		{ polling: 20, timeout: 10_000 });
	// Arm both follow-ups before starting the throw. Inspect the target
	// on the frame offering the tap.
	const tap = code => page.waitForFunction(code => {
		const f = window.mobpit.fight(), s = f.status;
		if (s?.lead !== 0 || (code === 'KeyL' ? s.mount !== false : s.action[0] !== 'Control')) return;
		const target = document.activeElement ?? document.body;
		const key = { code, key: code.at(-1).toLowerCase(), bubbles: true, cancelable: true };
		const handled = !target.dispatchEvent(new KeyboardEvent('keydown', key));
		target.dispatchEvent(new KeyboardEvent('keyup', key));
		return { handled, phase: s.action[0], age: s.age[0], target: f.target };
	}, code, { polling: 10, timeout: 10_000 });
	async function slam() {
		await page.keyboard.press('l');
		await page.keyboard.down('w');
		await page.keyboard.press('k');
		await page.keyboard.up('w');
	}
	const [mount, punch, result] = await Promise.all([
		tap('KeyL'), tap('KeyJ'),
		page.waitForFunction(() => {
			const s = window.mobpit.fight().status;
			if (s?.action[0] === 'Ground' && s.event.action === 'Ground') return s.health;
		}, null, { polling: 10, timeout: 10_000 }),
		seen, slam()
	]);
	for (const [handle, phase] of [[mount, 'Slam'], [punch, 'Control']]) {
		const input = await handle.jsonValue();
		assert.ok(input.handled, JSON.stringify(input));
		assert.equal(input.phase, phase);
		assert.equal(input.target, focus);
	}
	const health = await result.jsonValue();
	assert.equal(health[0], 100);
	assert.ok(health[1] < 72);
	await page.waitForFunction(() => !window.mobpit.fight().status);
	const here = await position(page);
	assert.ok(Math.hypot(here[0] - initial[0], here[1] - initial[1]) < 5);
	await page.keyboard.press('Tab');
	await page.waitForFunction(() => !window.mobpit.fight().locked);
	assert.equal(await page.evaluate(() => window.mobpit.renderer.cameraPreset()), 'exploration');
	// We can walk before they get up. They become a threat again
	// when they regain their feet, even with focus released.
	await page.waitForFunction(id => window.mobpit.fight().threat === id, focus, { timeout: 4500 });
	assert.equal((await street(page)).zone, market);
	// The same landing reaches both players. The witness hears it from across the street.
	const local = await landing(page), witness = await landing(other.page);
	assert.ok(local.metres > 0 && local.metres < 3, JSON.stringify(local));
	assert.ok(witness.metres > local.metres, JSON.stringify(witness));
	assert.equal(downloads.length, 1);
	assert.deepEqual([...errors, ...other.errors], []);
});

test('the normal market takes a pad grab and lets the player back out of a counterattack', { timeout: 110_000 }, async t => {
	const h = await startBrowserPit();
	t.after(() => h.stop());
	const { page, errors } = await openPit(h, 'Kael', market, city, addController);
	await playable(page);
	// LT takes a press and release before B. Meet an approaching walker
	// so the grip stays in the crossing and the room can clear the slam.
	await look(page, 2.25, 'walkup');
	await press(page, [6]); // Tap LT to focus.
	await page.waitForFunction(() => window.mobpit.fight().locked, null, { timeout: 3500 });
	const id = (await street(page)).locked;
	await press(page, [1]); // B grabs, then left stick up and A chooses a slam.
	await press(page, [0], -1);
	await action(page, 'Slam');
	await page.waitForFunction(() => window.mobpit.fight()?.status?.event.kind === 'Landed');
	assert.equal((await street(page)).target, id);
	assert.deepEqual((await street(page)).status.health, [100, 72]);
	assert.deepEqual(await page.evaluate(() => window.contacts), [['dual-rumble', 70], ['dual-rumble', 160]]);
	await page.waitForFunction(() => window.mobpit.fight()?.mobile, null, { timeout: 10_000 });
	const start = await position(page);
	await page.evaluate(() => window.setController([], 1));
	try {
		await page.waitForFunction(() => window.mobpit.fight()?.status?.event.kind === 'Missed', null, { timeout: 3000 });
		await page.waitForFunction(([x, y]) => {
			const p = window.mobpit.client.predictor.authoritative();
			return Math.hypot(x - p.x, y - p.y) > 1;
		}, start);
	} finally {
		await page.evaluate(() => window.setController([], 0));
	}
	assert.equal(await page.evaluate(() => window.mobpit.pit.me().fields.hp), 100);
	await press(page, [6]);
	assert.equal((await street(page)).locked, 0);
	assert.deepEqual(errors, []);
});

test('a failed motion fetch leaves city controls usable and an unfocused strike works after retry', { timeout: 110_000 }, async t => {
	const h = await startBrowserPit();
	t.after(() => h.stop());
	const { page, errors } = await openPit(h, 'Lyra', market, city,
		p => p.route('**/sparring/poses.bin*', route => route.fulfill({ status: 503 }), { times: 1 }));
	await page.locator('.street-fight-note').filter({ hasText: 'Retrying' }).waitFor();
	await page.keyboard.press('v');
	assert.equal(await page.evaluate(() => window.mobpit.renderer.view()), 'first');
	await playable(page);
	assert.equal(await page.evaluate(() => window.mobpit.renderer.view()), 'first');
	await page.keyboard.press('v');
	await look(page, 1.9);
	await page.keyboard.press('j');
	const contact = await page.waitForFunction(() => {
		const fight = window.mobpit.fight();
		if (fight?.status?.event.kind === 'Landed') return fight;
	}, null, { polling: 10, timeout: 5000 });
	const hit = await contact.jsonValue();
	assert.ok(hit.status.health[1] < 100);
	assert.equal(hit.locked, 0);
	assert.equal(hit.target, hit.threat);
	assert.equal(hit.zone, market);
	assert.deepEqual(errors, []);
});

async function observeWhip(page, id) {
	await action(page, 'Whip');
	await page.waitForFunction(id => {
		const s = window.mobpit.fight();
		return !s.status && s.people.some(p => p.id === id && p.hostile && (p.running || p.stumble));
	}, id, { timeout: 4000 });
	const released = await street(page);
	assert.equal(released.zone, market);
	assert.deepEqual(released.people.filter(p => p.hostile).map(p => p.id), [id]);
	assert.equal(await page.evaluate(() => window.mobpit.renderer.view()), 'third');
	return released;
}

test('a stick flick changes which passerby you grab and the whip releases you into a moving crowd', { timeout: 110_000 }, async t => {
	const h = await startBrowserPit();
	t.after(() => h.stop());
	const { page, errors } = await openPit(h, 'OnFoot', market, city, addController);
	await playable(page);
	// Start the gesture while both targets are nearby. Waiting for a
	// second passerby after focusing can let the first walk out of range.
	await look(page, 4.1, 'switch');
	await press(page, [6]);
	await page.waitForFunction(() => window.mobpit.fight().locked, null, { timeout: 3500 });
	const first = (await street(page)).locked;
	assert.ok(first);
	// A focus tap and a held LT both leave everyone on ordinary routes.
	await page.evaluate(async () => {
		window.setController([6], 0);
		await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
	});
	await page.evaluate(() => window.setController([6], 0, 1));
	await page.waitForFunction(id => {
		const { locked } = window.mobpit.fight();
		return locked && locked !== id;
	}, first, { timeout: 2500 });
	await page.evaluate(() => window.setController([], 0));
	const focused = await street(page);
	assert.equal(focused.people.some(p => p.hostile), false);
	const id = focused.locked;
	await press(page, [1]);
	await action(page, 'Clinch');
	assert.equal((await street(page)).target, id);
	await press(page, [1]);
	await observeWhip(page, id);
	assert.deepEqual(errors, []);
});

test('cycling in the grip marks the next pedestrian and whips only the one in hand', { timeout: 110_000 }, async t => {
	const h = await startBrowserPit();
	t.after(() => h.stop());
	const { page, errors } = await openPit(h, 'Relay', market, city);
	await playable(page);
	await look(page, 3.25, 'handoff');
	await page.keyboard.press('KeyL');
	// Read the controls and the selected id on the same display frame.
	// A separate locator lookup can outlast the grip on a software adapter.
	const first = await page.waitForFunction(() => {
		const { target, locked, status } = window.mobpit.fight();
		const cycle = document.querySelector('.street-fight-cycle');
		return !locked && status?.action[0] === 'Clinch' && cycle && !cycle.hidden && target;
	}, null, { timeout: 10_000 });
	await page.keyboard.press('BracketRight');
	const next = await page.waitForFunction(first => {
		const { target, locked, status } = window.mobpit.fight();
		const controls = document.querySelector('#street-fight-controls');
		return target === first && locked !== first && status?.action[0] === 'Clinch' &&
			controls?.querySelector('[data-action=focus]')?.getAttribute('aria-pressed') === 'true' &&
			!controls.querySelector('.street-fight-cycle').hidden && locked;
	}, first, { timeout: 2000 });
	await page.keyboard.press('KeyL');
	const released = await observeWhip(page, await first.jsonValue());
	assert.equal(released.locked, await next.jsonValue());
	assert.deepEqual(errors, []);
});

for (const [button, move, description] of [
	[3, 'BodyShot', 'RT and Y throw a body shot'],
	[5, 'Kick', 'LB and held Tab open the wheel, then RT and RB land a push kick']
]) {
	test(`${description} without drawing a weapon or focusing first`, { timeout: 110_000 }, async t => {
		const h = await startBrowserPit();
		t.after(() => h.stop());
		const { page, errors } = await openPit(h, 'Rook', market, city, addController);
		await playable(page);
		if (move === 'Kick') {
			await look(page, 3.25);
			const wheel = page.locator('.wheel');
			await page.keyboard.down('Tab');
			await wheel.waitFor({ state: 'visible', timeout: 3500 });
			await page.keyboard.up('Tab');
			await wheel.waitFor({ state: 'hidden' });
			assert.equal((await street(page)).locked, 0, 'holding Tab does not change focus');
			await page.evaluate(() => window.setController([4], 0));
			await wheel.waitFor({ state: 'visible', timeout: 3500 });
			await page.evaluate(() => window.setController([], 0));
			await wheel.waitFor({ state: 'hidden' });
			assert.equal(await page.evaluate(() => window.mobpit.pit.me().fields.dash), 0);
		}
		// Meet an approaching pedestrian in the crossing. Check the actual
		// contact before the next update can release either character.
		await look(page, 1.2, 'strike');
		const [impact] = await Promise.all([
			page.waitForFunction(name => {
				const f = window.mobpit.fight(), s = f.status;
				if (s?.event.kind === 'Landed' && s.event.action === name) return f;
			}, move, { polling: 10, timeout: 10_000 }),
			press(page, [7, button])
		]);
		const hit = await impact.jsonValue();
		assert.equal(hit.status.action[0], move);
		assert.equal(hit.zone, market);
		assert.equal(hit.locked, 0);
		assert.equal(hit.target, hit.threat);
		assert.ok(hit.status.health[1] < 100);
		assert.equal(await page.evaluate(() => !!window.mobpit.firearms().id), false);
		assert.deepEqual(errors, []);
	});
}

test('quick combo taps reach the room while a slow presentation withholds display callbacks', { timeout: 100_000 }, async t => {
	const h = await startBrowserPit();
	t.after(() => h.stop());
	const { page, errors } = await openPit(h, 'Walker', market, city, page => page.addInitScript(() => {
		const draw = window.requestAnimationFrame.bind(window);
		window.requestAnimationFrame = callback => draw(function frame(time) {
			if (window.holdingDisplay) draw(frame);
			else callback(time);
		});
	}));
	await playable(page);
	// Start within one step so a departing walker or parked car
	// cannot decide whether we ever observe the opening jab.
	await look(page, 1.35, 'throw');
	await page.keyboard.press('Tab');
	const id = (await street(page)).locked;
	assert.ok(id);
	try {
		// Arm the pause before sending J. A slow keyboard round trip can
		// outlast the opening jab even while the room keeps ticking.
		await Promise.all([
			page.waitForFunction(() => {
				if (window.mobpit.fight().status?.action[0] !== 'Jab') return false;
				window.holdingDisplay = true;
				return true;
			}, null, { polling: 10, timeout: 10_000 }),
			page.keyboard.press('j')
		]);
		await page.keyboard.press('j');
		await page.keyboard.press('j');
		// The renderer may still be showing the jab. Check all three
		// hits in the replica before allowing display callbacks again.
		await page.waitForFunction(({ id, kind }) => window.mobpit.client.authority.replica.entities().some(
			e => e.kind === kind && e.fields.rival === id && e.fields.hp === 71
		), { id, kind: KIND.fight }, { polling: 20, timeout: 2000 });
	} finally {
		await page.evaluate(() => { window.holdingDisplay = false; });
	}
	await page.waitForFunction(id => window.mobpit.fight().people.some(p => p.id === id && p.hp === 71), id);
	assert.deepEqual(errors, []);
});

// Start inside grab range on open ground. Longer approaches beside
// traffic are covered by the walk-up test, including a moving target.
async function grabAtCrossing(page) {
	await look(page, 1.35, 'throw');
	await page.keyboard.press('Tab');
	const id = (await street(page)).locked;
	assert.ok(id);
	await page.keyboard.press('l');
	return id;
}

async function slamAtCrossing(page) {
	const id = await grabAtCrossing(page);
	await page.keyboard.down('w');
	await page.keyboard.press('k');
	await page.keyboard.up('w');
	return id;
}

test('a confirmed landing frees the player even if the next room updates are late', { timeout: 100_000 }, async t => {
	const h = await startBrowserPit();
	t.after(() => h.stop());
	const { page, errors } = await openPit(h, 'Walker', market, city,
		page => delayRoomAdmission(page, market, null, { onDemand: true }));
	await playable(page);
	// Arm on the authority's landing packet, before the renderer can
	// coalesce it with the end of the follow-through. The current packet
	// has already reached the client; only later messages are held.
	await page.evaluate(kind => {
		const { client, pit, fight } = window.mobpit;
		const stop = client.on('delta', zone => {
			if (zone !== client.authority?.zoneId) return;
			const rival = fight().locked;
			const owner = pit.hello()?.entity;
			if (!rival || !owner) return;
			const row = client.authority.replica.entities().find(e => e.kind === kind &&
				e.fields.rival === rival && e.fields.owner === owner && e.fields.action &&
				e.fields.playback.length && e.fields.hp === 72);
			if (!row) return;
			window.holdRoomUpdates();
			const p = client.predictor.authoritative();
			window.delayedLanding = { rival, x: p.x, y: p.y };
			stop();
		});
	}, KIND.fight);
	const id = await slamAtCrossing(page);
	const landing = await page.waitForFunction(id => {
		const s = window.mobpit.fight().status;
		const at = window.delayedLanding;
		if (at?.rival !== id || s?.event.kind !== 'Landed' || s.event.action !== 'Slam') return;
		return { x: at.x, y: at.y, locked: !s.canMove };
	}, id, { polling: 10, timeout: 10_000 });
	const at = await landing.jsonValue();
	assert.ok(at.locked, 'the release must still be pending when the delay begins');
	await page.keyboard.down('s');
	try {
		// The room has shown a landing. It has not sent us the end of
		// the follow-through yet. The camera and stride should be ours.
		await page.waitForFunction(({ at, id, kind }) => {
			const { client, pit, fight } = window.mobpit;
			const me = pit.me().fields, s = fight();
			return !s.locked && !s.status && s.people.some(p => p.id === id && p.knockdown) &&
				Math.hypot(me.x - at.x, me.y - at.y) > 0.35 &&
				client.authority.replica.entities().some(e => e.kind === kind && e.fields.rival === id &&
					e.fields.action && e.fields.hp === 72);
		}, { at, id, kind: KIND.fight }, { timeout: 1000 });
	} finally {
		await page.keyboard.up('s');
		// The wall time between the landing and the key press belongs
		// to Playwright. Keep the same one-second limit from the press.
		await page.evaluate(() => window.releaseRoomUpdates());
	}
	// Once the delayed frames drain, the real room must agree.
	await page.waitForFunction(at => {
		const p = window.mobpit.client.predictor.authoritative();
		return Math.hypot(p.x - at.x, p.y - at.y) > 0.35;
	}, at, { timeout: 3500 });
	assert.deepEqual(errors, []);
});

test('letting go of a street grip restores walking without damaging either person', { timeout: 100_000 }, async t => {
	const h = await startBrowserPit();
	t.after(() => h.stop());
	const { page, errors } = await openPit(h, 'Walker', market, city);
	await playable(page);
	const target = await grabAtCrossing(page);
	await action(page, 'Clinch');
	assert.equal((await street(page)).target, target);
	const before = await position(page);
	// Ending camera focus and releasing the grip are separate controls.
	assert.match(await page.locator('[data-action=focus]').innerText(), /End focus/);
	await page.getByRole('button', { name: /Let go/ }).click({ timeout: 2200 });
	await page.keyboard.down('s');
	try {
		await page.waitForFunction(([id, x, y]) => {
			const f = window.mobpit.fight(), p = window.mobpit.client.predictor.authoritative();
			return !f.status && f.people.some(r => r.id === id && r.hp === 100 && !r.knockdown)
				&& Math.hypot(x - p.x, y - p.y) > 0.65;
		}, [target, ...before], { timeout: 2000 });
	} finally {
		await page.keyboard.up('s');
	}
	assert.equal(await page.evaluate(() => window.mobpit.pit.me().fields.hp), 100);
	assert.deepEqual(errors, []);
});

test('holding back on landing leaves a live pedestrian recovering in the street', { timeout: 100_000 }, async t => {
	const h = await startBrowserPit();
	t.after(() => h.stop());
	const { page, errors } = await openPit(h, 'Runner', market, city);
	await playable(page);
	const id = await slamAtCrossing(page);
	await action(page, 'Slam');
	await page.keyboard.down('s');
	try {
		await page.waitForFunction(id => {
			const f = window.mobpit.fight(), p = f.people.find(p => p.id === id);
			return p?.knockdown && p.hp === 72 && !f.status && !f.locked;
		}, id, { timeout: 6000 });
		const from = await position(page);
		await page.waitForFunction(([id, x, y]) => {
			const f = window.mobpit.fight(), p = window.mobpit.client.predictor.authoritative();
			return f.people.some(r => r.id === id && r.hostile && r.knockdown && r.hp === 72)
				&& Math.hypot(x - p.x, y - p.y) > 0.35;
		}, [id, ...from], { timeout: 2500 });
	} finally {
		await page.keyboard.up('s');
	}
	assert.equal((await street(page)).zone, market);
	assert.deepEqual(errors, []);
});
