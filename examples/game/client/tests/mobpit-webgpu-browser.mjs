/** Opt-in, real Chromium WebGPU QA against an isolated celld and gateway. */
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import test from 'node:test';
import { BUTTON, isMob, mobFields, PIT_WORLD, playerFields } from '../src/generated/mobpit/index.ts';
import { createMobPitClient, MobPitApi } from '../src/mobpit/client.ts';
import { DevApi } from '../src/shared/dev-api.ts';
import { memoryStorage, sleep, until } from './helpers/demo-server.mjs';
import { ADMIN_SECRET } from './helpers/mobpit.mjs';
import { delayRoomAdmission, openPit, picture, startBrowserPit } from './helpers/webgpu-browser.mjs';

const screenshotDir = process.env.MOBPIT_WEBGPU_SCREENSHOTS;
async function screenshot(page, name) {
	if (!screenshotDir) return;
	mkdirSync(screenshotDir, { recursive: true });
	await picture(page, { path: join(screenshotDir, `${name}.png`) });
}

/** Decode the two real compositor captures in Chromium, avoiding a second
 * PNG dependency. The mean is the absolute RGB-channel error on 0–255. */
async function imageDifference(page, captures) {
	return page.evaluate(
		async (images) => {
			const pixels = await Promise.all(
				images.map(async (image) => {
					const bitmap = await createImageBitmap(await (await fetch(`data:image/png;base64,${image}`)).blob());
					const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
					const context = canvas.getContext('2d');
					context.drawImage(bitmap, 0, 0);
					bitmap.close();
					return context.getImageData(0, 0, canvas.width, canvas.height).data;
				})
			);
			let total = 0;
			for (let i = 0; i < pixels[0].length; i += 4) {
				for (let channel = 0; channel < 3; channel++) total += Math.abs(pixels[0][i + channel] - pixels[1][i + channel]);
			}
			return total / ((pixels[0].length / 4) * 3);
		},
		captures.map((capture) => capture.toString('base64'))
	);
}

async function checkRenderer(tab) {
	assert.deepEqual(tab.errors, []);
	if (await tab.page.locator('#webgpu-status').count()) {
		assert.equal(
			await tab.page.locator('#webgpu-status').evaluate((el) => el.hidden),
			true,
			await tab.page.locator('#webgpu-status').textContent()
		);
		assert.ok(await tab.page.evaluate(() => window.mobpit.renderer.triangles() > 0));
	}
}

/** Across identical pointer gestures, compare the settled orbit, then wheel zoom. */
async function cameraGesture(tab, gpu) {
	const { page } = tab;
	await page.bringToFront();
	const camera = () =>
		page.evaluate((isGpu) => {
			const g = window.mobpit;
			return isGpu ? Array.from(g.renderer.cameraState()) : [g.camera.alpha, g.camera.beta, g.camera.radius];
		}, gpu);
	const before = await camera();
	await page.mouse.move(640, 350);
	await page.mouse.down();
	await page.mouse.move(740, 390, { steps: 12 });
	await page.mouse.up();
	await page.waitForTimeout(1300);
	const rotated = await camera();
	await page.mouse.wheel(0, 100);
	await page.waitForTimeout(1300);
	const zoomed = await camera();
	return [rotated[0] - before[0], rotated[1] - before[1], zoomed[2] - rotated[2]];
}

