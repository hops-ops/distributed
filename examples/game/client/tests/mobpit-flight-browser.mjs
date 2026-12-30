/** Physical boarding, handover and flight in the celld-backed WebGPU room.
 * Drive only public controls. In particular no synthetic vehicle state,
 * character repositioning or renderer pose overrides are used here. */
import assert from 'node:assert/strict';
import test from 'node:test';
import { AIRFIELD_ZONE, KIND } from '../src/generated/mobpit/index.ts';
import { audioProbe } from './helpers/audio-probe.mjs';
import { openPit, startBrowserPit } from './helpers/webgpu-browser.mjs';

const screen = { viewport: { width: 1000, height: 640 } };
const onDeck = page => page.waitForFunction(kind => {
	const g = window.mobpit;
	return g?.pit.arrival.snapshot()?.status === 'playable' && g.renderer.avatarStats()[0] > 0 &&
		g.client.render().filter(e => e.kind === kind).length === 4;
}, KIND.aircraft);
const phase = (page, value) => page.waitForFunction(code => {
	const c = window.mobpit.client;
	return (c.predictor?.authoritative()?.motor & 255) === code && (c.predicted().motor & 255) === code;
}, value);
// When a process is briefly starved, a snapshot can arrive after the
// whole animation. Check ownership in both states, then wait for the
// cold cockpit before sending any power command.
const claimed = (page, slot) => page.waitForFunction(slot => {
	const c = window.mobpit.client;
	return [c.predictor.authoritative(), c.predicted()].every(s => (s?.motor & 15) === slot);
}, slot);
const hold = async (page, key, condition) => {
	await page.keyboard.down(key);
	try { await condition(); } finally { await page.keyboard.up(key); }
};
const pilot = (page, n) => page.waitForFunction(slot => {
	const entity = window.mobpit.client.render().find(e => !e.predicted && (e.fields.motor & 15) === slot);
	return entity && entity.fields.z > 2;
}, n);

async function installPad(page) {
	await page.addInitScript(audioProbe, 2048);
	await page.addInitScript(() => {
		const buttons = Array.from({ length: 17 }, () => ({ value: 0, pressed: false }));
		const pad = { connected: true, mapping: 'standard', buttons, axes: [0, 0, 0, 0], index: 0, id: 'flight check' };
		Object.defineProperty(navigator, 'getGamepads', { value: () => [pad] });
		window.flyPad = (x, y, button) => {
			pad.axes = [x, -y, 0, 0];
			buttons.forEach((b, i) => { b.pressed = i === button; b.value = Number(b.pressed); });
		};
	});
}
const stick = (page, x = 0, y = 0, button = -1) => page.evaluate(args => window.flyPad(...args), [x,y,button]);

// Aim at the step in two legs, leaving room to pass the skids. A slow
// compositor can keep a key depressed for several more simulation ticks
// after crossing the target. Walk back if necessary and let the room settle.
async function walkTo(page, axis, goal, pad = false) {
	const horizontal = axis === 'x';
	for (let leg = 0; leg < 5; leg++) {
		const delta = goal - await page.evaluate(axis => window.mobpit.client.predicted()[axis], axis);
		if (Math.abs(delta) <= .61) return;
		const dir = Math.sign(delta);
		const key = horizontal ? (dir > 0 ? 'd' : 'a') : (dir > 0 ? 'w' : 's');
		const reached = () => page.waitForFunction(({ axis, goal, dir }) =>
			(goal - window.mobpit.client.predicted()[axis]) * dir < .46, { axis, goal, dir });
		if (pad) {
			const amount = dir * Math.min(1, Math.abs(delta) * .45);
			await stick(page, horizontal ? amount : 0, horizontal ? 0 : amount);
			try { await reached(); } finally { await stick(page); }
		} else await hold(page, key, reached);
		await page.waitForFunction(axis => {
			const c = window.mobpit.client;
			const a = c.predictor.authoritative(), b = c.predicted();
			return a && Math.abs(a[axis] - b[axis]) < .07 && !a['v' + axis] && !b['v' + axis];
		}, axis);
	}
	assert.fail(`Could not walk to ${axis}=${goal}`);
}

