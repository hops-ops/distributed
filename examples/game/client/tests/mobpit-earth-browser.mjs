/** Two independent clients join a fresh celld room. Exercise the command,
 * transient effect, persistent replica and both Wasm prediction surfaces. */
import assert from 'node:assert/strict';
import test from 'node:test';
import { BUTTON, PIT_WORLD } from '../src/generated/mobpit/index.ts';
import { alignWithDoorway, compactAdapter, openPit, startBrowserPit } from './helpers/webgpu-browser.mjs';

const road = 'pit.4.0';
const software = process.env.MOBPIT_WEBGPU_SWIFTSHADER === '1';
const pageOptions = { viewport: { width: 640, height: 360 }, deviceScaleFactor: software ? 0.25 : 1 };
const timeout = software ? 240_000 : 150_000;

test('an unedited pond is visible before a spill and returns after the local water drains', { timeout }, async () => {
	const h = await startBrowserPit();
	try {
		const page = await h.browser.newPage(pageOptions);
		await page.route(h.url + '/', route => route.fulfill({
			contentType: 'text/html',
			body: '<style>*{margin:0}</style><canvas style="width:100vw;height:100vh"></canvas>'
		}));
		await page.goto(h.url);
		const fraction = await page.evaluate(async seed => {
			const glue = await import('/mobpit-renderer/mobpit_renderer.js');
			await glue.default();
			const canvas = document.querySelector('canvas');
			const r = await glue.PitRenderer.mount(canvas, true, undefined, false, undefined, () => true);
			r.spareShaders();
			r.setCamera(1.65, 0.62, 7.7);
			r.setFocus(seed, 0, 0);
			r.setFollow(11.2, -0.26, -16.5, 2000);
			r.setDaylight(14.8, 0.48, 0, true);
			r.setReducedMotion(true);
			r.setWeather(0);
			// The pond beside the south wall in the origin room. A dry
			// survey lowers only the water surface. Leave the bed intact.
			const side = Math.sqrt(glue.terrainSamples(seed, 0, 0).length);
			const middle = (side - 1) / 2;
			const dry = [];
			for (let y = -40; y <= -22; y++) {
				const start = (y + middle) * side + middle + 10;
				dry.push(start & 255, start >> 8, 27);
				for (let i = 0; i < 27; i++) dry.push(0, 128);
			}
			const queue = canvas.getContext('webgpu').getConfiguration().device.queue;
			const frame = async ms => { r.render(ms); await queue.onSubmittedWorkDone(); };
			for (let i = 0; i < 9; i++) await frame(64);
			const capture = async levels => {
				if (!r.observePools(seed, 0, 0, new Uint8Array(levels))) throw Error('room missing');
				await frame(0);
				return r.readback();
			};
			const wet = await capture([]);
			const bed = await capture(dry);
			const restored = await capture([]);
			// Only count channels that return to their starting values.
			let different = 0;
			for (let i = 8; i < wet.length; i++) {
				if (Math.abs(wet[i] - restored[i]) <= 3 && Math.abs(wet[i] - bed[i]) > 10) different++;
			}
			return different / (wet.length - 8);
		}, PIT_WORLD.defaultSeed);
		assert.ok(fraction > 0.015, `no visible change when draining the pond (${fraction})`);
	} finally {
		await h.stop();
	}
});

