// Two independent players, the real WebGPU pipeline, celld, sockets and
// AudioWorklet. Observe the audio messages without replacing the processor.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { openPit, startBrowserPit } from './helpers/webgpu-browser.mjs';
import { audioProbe } from './helpers/audio-probe.mjs';
import { CUE } from '../src/mobpit/habitat-sound.ts';

const stats = (page) =>
	page.evaluate(() => ({
		...window.mobpit.firearms(),
		gpu: Array.from(window.mobpit.renderer.firearmStats()),
		hp: window.mobpit.pit.me()?.fields.hp,
		zone: window.mobpit.pit.room(),
		peers: window.mobpit.pit.client
			.render()
			.filter((e) => e.fields.name || e.fields.weapon)
			.map((e) => [e.zoneId, e.fields.owner ?? e.id, e.fields.name, Array.from(e.fields.weapon ?? []), e.stale])
	}));
const listen = async (page) => {
	await page.addInitScript(audioProbe, 32768);
	page.on('pageerror', (e) => console.error(e.message));
	return page.addInitScript(() => {
		window.cues = [];
		window.spaces = [];
		window.coast = [];
		const post = MessagePort.prototype.postMessage;
		MessagePort.prototype.postMessage = function (data, ...rest) {
			if (data?.type === 'cue') window.cues.push(data);
			if (data?.type === 'space') window.spaces.push(data);
			if (data?.type === 'frame') window.coast = [data.values[1], data.values[51]];
			return post.call(this, data, ...rest);
		};
	});
};
const cues = (page, kind) => page.evaluate((id) => window.cues.filter((c) => c.id === id), CUE[kind]);

// Work from the same projected body fields as the client. A shot still has
// to be fired through the input sampler and accepted and traced by the room.
async function aimAtNearest(page) {
	return page.evaluate(() => {
		const { pit, renderer: r } = window.mobpit;
		const me = pit.me().fields;
		const target = pit.client
			.render()
			.filter((e) => !e.stale && e.zoneId === pit.room() && e.fields.tier && e.fields.hp)
			.map(({ fields: f }) => ({ ...f, d: Math.hypot(f.x - me.x, f.y - me.y) }))
			.sort((a, b) => a.d - b.d)[0];
		if (!target) return false;
		const yaw = Math.atan2(target.y - me.y, target.x - me.x);
		const pitch = Math.atan2(target.z + 0.54 - me.z - 1.5, target.d);
		r.look((r.aimYaw() - yaw) / 0.0025, (r.aimPitch() - pitch) / 0.0025);
		return true;
	});
}