test('WebGPU and Babylon orbit, zoom and presentation agree across the four biomes', { timeout: 240_000 }, async () => {
	const h = await startBrowserPit();
	try {
		// Rooms with few buildings, for each of which Babylon draws a plain stand-in,
		// and with nothing behind the player that the WebGPU camera would rise over.
		for (const [biome, zone] of [
			[0, 'pit.3.4'],
			[1, 'pit.-3.-1'],
			[2, 'pit.6.0'],
			[3, 'pit.4.0']
		]) {
			const tabs = await Promise.all([openPit(h, 'babylon', `Babylon-${biome}`, zone), openPit(h, 'webgpu', `WebGPU-${biome}`, zone)]);
			for (const tab of tabs) {
				await tab.page.waitForFunction((expected) => {
					const p = window.mobpit.pit;
					const hello = p.hello();
					return p.pures.loaded() && p.pures.pitRoom({ seed: hello.seed, x: hello.roomX, y: hello.roomY }).biome === expected;
				}, biome);
				// Freeze only the drawn pose for repeatable visual comparisons.
				// The real clients and rooms continue to run on the isolated server.
				await tab.page.evaluate(() => {
					const g = window.mobpit;
					const mine = g.client.render().find((e) => e.predicted);
					const { seed, roomX, roomY } = g.pit.hello();
					const [z] = g.pit.pures.floorPatch({ seed, roomX, roomY, x: 4.5, y: 4.5, radius: 0, rings: 1, segments: 4 });
					const fixed = { ...mine, fields: { ...mine.fields, x: 4.5, y: 4.5, z, face: 0, hp: 100, dead: false, swing: 0 } };
					g.client.render = () => [fixed];
					const world = g.pit.world.bind(g.pit);
					g.pit.world = () => ({ ...world(), weather: window.calibrationWeather ?? 0 });
				});
				await tab.page.addStyleTag({ content: 'body > :not(.stage), .labels { visibility: hidden !important; }' });
			}
			for (let weather = 0; weather < 4; weather++) {
				await Promise.all(
					tabs.map(({ page }) =>
						page.evaluate((value) => {
							window.calibrationWeather = value;
						}, weather)
					)
				);
				await sleep(2350);
				const captures = await Promise.all(tabs.map(({ page }) => picture(page)));
				if (screenshotDir) {
					mkdirSync(screenshotDir, { recursive: true });
					captures.forEach((capture, i) =>
						writeFileSync(join(screenshotDir, `biome-${biome}-weather-${weather}-${i === 0 ? 'babylon' : 'webgpu'}.png`), capture)
					);
				}
				// Storm lightning is independently randomized in the two clients.
				// The steady-weather captures must have matching authored colors,
				// fog, geometry and framing (with a margin for GPU rasterization).
				if (weather !== 0) {
					const error = await imageDifference(tabs[0].page, captures);
					console.log(`biome ${biome} weather ${weather}: mean RGB error ${error.toFixed(2)}`);
					assert.ok(error < 5, `biome ${biome}, weather ${weather}: ${error.toFixed(2)} mean RGB error`);
				}
				for (const tab of tabs) await checkRenderer(tab);
			}
			if (biome === 1) {
				const babylon = await cameraGesture(tabs[0], false);
				const gpu = await cameraGesture(tabs[1], true);
				console.log('camera gesture [alpha rad, beta rad, zoom m]', { babylon, gpu });
				assert.ok(Math.abs(babylon[0] - gpu[0]) < 0.15, 'orbit yaw');
				assert.ok(Math.abs(babylon[1] - gpu[1]) < 0.1, 'orbit pitch');
				assert.ok(Math.abs(babylon[2] - gpu[2]) < 0.5, 'wheel distance');
				// Include bodies whose centres are clipped while the outer
				// edge of a slam warning still reaches the rotated view.
				const result = await tabs[1].page.evaluate(() => {
					const { renderer, pit } = window.mobpit;
					const { seed, roomX, roomY } = pit.hello();
					const room = [roomX * 40, roomY * 40];
					let edges = 0;
					let outside = 0;
					for (let x = -20; x <= 20; x += 2) {
						for (let y = -20; y <= 20; y += 2) {
							const projects = (a, b) => renderer.project(room[0] + a, 1, room[1] + b).length === 2;
							const center = projects(x, y);
							const expected = center || projects(x + 3, y) || projects(x - 3, y) || projects(x, y + 3) || projects(x, y - 3);
							if (renderer.visible(room[0] + x, 1, room[1] + y, 3) !== expected) throw new Error(`culling disagrees at ${x},${y}`);
							if (!expected) outside++;
							else if (!center) edges++;
						}
					}
					// The doorway frame runs setFocus before visibility checks and
					// before rendering the next camera. The drawn pose is still fixed.
					const point = [room[0] + 4.5, 1, room[1] + 4.5];
					const before = Array.from(renderer.project(...point));
					renderer.setFocus(seed, roomX + 1, roomY);
					const after = Array.from(renderer.project(...point));
					const visible = renderer.visible(...point, 0);
					renderer.setFocus(seed, roomX, roomY);
					return { edges, outside, before, after, visible };
				});
				assert.ok(result.edges > 0 && result.outside > 0);
				assert.equal(result.before.length, 2);
				assert.deepEqual(result.after, result.before, 'projection follows the last rendered camera across a rebase');
				assert.ok(result.visible, 'a focus change alone cannot cull the visible body');
			}
			await Promise.all(tabs.map(({ page }) => page.close()));
		}
	} finally {
		await h.stop();
	}
});