async function join(h, name, { late, compact } = {}) {
	// On SwiftShader a running world can starve a second context's shader
	// validation. Keep both players rendering on independent software GPUs.
	const player = late && software ? await h.newBrowser() : h;
	const tab = await openPit(player, name, road,
		{ world: 'habitats', season: 'summer', weather: 'fair', hour: '15', grass: 'lush' },
		async p => {
			p.setDefaultTimeout(software ? 90_000 : 60_000);
			if (compact) await compactAdapter(p);
		}, pageOptions);
	const { page } = tab;
	await page.waitForFunction(() => window.mobpit.pit.arrival.snapshot()?.status === 'playable'
		&& window.mobpit.client.authority?.connection.canSendInput() && window.mobpit.renderer.grassStats()[4] > 0);
	await page.evaluate(({ chargeMask, dive }) => {
		const { renderer, client, pit } = window.mobpit;
		const { seed, roomX, roomY } = pit.hello();
		// Count the actual outbound commands too. A server cooldown could
		// hide an extra input from a held key or a chart shortcut.
		const shots = [], sent = { frames: 0, charges: 0, dives: 0 };
		const send = client.sendInput.bind(client);
		client.sendInput = (input, dt) => {
			sent.frames++;
			if ((input.buttons & chargeMask) === chargeMask) sent.charges++;
			if (input.buttons & dive) sent.dives++;
			return send(input, dt);
		};
		pit.on('blast', b => shots.push(b));
		// The ground, map and prediction caches take their bytes from the
		// latest replica. Other players render on an older timeline.
		const cuts = () => client.authority?.replica.entities().find(row => row.kind === 4)?.fields.earth;
		const chart = () => {
			const { roomX, roomY } = pit.hello();
			return JSON.parse(renderer.chartSurvey()).find(t => t.x === roomX && t.y === roomY);
		};
		window.earth = {
			shots, sent,
			survey: () => {
				const data = cuts(), tile = chart();
				if (data && tile) return { cuts: Array.from(data), posts: tile.earth ?? [], roofs: tile.roofs ?? [], shots };
			},
			chartDepth: () => {
				const { minX, minY, cell, nx } = pit.pures.terrain({ seed, x: roomX, y: roomY });
				const index = ((4.5 - minY) / cell) * nx + (-0.5 - minX) / cell;
				return Math.abs(chart()?.earth?.find(([k]) => k === index)?.[1] ?? 0);
			},
			ground: () => pit.pures.floorPatch({ seed, roomX, roomY, x: -0.5, y: 4.5, radius: 0, rings: 1, segments: 4 })[0],
			report: () => Array.from(cuts() ?? [])
		};
		// Face west from the first spawn, across five metres of forest road.
		renderer.setCamera(0, 0.83, 8);
	}, { chargeMask: BUTTON.fire | BUTTON.bedTwo, dive: BUTTON.dive });
	return tab;
}

async function holdButton(page, ...buttons) {
	const start = await page.evaluate(() => {
		const pad = { id: 'test', index: 0, mapping: 'standard', connected: true,
			axes: [0, 0, 0, 0], buttons: Array.from({ length: 17 }, () => ({ pressed: false, value: 0 })) };
		Object.defineProperty(navigator, 'getGamepads', { value: () => [pad], configurable: true });
		return window.earth.sent.frames;
	});
	// A button held on connect is ignored. Wait for a neutral input tick.
	// On a software compositor the game may be between display frames.
	await page.waitForFunction(n => window.earth.sent.frames > n, start, { polling: 20 });
	await page.evaluate(indices => {
		const [pad] = navigator.getGamepads();
		for (const index of indices) pad.buttons[index] = { pressed: true, value: 1 };
	}, buttons);
}

/** Takes a charge from the wheel. The charges are three sectors on from the hands. */
async function takeCharge(page, name, steps = 0) {
	await page.keyboard.down('Tab');
	for (let i = 0; i < 3; i++) await page.keyboard.press('ArrowRight');
	for (let i = 0; i < steps; i++) await page.keyboard.press('ArrowDown');
	// A press of an arrow counts with the next frame.
	await page.waitForFunction(name => document.querySelector('.wheel-hub b').textContent === name, name);
	await page.keyboard.up('Tab');
}

async function checkCharges(page, expected) {
	const current = await page.evaluate(() => window.earth.sent.frames);
	await page.waitForFunction(start => window.earth.sent.frames >= start + 16, current);
	assert.equal(await page.evaluate(() => window.earth.sent.charges), expected);
}

async function checkDelayedSnapshot(page, expected) {
	await page.waitForFunction(bytes => {
		const { client, pit } = window.mobpit;
		const row = client.render().find(r => !r.stale && r.kind === 4 && r.zoneId === pit.room());
		const cuts = row?.fields.earth;
		return cuts?.length === bytes.length && cuts.every((v, i) => v === bytes[i]);
	}, expected);
}