test(
	'the WebGPU firing loop, peer weapon, scope, positional effects, inventory and smoke agree across clients',
	{ timeout: 150_000 },
	async () => {
		const server = await startBrowserPit();
		try {
			// Only Habitats draws the held weapon into the sun's shadow map.
			const open = (name, world) =>
				openPit(server, 'webgpu', name, 'pit.0.0', { world, explore: '1', debug: '0', s6k: '0' }, listen);
			const scout = await open('Scout', 'habitats'),
				hunter = await open('Hunter', 'grid');
			const a = hunter.page,
				b = scout.page;
			const key = (code) => a.keyboard.press(code);
			await Promise.all([a, b].map((p) => p.locator('.fp-launch').waitFor({ state: 'visible' })));
			await b.keyboard.press('Digit2');
			await key('Digit1');
			// A held mesh is deliberately culled when its owner is behind us.
			const face = async (p, target) => {
				const at = await target.evaluate(() => window.mobpit.pit.position());
				await p.evaluate(({ x, y }) => {
					const { renderer: r, pit } = window.mobpit;
					const me = pit.position();
					const yaw = Math.atan2(y - me.y, x - me.x);
					r.look((r.aimYaw() - yaw) / 0.0025, 0);
				}, at);
			};
			await Promise.all([face(a, b), face(b, a)]);
			await Promise.all(
				[a, b].map(async (p) => {
					try {
						await p.waitForFunction(
							() => window.mobpit.firearms().audio && window.mobpit.renderer.firearmStats()[5] > 0,
							null,
							{ timeout: 10000 }
						);
					} catch (error) {
						console.error('Missing peer or worklet', await stats(a), await stats(b));
						throw error;
					}
				})
			);
			// In the living world, too, a weapon is in the picture that is shown: the dark
			// paper of its bench covers everything else.
			await b.keyboard.press('KeyL');
			await b.locator('.fp-inspect').waitFor({ state: 'visible' });
			const [, , , drawn] = (await stats(b)).gpu;
			await b.waitForFunction((n) => window.mobpit.renderer.firearmStats()[3] > n + 1, drawn);
			for (const [red, green, blue] of await corners(b))
				assert.ok(red < green && green < blue && blue < 90, `${[red, green, blue]}`);
			await b.keyboard.press('Escape');
			await key('KeyL');
			const model = a.locator('.fp-inspect');
			await model.waitFor({ state: 'visible' });
			await model.hover();
			await a.mouse.wheel(0, -400);
			await a.waitForFunction(() => window.mobpit.firearms().inspection?.[2] > 1.2);
			await model.press('Shift+ArrowRight');
			assert.ok((await stats(a)).inspection[0] > 0);
			await model.press('Home');
			assert.deepEqual(
				(await stats(a)).inspection.map((x) => x || 0),
				[0, 0, 1]
			);
			// Picking any of the six finishes works at the unsigned seed boundary.
			await a.locator('[data-number]').fill('4294967295');
			await a.locator('[data-number]').press('Tab');
			await a.locator('[data-seed="5"]').click();
			await a.waitForFunction(() => window.mobpit.firearms().seed === 4294967291);
			await a.locator('[data-number]').fill('0');
			await a.locator('[data-number]').press('Tab');
			// A workbench preview uses the fitted muzzle without spending a
			// round, announcing a shot to peers, or changing the serial.
			const torso = a.locator('.fp-ballistics tbody tr').first().locator('td');
			assert.deepEqual(await torso.allTextContents(), ['27', '27', '21', '19']);
			await a.locator('[data-fit="4"]').click();
			assert.deepEqual(await torso.allTextContents(), ['27', '25', '19', '19']);
			const audition = a.locator('[data-act="audition"]');
			await audition.click();
			const [report] = await cues(a, 'shot');
			assert.equal(report.kind, 4 | (1 << 8));
			assert.equal((await stats(a)).shot, 0);
			assert.equal((await cues(b, 'shot')).length, 0);
			await a.evaluate(() => (window.cues.length = 0));
			await a.locator('[data-fit="0"]:not([aria-pressed=true])').first().click();
			await a.locator('[data-fit="1"]').click();
			await a.locator('[data-seed="3"]').click();
			await a.waitForFunction(() => window.mobpit.firearms().parts === 1 && window.mobpit.firearms().ammo >>> 28 === 3);
			await key('Escape');
			await a.waitForFunction(() => !window.mobpit.firearms().modal && !(window.mobpit.firearms().arms & (1 << 30)));

			// Movement still belongs to the original sampler. A key swallowed by
			// the firearm controls would leave the character at the spawn.
			await a.keyboard.down('KeyW');
			try {
				await a.waitForFunction(() => Math.hypot(window.mobpit.pit.me().fields.vx, window.mobpit.pit.me().fields.vy) > 0.1);
			} finally {
				await a.keyboard.up('KeyW');
			}
			await a.mouse.click(640, 350);
			await a.waitForFunction(
				() => document.pointerLockElement || document.querySelector('.fp-interact')?.textContent.includes('Drag')
			);
			await a.mouse.down({ button: 'right' });
			await a.waitForFunction(() => {
				const s = window.mobpit.firearms();
				return s.ads > 0.99 && s.arms & (1 << 12) && window.mobpit.renderer.firearmStats()[4] > 0;
			});
			const state = await stats(a);
			assert.equal(state.gpu[0], 4);
			assert.ok(state.gpu[1] > 1000 && state.gpu[2] === 1);
			const [x, y] = await a.evaluate(() => {
				const me = window.mobpit.pit.me().fields;
				return [me.x, me.y];
			});
			// Put the shooter to the right of the observer's listener.
			await b.evaluate(
				([x, y]) => {
					const { renderer: r, pit } = window.mobpit;
					const me = pit.me().fields;
					const yaw = Math.atan2(y - me.y, x - me.x) + Math.PI / 2;
					r.look((r.aimYaw() - yaw) / 0.0025, 0);
				},
				[x, y]
			);
			for (let attempt = 0; attempt < 4; attempt++) {
				assert.ok(await aimAtNearest(a));
				await a.mouse.down();
				await a.waitForTimeout(320);
				await a.mouse.up();
				await a.waitForTimeout(300);
				if ((await stats(a)).damage) break;
			}
			await a.mouse.up({ button: 'right' });
			// The room can deliver several shot events before the next player
			// snapshot. Wait for it to acknowledge lowering the sights. That
			// snapshot must include every shot in the burst and its last kick.
			await a.waitForFunction(() => {
				const s = window.mobpit.firearms();
				return s.ads < 0.01 && (s.arms & 15) === 4 && !(s.arms & ((1 << 12) | (3 << 26)));
			});
			const result = await stats(a);
			assert.ok(result.accepted > 0 && result.damage > 0, JSON.stringify(result));
			await b.waitForFunction((n) => window.mobpit.firearms().received >= n, result.accepted);
			const local = await cues(a, 'shot'),
				remote = await cues(b, 'shot');
			const timing = await a.evaluate(() => window.mobpit.firearmTiming());
			assert.ok(timing.frames.count > 0 && timing.first.shot >= 0, JSON.stringify(timing));
			assert.ok(timing.inputToShot.count > 0 && timing.inputToShot.median >= 0, JSON.stringify(timing));
			assert.equal(local.length, result.shot, 'one local report per trigger cycle, even with an echo from the room');
			assert.equal(remote.length, result.accepted, 'one peer report per confirmed shot');
			assert.ok(local.every((c) => c.metres === 0 && c.pan === 0));
			assert.ok(
				remote.some((c) => c.metres > 0 && c.pan > 0.75),
				JSON.stringify(remote)
			);
			assert.equal(30 - (result.ammo & 255), result.accepted, JSON.stringify(result));
			await key('KeyR');
			await a.waitForFunction(() => window.mobpit.firearms().reloading > 0);
			await a.waitForFunction(() => window.mobpit.firearms().mag === 30 && (window.mobpit.firearms().ammo & 255) === 30);
			assert.ok((await cues(a, 'magin')).length);
			await key('Digit2');
			await a.waitForFunction(
				() => window.mobpit.firearms().weapon === 'rifle' && (window.mobpit.firearms().arms & 15) === 3
			);
			const draws = (await stats(a)).gpu[4];
			await a.mouse.down({ button: 'right' });
			await a.waitForFunction(
				(n) => window.mobpit.firearms().ads > 0.98 && window.mobpit.renderer.firearmStats()[4] > n,
				draws
			);
			await a.mouse.up({ button: 'right' });
			await a.evaluate(() => window.mobpit.renderer.look(0, 500));
			await key('KeyK');
			await a.keyboard.down('KeyB');
			await a.waitForFunction(() => window.mobpit.firearms().smoke === 0);
			await a.keyboard.up('KeyB');
			await Promise.all(
				[a, b].map((p) =>
					p.waitForFunction(() => window.mobpit.firearms().clouds > 0 && window.mobpit.firearms().bursts > 0)
				)
			);
			assert.equal((await stats(a)).throws, 1);
			assert.equal((await cues(b, 'hiss')).length, 1);
			await key('KeyH');
			await a.waitForFunction(
				() => window.mobpit.renderer.view() === 'third' && !document.body.classList.contains('fp-active')
			);
			assert.equal((await stats(a)).gpu[0], 0);
			assert.deepEqual([...scout.errors, ...hunter.errors], []);
		} finally {
			await server.stop();
		}
	}
);