test('an unoccupied aircraft only accepts a pilot beside its door and returns to the world after landing',
	{ timeout: 180_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await openPit(h, 'webgpu', 'Arden', AIRFIELD_ZONE, {}, installPad, screen);
		const peer = await openPit(h, 'webgpu', 'Sol', AIRFIELD_ZONE, {}, undefined, screen);
		await Promise.all([page, peer.page].map(onDeck));
		assert.ok(await page.locator('.fp-launch').isHidden(), 'airfield controls own the overlay');
		// Local lighting stays with this pilot and can be changed on foot.
		await stick(page, 0, 0, 14);
		await page.locator('.ks-dusk[aria-pressed=true]').waitFor();
		await stick(page);
		assert.equal(await peer.page.locator('.ks-dusk').getAttribute('aria-pressed'), 'false');
		// A gamepad alone has not unlocked sound. A browser that opens
		// the device during load must not start the worklet or play it.
		assert.ok(await page.evaluate(() => window.habitatAudio.every(p =>
			!p.analyser && p.context.state === 'suspended')));
		await page.keyboard.press('l');
		await page.waitForFunction(() => window.habitatAudioRms() > 0);
		assert.equal(await page.evaluate(() => window.habitatAudio.length), 1);
		await page.locator('.ks-dusk[aria-pressed=false]').waitFor();
		await stick(page, 0, 0, 3);
		await page.waitForTimeout(900);
		await phase(page, 0);
		assert.equal(await page.evaluate(() => window.mobpit.client.predicted().y), -10);
		const actions = page.locator('.ks-controls');
		assert.doesNotMatch(await actions.innerText(), /Hold to board/);
		await walkTo(page, 'x', -8.77, true);
		await walkTo(page, 'y', -1.74, true);
		await page.locator('.ks-prompt').getByText(/Hold to board.*K-61/).waitFor();
		assert.match(await actions.innerText(), /Y\s*Hold to board/);
		// A seat transfer changes coordinate frames. The aircraft stays
		// parked while the body crosses the door, even on the first frame.
		await page.evaluate(() => {
			let previous = 0;
			window.steps = [];
			function check() {
				const c = window.mobpit.client;
				const p = c.predicted();
				const drawn = c.render().find(e => e.predicted)?.fields;
				const slot = p?.motor & 15;
				if (drawn && p && slot !== previous) {
					window.steps.push(Math.hypot(drawn.x - p.x, drawn.y - p.y));
					previous = slot;
				}
				if (window.steps.length < 2) requestAnimationFrame(check);
			}
			check();
		});
		await stick(page, 0, 0, 3);
		await phase(page, 0x11);
		await peer.page.waitForFunction(kind => {
			const rows = window.mobpit.client.render();
			return rows.some(e => (e.fields.motor & 255) === 0x11) && rows.filter(e => e.kind === kind).length === 3;
		}, KIND.aircraft);
		await phase(page, 0x21);
		await page.waitForTimeout(600);
		assert.equal(await page.evaluate(() => window.mobpit.client.predicted().motor & 255), 0x21);
		await stick(page, 0, 0, 2);
		await phase(page, 0x31);
		await stick(page, 0, 0, 7);
		await page.waitForFunction(() => window.mobpit.client.predicted().z > 5);
		await stick(page, 0, 0, 3);
		await pilot(peer.page, 1);
		await page.waitForTimeout(550);
		await phase(page, 0x31);
		await stick(page, 0, 0, 8);
		await page.waitForFunction(() => window.mobpit.renderer.view() === 'first');
		await stick(page);
		// The map is in the lower half of the physical panel. In small
		// windows the on-screen readouts must stay above it in both orientations.
		const gauges = page.locator('.ks-cockpit .ks-instruments');
		for (const viewport of [{ width: 736, height: 414 }, { width: 390, height: 844 }]) {
			await page.setViewportSize(viewport);
			await gauges.waitFor();
			const box = await gauges.boundingBox();
			assert.ok(box && box.y + box.height < viewport.height / 2, 'keep the moving map clear');
		}
		await page.setViewportSize(screen.viewport);
		await stick(page, 0, 0, 6);
		await page.waitForFunction(() => window.mobpit.client.predicted().air === 0);
		await page.locator('.ks-prompt').filter({ hasText: /Y\s*Hold to shut down and exit/ }).waitFor();
		await stick(page, 0, 0, 3);
		await phase(page, 0x41);
		await stick(page);
		await phase(page, 0x51);
		await phase(page, 0);
		await page.waitForFunction(() => window.steps.length === 2);
		assert.ok(await page.evaluate(() => window.steps.every(d => d < .05)), 'no cross-door correction');
		await peer.page.waitForFunction(kind => window.mobpit.client.render().filter(e => e.kind === kind).length === 4, KIND.aircraft);

		// Hand over the same parked tail number. The original pilot,
		// still beside the door, cannot take it back from the new pilot.
		const second = peer.page;
		await walkTo(second, 'x', -8.77);
		await walkTo(second, 'y', -1.74);
		await second.locator('.ks-prompt').getByText(/Hold to board.*K-61/).waitFor();
		await hold(second, 'f', () => claimed(second, 1));
		await phase(second, 0x21);
		await page.getByText('Pilot seat occupied').waitFor();
		assert.doesNotMatch(await actions.innerText(), /Hold to board/);
		await stick(page, 0, 0, 3);
		await page.waitForTimeout(700);
		await phase(page, 0);
		await stick(page);

		// Walk back around the skids and across the apron. Switch input
		// devices and fly the other airframe all the way to a full stop.
		const plane = page;
		await plane.keyboard.press('v');
		await plane.waitForFunction(() => window.mobpit.renderer.view() === 'third');
		await walkTo(plane, 'y', -10);
		await walkTo(plane, 'x', 8.71);
		await walkTo(plane, 'y', -1.58);
		await plane.locator('.ks-prompt').getByText(/Hold to board.*NX 42/).waitFor();
		await hold(plane, 'f', () => claimed(plane, 2));
		await phase(plane, 0x22);
		await plane.keyboard.press('r');
		await phase(plane, 0x32);
		await hold(plane, 'w', async () => {
			await plane.waitForFunction(() => window.mobpit.client.predicted().vx > 18);
			assert.ok(await plane.evaluate(() => {
				const s = window.mobpit.client.predicted();
				return s.x > 22 && s.z === 0 && s.air === 0;
			}));
			await hold(plane, 'ArrowDown', () => plane.waitForFunction(() => window.mobpit.client.predicted().z > 6));
		});
		await pilot(second, 2);
		await plane.keyboard.press('v');
		await plane.waitForFunction(() => window.mobpit.renderer.view() === 'first');
		await hold(plane, 's', () => hold(plane, 'Numpad8', () => plane.waitForFunction(() => {
			const s = window.mobpit.client.predicted();
			return s.air === 0 && s.vx < .15;
		})));
		await phase(plane, 0x32);
		await plane.locator('.ks-prompt').filter({ hasText: /F\s*Hold to shut down and exit/ }).waitFor();
		const stop = await plane.evaluate(() => window.mobpit.client.predicted().x);
		assert.ok(stop > 60 && stop < 432, 'plane stopped on the strip');
		await hold(plane, 'f', () => phase(plane, 0x42));
		await phase(plane, 0);
		await second.waitForFunction(({ kind, stop }) => window.mobpit.client.render().some(e =>
			e.kind === kind && e.fields.slot === 2 && Math.abs(e.fields.x - stop) < 0.5
		), { kind: KIND.aircraft, stop });
		for (const tab of [page, second]) {
			assert.match(await tab.evaluate(() => window.mobpit.renderer.info()), /BrowserWebGpu/);
			assert.equal(new URL(tab.url()).pathname, '/mobpit/webgpu/');
		}
		assert.deepEqual([...errors, ...peer.errors], []);
	} finally { await h.stop(); }
});