test('orbit and first-person charges cut the same road for both players', { timeout: 2 * timeout }, async () => {
	const h = await startBrowserPit();
	try {
		const first = await join(h, 'Dig');
		const { page } = first;
		const before = await page.evaluate(() => window.earth.ground());
		assert.deepEqual(await page.evaluate(() => window.earth.report()), []);
		// Weather, chart, pet and editor shortcuts must never fire the weapon.
		await page.keyboard.press('KeyT');
		await page.keyboard.press('Control+KeyZ');
		await page.keyboard.press('KeyY');
		await page.keyboard.press('Control+Shift+KeyX');
		await page.keyboard.down('KeyX');
		await page.waitForFunction(() => window.earth.sent.dives > 0);
		await page.keyboard.up('KeyX');
		await page.keyboard.press('KeyB');
		await page.locator('#habitat-controls').waitFor();
		await page.keyboard.press('Shift+KeyX');
		await page.keyboard.press('KeyB');
		await page.locator('#habitat-controls').waitFor({ state: 'hidden' });
		await page.keyboard.press('KeyM');
		await page.waitForSelector('.pit-rooms.chart-open');
		await page.keyboard.press('KeyZ');
		await page.keyboard.press('Shift+KeyX');
		await page.keyboard.press('KeyM');
		await page.waitForSelector('.pit-rooms.chart-open', { state: 'detached' });
		await page.keyboard.press('Digit9');
		await page.locator('#pit-pet-list').waitFor();
		await page.keyboard.press('KeyZ');
		await page.keyboard.press('Shift+KeyZ');
		await page.keyboard.press('Escape');
		await page.locator('#pit-pet-list').waitFor({ state: 'hidden' });
		await holdButton(page, 12); // D-pad Up is free for companion orders.
		await checkCharges(page, 0);
		assert.deepEqual(await page.evaluate(() => window.earth.shots), []);
		await page.keyboard.down('KeyZ');
		try {
			await page.waitForFunction(z => window.earth.shots.length > 0 && window.earth.ground() < z - 1, before);
			// An auto-repeat keydown must not trigger another blast after cooldown.
			await page.waitForTimeout(650);
			await page.keyboard.down('KeyZ');
			await checkCharges(page, 1);
		} finally {
			await page.keyboard.up('KeyZ');
		}
		const { shots, ground, report } = await page.evaluate(() => ({
			shots: window.earth.shots, ground: window.earth.ground(), report: window.earth.report()
		}));
		assert.equal(shots.length, 1);
		assert.equal(shots[0].size, 1);
		// Collision updates on receipt of the replica. The map samples the
		// displayed mesh, which can still be on the previous frame.
		await page.waitForFunction(() => window.earth.chartDepth() > 0);
		const lost = await page.evaluate(() => window.earth.chartDepth());
		assert.ok(Math.abs(before - ground - lost) < 1e-4);
		assert.ok(Math.hypot(shots[0].x + 0.5, shots[0].y - 4.5) < 0.12);
		assert.ok(report.length > 0 && report.length < 256);
		const late = await join(h, 'Survey', { late: true });
		await late.page.waitForFunction(z => window.earth.ground() === z && window.earth.chartDepth() > 0, ground);
		assert.deepEqual(await late.page.evaluate(() => window.earth.report()), report);
		assert.deepEqual(await late.page.evaluate(() => window.earth.shots), []);
		assert.equal(await late.page.evaluate(() => window.earth.chartDepth()), lost);
		// Aim down at the player's feet using the controller. Leave RT held
		// for longer than cooldown and check the live observer also updates.
		await late.page.bringToFront();
		await late.page.keyboard.press('KeyV');
		await late.page.waitForFunction(() => window.mobpit.renderer.view() === 'first');
		const source = await late.page.evaluate(() => {
			const { renderer, pit } = window.mobpit;
			renderer.look(0, 1.15 / 0.0025);
			const { x, y } = pit.me().fields;
			return { x, y };
		});
		await takeCharge(late.page, 'Small charge');
		await holdButton(late.page, 7);
		await late.page.waitForFunction(n => window.earth.shots.length && window.earth.report().length > n, report.length);
		const update = await late.page.evaluate(() => window.earth.report());
		await page.waitForFunction(n => window.earth.shots.length > 1 && window.earth.report().length === n, update.length);
		assert.deepEqual(await page.evaluate(() => window.earth.report()), update);
		await checkCharges(late.page, 1);
		const live = await late.page.evaluate(() => window.earth.shots);
		assert.equal(live.length, 1);
		assert.ok(Math.hypot(live[0].x - source.x, live[0].y - source.y) < 1.45);
		assert.deepEqual(await page.evaluate(() => window.earth.shots.slice(1)), live);
		assert.deepEqual([...first.errors, ...late.errors], []);
	} finally {
		await h.stop();
	}
});