// What is seen in the corners, not only what was drawn somewhere.
const corners = (page) =>
	page.evaluate(async () => {
		const bytes = await window.mobpit.renderer.readback();
		const [width, height] = new Uint32Array(bytes.slice(0, 8).buffer);
		const at = (x, y) => Array.from(bytes.subarray(8 + 4 * (y * width + x)).subarray(0, 3));
		return [at(4, 4), at(width - 5, 4), at(4, height - 5), at(width - 5, height - 5)];
	});

// Size a tap in rendered frames, independent of round trip latency to the
// test driver. The third frame delivers the release to the actual sampler.
async function pressPad(page, ...keys) {
	const before = await page.evaluate((keys) => {
		const frame = () => window.mobpit.renderer.firearmStats()[3];
		const start = frame();
		Object.defineProperty(navigator, 'getGamepads', {
			configurable: true,
			value: () => {
				const held = frame() < start + 2 ? keys : [];
				return [
					{
						connected: true,
						mapping: 'standard',
						id: 'Test controller',
						index: 0,
						axes: [0, 0, 0, 0],
						buttons: Array.from({ length: 17 }, (_, i) => ({ pressed: held.includes(i), value: +held.includes(i) }))
					}
				];
			}
		});
		return start;
	}, keys);
	await page.waitForFunction((before) => window.mobpit.renderer.firearmStats()[3] >= before + 3, before);
}