test('WebGPU spends one idle step on a direction tap before the next animation frame', { timeout: 120_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await openPit(h, 'webgpu', 'FirstStep', 'pit.0.0', {},
			page => delayRoomAdmission(page, 'pit.0.0', 3000, { onDemand: true }));
		await page.waitForFunction(() => window.mobpit.pit.arrival.snapshot()?.status === 'playable');
		// Steps sent before the place was playable may still be unanswered. Only
		// those after them can leave one to spend at once.
		const start = await page.evaluate(() => {
			const { pending, lastAck } = window.mobpit.client.predictor;
			return pending.at(-1)?.seq ?? lastAck;
		});
		await page.waitForFunction(seq => {
			const { client } = window.mobpit;
			return client.predictor.lastAck >= seq + 5 && !client.waitingInputs;
		}, start);
		const press = () => page.evaluate(() => {
			const { client } = window.mobpit;
			const p = client.predictor;
			const before = client.predicted();
			const pending = p.pending.length;
			const seq = p.pending.at(-1)?.seq ?? p.lastAck;
			const key = (type, repeat = false, target = window) =>
				target.dispatchEvent(new KeyboardEvent(type, { code: 'KeyD', repeat, bubbles: true }));
			const text = document.body.appendChild(document.createElement('input'));
			key('keydown', false, text);
			key('keyup', false, text);
			text.remove();
			const typed = p.pending.some(step => step.seq > seq);
			key('keydown');
			key('keydown', true);
			key('keyup');
			const after = client.predicted();
			return { typed, seq, pending, ack: p.lastAck, sent: p.pending.filter(step => step.seq > seq),
				moved: after.x !== before.x || after.y !== before.y };
		});
		for (const delayed of [false, true]) {
			if (delayed) {
				// Hold replies until the client has started omitting duplicate
				// idle commands. Give it another three command ticks at 30 Hz.
				await page.waitForFunction(() => {
					const { client } = window.mobpit;
					const body = client.predicted();
					return !client.waitingInputs && !body.vx && !body.vy;
				});
				await page.evaluate(() => window.holdRoomUpdates());
				await page.waitForFunction(() => window.mobpit.client.predictor.pending.length >= 12);
				await page.waitForTimeout(100);
			}
			const tap = await press();
			if (delayed) assert.ok(tap.pending >= 12, 'room replies are still held at keydown');
			assert.equal(tap.typed, false);
			assert.equal(tap.sent.length, 1, delayed ? 'with idle updates suppressed' : 'after joining');
			assert.ok(tap.sent[0].seq > tap.ack && tap.moved);
			await page.waitForFunction(seq => window.mobpit.client.predictor.lastAck > seq, tap.seq + 2);
		}
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});

