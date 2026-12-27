/** Physical boarding, handover and flight in the celld-backed WebGPU room.
 * Drive only public controls. In particular no synthetic vehicle state,
 * character repositioning or renderer pose overrides are used here. */
import assert from 'node:assert/strict';
import test from 'node:test';
import { AIRFIELD_ZONE, KIND } from '../src/generated/mobpit/index.ts';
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
const hold = async (page, key, condition) => {
	await page.keyboard.down(key);
	try { await condition(); } finally { await page.keyboard.up(key); }
};
const pilot = (page, n) => page.waitForFunction(slot => {
	const entity = window.mobpit.client.render().find(e => !e.predicted && (e.fields.motor & 15) === slot);
	return entity && entity.fields.z > 2;
}, n);

async function installPad(page) {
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

test('an unoccupied aircraft only accepts a pilot beside its door and returns to the world after landing',
	{ timeout: 180_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await openPit(h, 'webgpu', 'Arden', AIRFIELD_ZONE, {}, installPad, screen);
		const peer = await openPit(h, 'webgpu', 'Sol', AIRFIELD_ZONE, {}, undefined, screen);
		await Promise.all([page, peer.page].map(onDeck));
		await stick(page, 0, 0, 3);
		await page.waitForTimeout(900);
		await phase(page, 0);
		assert.equal(await page.evaluate(() => window.mobpit.client.predicted().y), -10);
		await stick(page, -1, 0);
		await page.waitForFunction(() => window.mobpit.client.predicted().x < -8.44);
		await stick(page, 0, 1);
		await page.waitForFunction(() => window.mobpit.client.predicted().y > -2.21);
		await stick(page);
		await page.locator('.ks-prompt').getByText(/Hold to board.*K-61/).waitFor();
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
		await stick(page, 0, 0, 11);
		await page.waitForFunction(() => window.mobpit.renderer.view() === 'first');
		await stick(page, 0, 0, 6);
		await page.waitForFunction(() => window.mobpit.client.predicted().air === 0);
		await stick(page, 0, 0, 3);
		await phase(page, 0x41);
		await stick(page);
		await phase(page, 0x51);
		await phase(page, 0);
		await peer.page.waitForFunction(kind => window.mobpit.client.render().filter(e => e.kind === kind).length === 4, KIND.aircraft);

		// Hand over the same parked tail number. The original pilot,
		// still beside the door, cannot take it back from the new pilot.
		const second = peer.page;
		await hold(second, 'a', () => second.waitForFunction(() => window.mobpit.client.predicted().x < -8.44));
		await hold(second, 'w', () => second.waitForFunction(() => window.mobpit.client.predicted().y > -2.21));
		await second.locator('.ks-prompt').getByText(/Hold to board.*K-61/).waitFor();
		await hold(second, 'f', () => phase(second, 0x11));
		await phase(second, 0x21);
		await page.getByText('Pilot seat occupied').waitFor();
		await stick(page, 0, 0, 3);
		await page.waitForTimeout(700);
		await phase(page, 0);
		await stick(page);

		// Walk back around the skids and across the apron. Switch input
		// devices and fly the other airframe all the way to a full stop.
		const plane = page;
		await plane.keyboard.press('v');
		await plane.waitForFunction(() => window.mobpit.renderer.view() === 'third');
		await hold(plane, 's', () => plane.waitForFunction(() => window.mobpit.client.predicted().y < -9.9));
		await hold(plane, 'd', () => plane.waitForFunction(() => window.mobpit.client.predicted().x > 8.49));
		await hold(plane, 'w', () => plane.waitForFunction(() => window.mobpit.client.predicted().y > -2.05));
		await plane.locator('.ks-prompt').getByText(/Hold to board.*NX 42/).waitFor();
		await hold(plane, 'f', () => phase(plane, 0x12));
		await phase(plane, 0x22);
		await plane.keyboard.press('r');
		await phase(plane, 0x32);
		await hold(plane, 'w', async () => {
			await plane.waitForFunction(() => window.mobpit.client.predicted().vx > 18);
			assert.ok(await plane.evaluate(() => {
				const s = window.mobpit.client.predicted();
				return s.x > 22 && s.z === 0 && s.air === 0;
			}));
			await hold(plane, 'Space', () => plane.waitForFunction(() => window.mobpit.client.predicted().z > 6));
		});
		await pilot(second, 2);
		await plane.keyboard.press('v');
		await plane.waitForFunction(() => window.mobpit.renderer.view() === 'first');
		await hold(plane, 's', () => hold(plane, 'ShiftLeft', () => plane.waitForFunction(() => {
			const s = window.mobpit.client.predicted();
			return s.air === 0 && s.vx < .15;
		})));
		await phase(plane, 0x32);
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