test(
	'a standard gamepad can fit, audition and take a weapon to practice without firing',
	{ timeout: 240_000 },
	async () => {
		const server = await startBrowserPit();
		try {
			const { page, errors } = await openPit(
				server,
				'webgpu',
				'Bench',
				'pit.0.0',
				{ yard: '1', debug: '0', s6k: '0', world: 'grid' },
				listen
			);
			await page.waitForFunction(() => window.mobpit.renderer.firearmStats()[3] > 2);
			await page.keyboard.press('KeyJ');
			await page.waitForFunction(() => window.mobpit.firearms().training.fighters.length === 1);
			await pressPad(page, 13);
			await page.waitForFunction(() => window.mobpit.firearms().training.fighters.length === 0);
			await page.waitForFunction(() => window.spaces.some((s) => s.left > 0 && s.right > 0));
			await page.waitForFunction(() => window.coast[0] > 0 && window.coast[1] > 0);
			await pressPad(page, 8);
			await page.waitForFunction(() => window.coast[0] === 0 && window.coast[1] === 0);
			assert.equal(await page.locator('.fp-panel[open]').getAttribute('data-tab'), 'bench');
			await pressPad(page, 15);
			await pressPad(page, 0);
			const selection = await stats(page);
			assert.equal(selection.id, 'rifle');
			await page.waitForFunction((n) => window.mobpit.renderer.firearmStats()[3] > n, selection.gpu[3]);
			assert.equal((await stats(page)).gpu[0], 3, 'the next workbench frame must show the selected rifle');
			await pressPad(page, 13);
			await pressPad(page, 13);
			await pressPad(page, 15);
			await pressPad(page, 0);
			assert.equal((await stats(page)).seed, 1);
			await pressPad(page, 7);
			assert.ok((await stats(page)).inspection[2] > 1);
			await pressPad(page, 11);
			assert.equal((await stats(page)).inspection[2], 1);
			// Wait out the mechanical sounds, then measure the actual post-gain
			// worklet output of the Fathom from the default listening position.
			await page.waitForFunction(() => window.habitatAudioRms() < 0.002, null, { polling: 40 });
			await Promise.all([
				page.waitForFunction(() => window.habitatAudioRms() > 0.005, null, { polling: 20 }),
				pressPad(page, 2)
			]);
			assert.equal((await cues(page, 'shot')).at(-1)?.kind, 3);
			assert.equal((await stats(page)).shot, 0);
			await pressPad(page, 5);
			assert.equal(await page.locator('.fp-panel').getAttribute('data-tab'), 'travel');
			await pressPad(page, 5);
			assert.equal(await page.locator('.fp-panel').getAttribute('data-tab'), 'controls');
			const volume = page.locator('[data-volume]');
			const before = Number(await volume.inputValue());
			await pressPad(page, 14);
			assert.equal(Number(await volume.inputValue()), before - 1);
			await pressPad(page, 1);
			assert.equal((await stats(page)).modal, false);
			assert.equal((await stats(page)).stance, 0);
			await pressPad(page, 4, 13);
			await page.waitForFunction(() => !!window.mobpit.firearms().training.warden);
			assert.equal((await stats(page)).grenades, 2);
			assert.equal((await stats(page)).smoke, 1);
			assert.deepEqual(errors, []);
		} finally {
			await server.stop();
		}
	}
);