// Read the synchronized attitude words on both browsers. The public
// camera direction alone cannot distinguish upright and inverted flight.
async function observeFlight(page) {
	await page.addInitScript(() => {
		window.attitude = (s = window.mobpit.client.predicted()) => {
			const data = s?.instruments;
			if (!s?.air || data?.length !== 12) return {};
			const bytes = new DataView(data.buffer, data.byteOffset, 12);
			return {
				pitch: bytes.getInt16(0, true) / 16384,
				bank: bytes.getInt16(2, true) / 10000,
				vx: s.vx, vz: s.vz
			};
		};
		window.observedPlane = () => {
			const e = window.mobpit.client.render().find(e => !e.predicted && (e.fields.motor & 255) === 0x32);
			return e ? window.attitude(e.fields) : {};
		};
		if (!window.GPUCommandEncoder) return;
		window.exposures = 0;
		const begin = GPUCommandEncoder.prototype.beginRenderPass;
		GPUCommandEncoder.prototype.beginRenderPass = function (descriptor) {
			if (descriptor.label === 'Kestrel shutter') window.exposures++;
			return begin.call(this, descriptor);
		};
	});
}

test('a pilot and observer share a loop, sustained inverted flight and a roll back to level',
	{ timeout: 150_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await openPit(h, 'webgpu', 'Lark', AIRFIELD_ZONE, {}, async tab => {
			await installPad(tab);
			await observeFlight(tab);
		}, screen);
		const peer = await openPit(h, 'webgpu', 'River', AIRFIELD_ZONE, {}, observeFlight, screen);
		await Promise.all([page, peer.page].map(onDeck));
		await walkTo(page, 'x', 8.71, true);
		await walkTo(page, 'y', -1.58, true);
		await stick(page, 0, 0, 3);
		await claimed(page, 2);
		await stick(page);
		await phase(page, 0x22);
		assert.equal(await page.evaluate(() => window.exposures), 0);

		// Trigger starts the engine from the cold seat. Partial back
		// stick on the takeoff roll leaves some room to level off.
		await stick(page, 0, 0, 7);
		await phase(page, 0x32);
		await page.waitForFunction(() => window.mobpit.client.predicted().vx > 18);
		await stick(page, 0, -.77, 7);
		await page.waitForFunction(() => window.mobpit.client.predicted().z > 47);
		await stick(page, 0, 0, 7);
		await page.waitForFunction(() => window.attitude().vx > 59 && Math.abs(window.attitude().vz) < .9);
		await stick(page);
		assert.ok(await page.evaluate(() => window.exposures > 0));

		// Each browser must see the climb, reversed flight at the top,
		// dive and recovery, in order. The pilot releases at the bottom
		// without waiting for the observer's interpolation buffer.
		await Promise.all([
			hold(page, 'Numpad5', async () => {
				await page.waitForFunction(() => window.attitude().pitch > 1.06);
				await page.waitForFunction(() => window.attitude().vx < -27);
				await page.waitForFunction(() => window.attitude().pitch < -1.06);
				await page.waitForFunction(() => window.attitude().vx > 38 && window.attitude().pitch > -.16);
			}),
			peer.page.waitForFunction(() => {
				const { pitch, bank, vx, vz } = window.observedPlane();
				if (!window.arc && pitch > .8 && vz > 18) window.arc = 1;
				if (window.arc === 1 && vx < -22 && Math.abs(bank) > 2.4) window.arc = 2;
				if (window.arc === 2 && pitch < -.8 && vz < -18) window.arc = 3;
				return window.arc === 3 && vx > 30 && Math.abs(pitch) < .3;
			})
		]);
		await page.waitForFunction(() => Math.abs(window.attitude().pitch) < .04);

		// Catch the horizon upside down. Wait for a remote snapshot
		// while the local pilot checks behind and operates the shutter.
		await stick(page, 1);
		await page.waitForFunction(() => Math.abs(window.attitude().bank) > 2.51);
		await stick(page);
		const witness = inverted => peer.page.waitForFunction(inverted => {
			const bank = Math.abs(window.observedPlane().bank);
			return inverted ? bank > 2.96 : bank < .18;
		}, inverted);
		await witness(true);
		await stick(page, 0, 0, 8);
		await page.locator('.ks-cockpit').waitFor();
		await stick(page, 0, 0, 11);
		await page.locator('.ks-cockpit').waitFor({ state: 'detached' });
		await stick(page);
		await page.locator('.ks-cockpit').waitFor();
		assert.equal(await page.evaluate(() => window.mobpit.renderer.view()), 'first');
		await page.emulateMedia({ reducedMotion: 'reduce' });
		await page.waitForTimeout(300);
		const stopped = await page.evaluate(() => window.exposures);
		await page.waitForFunction(() => {
			const c = window.mobpit.client;
			return [c.predicted(), c.predictor.authoritative()].every(s => Math.abs(window.attitude(s).bank) > 3.07);
		});
		await hold(page, 'ArrowRight', () => page.waitForFunction(() => Math.abs(window.attitude().bank) < .36));
		await witness(false);
		assert.equal(await page.evaluate(() => window.exposures), stopped);
		await page.emulateMedia({ reducedMotion: 'no-preference' });
		await page.waitForFunction(old => window.exposures > old, stopped);
		await phase(page, 0x32);
		assert.deepEqual([...errors, ...peer.errors], []);
	} finally { await h.stop(); }
});