test('a blast stays in its own room through a real handoff and return', { timeout }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await join(h, 'DigAndReturn');
		await page.keyboard.press('KeyZ');
		await page.waitForFunction(() => window.earth.survey()?.posts.length > 0);
		const saved = await page.evaluate(() => window.earth.survey());
		assert.ok(saved.cuts.length > 0);
		assert.equal(saved.shots.length, 1);
		await checkDelayedSnapshot(page, saved.cuts);
		// Sample the movement Wasm, which has its own terrain cache. A room
		// report can be identical even if the predictor applied it twice.
		const predictedFloor = () => page.evaluate(async () => {
			const { pitStepFields } = await import('/mobpit-renderer/mobpit_renderer.js');
			const { seed, roomX, roomY } = window.mobpit.pit.hello();
			let state = new Float64Array(15);
			state[0] = -0.5;
			state[1] = 4.5;
			state[6] = window.earth.ground();
			const idle = new Float64Array(7);
			for (let tick = 0; tick < 30; tick++) state = pitStepFields(state, idle, seed, roomX, roomY);
			return state[6];
		});
		const floor = await predictedFloor();
		// Turn north, with A and D aligned to the east-west passage.
		await page.evaluate(() => window.mobpit.renderer.setCamera(-Math.PI / 2, 0.84, 8));
		for (const [target, key] of [['pit.5.0', 'KeyD'], [road, 'KeyA']]) {
			await alignWithDoorway(page, software ? 90_000 : 15_000);
			await page.keyboard.down(key);
			try {
				// Release just past the 20.5 m handoff line. Holding a movement key
				// until Welcome can queue a run across the entire next room.
				await page.waitForFunction(({ zone, sign }) => {
					const { pit } = window.mobpit;
					return pit.room() === zone || sign * pit.me()?.fields.x > 21.5;
				}, { zone: target, sign: key === 'KeyD' ? 1 : -1 });
			} finally {
				await page.keyboard.up(key);
			}
			await page.waitForFunction(zone => {
				const { pit, client } = window.mobpit;
				return pit.room() === zone && pit.arrival.snapshot()?.status === 'playable'
					&& client.predictor.active && !!window.earth.survey();
			}, target);
			const actual = await page.evaluate(() => window.earth.survey());
			assert.deepEqual(actual, target === road ? saved : { cuts: [], posts: [], roofs: [], shots: saved.shots });
			await checkDelayedSnapshot(page, actual.cuts);
		}
		assert.equal(await predictedFloor(), floor, 'the returning predictor applies the crater once');
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});