test('WebGPU turns the local avatar before acknowledgment and holds it still while dead', { timeout: 120_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await openPit(h, 'webgpu', 'LookAhead', 'pit.0.0');
		const turn = await page.evaluate((aim) => {
			const { client } = window.mobpit;
			const before = client.predictor.authoritative();
			const yaw = before.face > 0 ? -1 : 1;
			const input = { mx: 0, my: 0, buttons: aim, yaw, pitch: 0, shot: 0, delayMs: 0 };
			// Step a confirmed death without waiting for combat or changing the live replay queue.
			const dead = { ...before, dead: true, hp: 0 };
			const held = client.predictor.step(dead, { ...input, mx: 127 }, 1000 / 30);
			const seq = client.sendInput(input);
			// No WebSocket response can run inside this synchronous call.
			return {
				dead, held, seq, yaw, before: before.face, confirmed: client.predictor.authoritative().face,
				predicted: client.predicted().face, ack: client.predictor.lastAck
			};
		}, BUTTON.aim);
		assert.deepEqual(turn.held, turn.dead);
		assert.ok(turn.seq > turn.ack);
		assert.equal(turn.confirmed, turn.before);
		assert.equal(turn.predicted, turn.yaw);
		await page.waitForFunction((seq) => window.mobpit.client.predictor.lastAck >= seq, turn.seq);
		const [actual, local] = await page.evaluate(() => {
			const { client } = window.mobpit;
			return [client.predictor.authoritative().face, client.predicted().face];
		});
		assert.ok(Math.abs(actual - turn.yaw) < 2 * Math.PI / 256, 'server angle within one wire step');
		assert.equal(local, actual);
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});

/** The browser pages observe the real boss fight and the same live content protocol. */
test('multiplayer boss fight and content rollout are visible in WebGPU and Babylon', { timeout: 240_000 }, async () => {
	const h = await startBrowserPit();
	const party = [];
	try {
		const api = new MobPitApi(h.server.httpUrl, h.server.roomsUrl);
		const bot = (name) =>
			createMobPitClient({
				api: new DevApi({ base: h.server.httpUrl, name: () => name, storage: memoryStorage() }),
				roomsBase: h.server.roomsUrl,
				neighbours: false
			});
		const scout = bot('Scout');
		party.push(scout);
		await scout.pures.ready;
		const bossRoom = [0, 1, 2]
			.flatMap((x) => [0, 1, 2].map((y) => [x, y]))
			.find(([x, y]) => scout.pures.pitRoom({ seed: PIT_WORLD.defaultSeed, x, y }).boss);
		assert.ok(bossRoom);
		const zone = `pit.${bossRoom[0]}.${bossRoom[1]}`;
		const gpu = await openPit(h, 'webgpu', 'GpuParty', zone);
		const babylon = await openPit(h, 'babylon', 'BabylonParty', zone);
		const tabs = [gpu, babylon];
		for (const [tab, other] of [
			[gpu, 'BabylonParty'],
			[babylon, 'GpuParty']
		]) {
			await tab.page.waitForFunction((name) => window.mobpit.client.render().some((e) => e.fields.name === name && !e.stale), other);
			await tab.page.evaluate(() => {
				window.bossDownSeen = false;
				window.mobpit.pit.on('bossDown', () => {
					window.bossDownSeen = true;
				});
			});
		}
		const fighters = ['Ana', 'Bo', 'Cy', 'Di'].map(bot);
		party.push(...fighters);
		await Promise.all(fighters.map((p) => p.client.connect(zone)));
		await Promise.all(fighters.map((p) => p.ready));
		let fell = false;
		fighters[0].on('bossDown', () => {
			fell = true;
		});
		const boss = () => fighters[0].client.render().find((e) => isMob(e) && e.zoneId === zone && mobFields(e).tier === 4 && !e.stale);
		await until(() => boss() !== undefined, 10_000, 'boss replicated');
		await gpu.page.keyboard.press('KeyR');
		await babylon.page.keyboard.press('KeyR');
		const deadline = Date.now() + 120_000;
		while (!fell && Date.now() < deadline) {
			const b = boss();
			for (const player of fighters) {
				const me = player.me();
				let input = { mx: 0, my: 0, buttons: 0 };
				if (b && me) {
					const at = playerFields(me),
						target = mobFields(b);
					const dx = target.x - at.x,
						dy = target.y - at.y;
					const d = Math.max(Math.hypot(dx, dy), 1e-3);
					const near = d < 2.6,
						k = (near ? 40 : 127) / d;
					input = { mx: Math.round(dx * k), my: Math.round(dy * k), buttons: near ? BUTTON.attack : 0 };
				}
				player.client.sendInput(input);
			}
			await sleep(1000 / 30);
		}
		assert.ok(fell, 'boss fell in multiplayer');
		for (const tab of tabs) {
			await tab.page.waitForFunction(() => window.bossDownSeen && window.mobpit.pit.world()?.bossDown, null, { timeout: 20_000 });
			await checkRenderer(tab);
		}
		await screenshot(gpu.page, 'webgpu-boss-down');
		for (const player of fighters) player.close();
		const old = await openPit(h, 'webgpu', 'OldGpu', zone, { old: '1' });
		tabs.push(old);
		await api.rollout(ADMIN_SECRET, { version: 'frostfall', notes: 'Browser rollout verification', freezeMs: 2500 });
		await Promise.all(
			tabs.map(({ page }) =>
				page.waitForFunction(
					() => window.mobpit.pit.content().frozen && getComputedStyle(document.querySelector('.pit-freeze')).display !== 'none',
					null,
					{ timeout: 12_000 }
				)
			)
		);
		await screenshot(gpu.page, 'webgpu-frozen');
		await Promise.all(
			[gpu, babylon].map(({ page }) =>
				page.waitForFunction(() => window.mobpit.pit.content().version === 'frostfall' && !window.mobpit.pit.content().frozen, null, {
					timeout: 20_000
				})
			)
		);
		await old.page.waitForFunction(
			() => window.mobpit.pit.content().stale && getComputedStyle(document.querySelector('.pit-stale')).display !== 'none',
			null,
			{ timeout: 20_000 }
		);
		for (const tab of tabs) await checkRenderer(tab);
		await screenshot(gpu.page, 'webgpu-frostfall');
		console.log('boss fight, cross-render multiplayer, freeze, resume and old-client banner passed');
	} finally {
		for (const player of party) player.close();
		await h.stop();
	}
});

/** Samples the actual Wasm linear memory, JS heap after GC, and Chromium process RSS. */
async function memorySampler(h, page) {
	const session = await page.context().newCDPSession(page);
	const system = await h.browser.newBrowserCDPSession();
	await session.send('Performance.enable');
	return async () => {
		await session.send('HeapProfiler.collectGarbage');
		const metrics = Object.fromEntries((await session.send('Performance.getMetrics')).metrics.map((m) => [m.name, m.value]));
		const processInfo = (await system.send('SystemInfo.getProcessInfo')).processInfo.filter((p) => ['renderer', 'GPU'].includes(p.type));
		let rss = null;
		if (process.platform !== 'win32') {
			const sizes = processInfo.map((p) => {
				try {
					return Number(execFileSync('ps', ['-o', 'rss=', '-p', String(p.id)], { encoding: 'utf8' }).trim()) * 1024 || 0;
				} catch {
					return 0;
				}
			});
			rss = sizes.reduce((a, b) => a + b, 0);
		}
		const sample = await page.evaluate(async () => {
			const g = window.mobpit;
			const wasm = await (await import('/mobpit-renderer/mobpit_renderer.js')).default();
			return {
				frame: Number(g.renderer.info().match(/frame (\d+)/)?.[1]),
				now: performance.now(),
				wasm: wasm.memory.buffer.byteLength,
				shots: g.pit.rangedStats.shots,
				zone: g.pit.room(),
				pools: g.feel().pools
			};
		});
		return { ...sample, jsHeap: metrics.JSHeapUsedSize, rss };
	};
}