test('a demolition crater through the doorway has the same floor and water on arrival', { timeout }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await join(h, 'ThroughCut');
		const faceNorth = () => page.evaluate(() => window.mobpit.renderer.setCamera(-Math.PI / 2, 0.84, 8));
		await faceNorth();
		await alignWithDoorway(page, software ? 90_000 : 15_000);
		await page.keyboard.down('KeyD');
		try {
			await page.waitForFunction(() => window.mobpit.pit.me().fields.x > 13.5);
		} finally {
			await page.keyboard.up('KeyD');
		}
		await page.waitForFunction(() => Math.abs(window.mobpit.pit.me().fields.vx) < 0.05);
		await page.evaluate(() => window.mobpit.renderer.setCamera(Math.PI, 0.84, 8));
		await page.keyboard.press('Shift+KeyZ');
		await page.waitForFunction(() => window.earth.survey()?.posts.length > 0);
		const source = await page.evaluate(() => window.earth.survey());
		assert.equal(source.shots.length, 1);
		assert.ok(Math.abs(source.shots[0].size - Math.cbrt(40)) < 0.001);
		assert.deepEqual(source.roofs, []);
		assert.ok(source.posts.some(([k]) => Math.abs(k % 89 * 0.5 - 22 - source.shots[0].x) > 3.5));
		// Of the 89 columns the last nine are shared. Each chart entry
		// carries the signed depth (negative for a dry low vertex).
		const east = source.posts.filter(([i]) => i % 89 >= 80).map(([i, d]) => [i - 80, d]);
		assert.ok(east.some(([i, d]) => i % 89 === 4 && Math.abs(d) >= 0.2), JSON.stringify(source.shots));
		await faceNorth();
		await page.keyboard.down('KeyD');
		try {
			await page.waitForFunction(() => {
				const { pit } = window.mobpit;
				return pit.room() === 'pit.5.0' || pit.me()?.fields.x > 21.5;
			});
		} finally {
			await page.keyboard.up('KeyD');
		}
		await page.waitForFunction(() => {
			const { pit, client } = window.mobpit;
			return pit.room() === 'pit.5.0' && pit.arrival.snapshot()?.status === 'playable'
				&& client.predictor.active && window.earth.survey()?.posts.length > 0;
		});
		const arrived = await page.evaluate(() => window.earth.survey());
		assert.deepEqual(arrived.posts, east);
		assert.deepEqual(arrived.shots, source.shots);
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});

test('a compact tunnel can add and drop close-up shadows without losing the wide map', { timeout }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await join(h, 'Shade', { compact: true });
		await page.keyboard.press('Shift+KeyX');
		await page.waitForFunction(() => window.earth.survey()?.roofs.length);
		const result = await page.evaluate(async () => {
			const { renderer } = window.mobpit;
			const { device } = document.querySelector('#stage').getContext('webgpu').getConfiguration();
			// Count actual depth passes on the same terrain. The atlas can
			// retain two layers after a switch back to one active light.
			const proto = GPUCommandEncoder.prototype;
			const begin = proto.beginRenderPass;
			let passes = 0;
			proto.beginRenderPass = function (descriptor) {
				if (descriptor.label === 'shadow depth') passes++;
				return begin.call(this, descriptor);
			};
			device.pushErrorScope('validation');
			try {
				const counts = [undefined, true, false, true, false].map(enabled => {
					if (enabled !== undefined) renderer.setDetailShadows(enabled);
					passes = 0;
					renderer.render(0);
					return passes;
				});
				return { counts, error: (await device.popErrorScope())?.message };
			} finally {
				proto.beginRenderPass = begin;
			}
		});
		assert.equal(result.error, undefined);
		assert.deepEqual(result.counts, [1, 2, 1, 2, 1]);
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});

test('two players share a walkable roof and a tunnel until a charge breaks the roof', { timeout: timeout * 2 }, async () => {
	const h = await startBrowserPit();
	try {
		const first = await join(h, 'Miner');
		const { page } = first;
		await page.keyboard.press('Shift+KeyX');
		await page.waitForFunction(() => window.earth.shots.length && window.earth.report().length);
		assert.equal(await page.evaluate(() => window.earth.shots[0].size), 1);
		assert.equal(await page.evaluate(() => window.earth.sent.dives), 0);
		const entrance = await page.evaluate(() => window.earth.report());
		const late = await join(h, 'Hiker', { late: true });
		const same = async tab => tab.waitForFunction(expected => {
			const actual = window.earth.report();
			return actual.length === expected.length && actual.every((v, i) => v === expected[i]);
		}, await page.evaluate(() => window.earth.report()));
		await same(late.page);
		assert.deepEqual(await late.page.evaluate(() => window.earth.shots), []);
		// Drop a body from the road and another inside the gallery in each
		// renderer. This checks the real cached prediction scene, including
		// the colliders that can change after a late piece or parking update.
		const levels = tab => tab.evaluate(async () => {
			const { pitStepFields } = await import('/mobpit-renderer/mobpit_renderer.js');
			const { seed, roomX, roomY } = window.mobpit.pit.hello();
			return [0, -2.1].map(z => {
				let body = new Float64Array(15);
				body[0] = -1.5;
				body[1] = 4.5;
				body[6] = z;
				const idle = new Float64Array(7);
				for (let i = 0; i < 30; i++) body = pitStepFields(body, idle, seed, roomX, roomY);
				return body[6];
			});
		});
		const [top, floor] = await levels(late.page);
		assert.ok(Math.abs(top) < 0.01 && floor < -2.55, JSON.stringify({ top, floor }));
		assert.deepEqual(await levels(page), [top, floor]);
		await page.bringToFront();
		await page.keyboard.down('KeyW');
		try {
			await page.waitForFunction(() => window.mobpit.pit.me().fields.x < -1.2);
		} finally {
			await page.keyboard.up('KeyW');
		}
		await page.waitForFunction(() => {
			const { vx, z } = window.mobpit.pit.me().fields;
			return z < -2.5 && Math.abs(vx) < 0.05;
		});
		await page.keyboard.press('KeyV');
		await page.waitForFunction(() => window.mobpit.renderer.view() === 'first');
		// The tunnel charge in hand extends the passage from the player's feet.
		await takeCharge(page, 'Tunnel charge', 2);
		await holdButton(page, 7);
		await page.waitForFunction(n => window.earth.shots.length === 2 && window.earth.report().length > n, entrance.length);
		await page.evaluate(() => { delete navigator.getGamepads; });
		await same(late.page);
		const impact = await page.evaluate(() => window.earth.shots[1]);
		assert.ok(impact.z < -0.9, JSON.stringify(impact));
		await checkCharges(page, 2);
		// A second player can inspect the tunnel without entering it.
		// Keep the cross-section pinned while the first blows out the roof.
		const observer = late.page;
		await observer.bringToFront();
		await observer.keyboard.press('KeyM');
		const chart = observer.locator('.pit-rooms.chart-open');
		const closer = chart.getByRole('button', { name: 'Zoom in' });
		await closer.click();
		await closer.click();
		const canvas = chart.locator('canvas');
		const position = await canvas.evaluate(el => {
			const { x, y } = window.mobpit.pit.me().fields;
			// The closest scale spans 60 m. Inspect the same roof as the
			// two prediction probes above, 1.5 m west of the room centre.
			return { x: el.clientWidth * (0.5 + (-1.5 - x) / 60), y: el.clientHeight * (0.5 - (4.5 - y) / 60) };
		});
		await canvas.hover({ position });
		await chart.locator('.chart-key b', { hasText: 'Tunnel' }).waitFor();
		await canvas.click({ position });
		const section = chart.locator('.chart-summary');
		await section.filter({ hasText: 'Tunnel' }).waitFor();
		assert.match(await section.innerText(), /m clear .*m roof/);
		await page.bringToFront();
		const tunnel = await page.evaluate(() => window.earth.report());
		await page.evaluate(() => window.mobpit.renderer.look(0, -1.2 / 0.0025));
		await page.keyboard.press('KeyZ');
		await page.waitForFunction(data => window.earth.shots.length === 3 && window.earth.report().some((v, i) => v !== data[i]), tunnel);
		await same(late.page);
		assert.deepEqual(await levels(page), [floor, floor]);
		assert.deepEqual(await levels(late.page), [floor, floor]);
		await observer.bringToFront();
		await section.filter({ hasText: 'Open cut' }).waitFor();
		assert.equal(await late.page.evaluate(() => window.earth.shots.length), 2);
		assert.deepEqual([...first.errors, ...late.errors], []);
	} finally {
		await h.stop();
	}
});