test('pooled effects stay reusable during sustained shooting and repeated rendered handoffs', { timeout: 600_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const gpu = await openPit(h, 'webgpu', 'SoakGpu', 'pit.23.-6');
		const { page } = gpu;
		await page.waitForTimeout(1500);
		const pooling = await page.evaluate(() => {
			const view = window.mobpit.renderer;
			const effect = (id, points, normal) => ({ id, points, normal, color: 0xff3b5c, radius: 0.05, born: 1, opacity: 0.5 });
			const burst = (cycle) => [
				effect(`beam-${cycle}`, [
					[1, 1, 1],
					[2, 2, 1],
					[4, 2, 1]
				]),
				effect(`spark-${cycle}`, [[2, 2, 1]], [0, 0, 1]),
				effect(`marker-${cycle}`, [[4, 2, 1]])
			];
			view.effects(JSON.stringify(burst(0)));
			view.effects('[]');
			const start = Array.from(view.effectStats());
			for (let cycle = 1; cycle <= 150; cycle++) {
				view.effects(JSON.stringify(burst(cycle)));
				view.effects('[]');
			}
			return { start, end: Array.from(view.effectStats()) };
		});
		assert.equal(pooling.end[6], pooling.start[6], 'no new effect slots after warmup');
		assert.equal(pooling.end[8], pooling.start[8], 'no new mesh allocations after warmup');
		assert.equal(pooling.end[7] - pooling.start[7], 450, 'all 450 effects reused slots');
		const sample = await memorySampler(h, page);
		const before = await sample();
		const pos = () =>
			page.evaluate(() => {
				const p = window.mobpit.pit;
				const me = p.me();
				return { x: me?.fields.x, y: me?.fields.y, zone: p.room(), active: p.client.predictor?.active };
			});
		// The seeded coastal rooms share a clear east-west lane along y=0.
		const steerDeadline = Date.now() + 10_000;
		while (Math.abs((await pos()).y) > 0.55 && Date.now() < steerDeadline) {
			const current = await pos();
			const key = current.y > 0 ? 'KeyS' : 'KeyW';
			await page.keyboard.down(key);
			await page.waitForTimeout(100);
			await page.keyboard.up(key);
		}
		assert.ok(Math.abs((await pos()).y) <= 1.5, 'aligned with the lane');
		const metrics = [];
		for (const [target, key] of [
			['pit.24.-6', 'KeyD'],
			['pit.25.-6', 'KeyD'],
			['pit.26.-6', 'KeyD'],
			['pit.25.-6', 'KeyA'],
			['pit.24.-6', 'KeyA'],
			['pit.23.-6', 'KeyA']
		]) {
			const started = Date.now();
			let nextShot = started;
			let steering;
			await page.keyboard.down(key);
			try {
				for (;;) {
					const p = await pos();
					if (p.zone === target && p.active) break;
					const now = Date.now();
					assert.ok(now - started < 45_000, `handoff to ${target}: ${JSON.stringify(p)}`);
					// Current crosses the channel. Steer back toward the
					// original lane while holding forward and firing as usual.
					const correction = Math.abs(p.y) > 0.5 ? p.y > 0 ? 'KeyS' : 'KeyW' : undefined;
					if (correction !== steering) {
						if (steering) await page.keyboard.up(steering);
						if (correction) await page.keyboard.down(correction);
						steering = correction;
					}
					if (now >= nextShot) {
						await page.keyboard.press('KeyR');
						nextShot = now + 500;
					}
					await page.waitForTimeout(105);
				}
			} finally {
				if (steering) await page.keyboard.up(steering);
				await page.keyboard.up(key);
			}
			await checkRenderer(gpu);
			metrics.push(await sample());
		}
		const seconds = Number(process.env.MOBPIT_WEBGPU_SOAK_S ?? 120);
		const untilTime = Date.now() + seconds * 1000;
		const shooting = [];
		let nextSample = Date.now() + 30_000;
		while (Date.now() < untilTime) {
			await page.keyboard.press('KeyR');
			await page.waitForTimeout(500);
			if (Date.now() >= nextSample) {
				await checkRenderer(gpu);
				shooting.push(await sample());
				nextSample += 30_000;
			}
		}
		await page.waitForTimeout(4200);
		const after = await sample();
		const fps = ((after.frame - before.frame) * 1000) / (after.now - before.now);
		assert.ok(fps > 0 && after.shots > before.shots, 'live renderer continues shooting');
		assert.ok(after.pools.reused > before.pools.reused, 'gameplay reused effects');
		assert.equal(after.pools.beams.active + after.pools.sparks.active + after.pools.markers.active, 0, 'all effects expired');
		await checkRenderer(gpu);
		console.log('render soak', JSON.stringify({ fps, before, crossings: metrics, shooting, after }));
		await screenshot(page, 'webgpu-after-soak');
	} finally {
		await h.stop();
	}
});
