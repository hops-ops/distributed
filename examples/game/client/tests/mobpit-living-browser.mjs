/** Play through the real command stream with a fresh celld store. Weather
 * controls here only change lighting. Water, growth and jobs still use
 * authoritative time, so wait for each physical condition before acting. */
import assert from 'node:assert/strict';
import test from 'node:test';
import { PIT_RULES, PIT_WORLD } from '../src/generated/mobpit/constants.ts';
import { evaluateRenderer } from './helpers/renderer-fixture.mjs';
import { delayRoomAdmission, openPit, startBrowserPit } from './helpers/webgpu-browser.mjs';

// Each wait has a limit of its own. All of them together take five times as long on a busy machine.
const timeout = 180_000;

test('wind at the listener follows the local forecast as a front passes', { timeout }, async () => {
	const samples = await evaluateRenderer(256, 144, async ({ defaultSeed, roomSize }) => {
		const { default: init, PitRenderer } = await import('/mobpit_renderer.js');
		await init();
		const canvas = document.querySelector('canvas');
		const r = await PitRenderer.mount(canvas, true, 0, false, undefined, undefined, 'native', 'high');
		const { device } = canvas.getContext('webgpu').getConfiguration();
		try {
			const rx = 2, ry = -7;
			r.setFocus(defaultSeed, rx, ry);
			r.setFollow(rx * roomSize, 1.5, ry * roomSize, 5000);
			r.worldMode(1, true, false);
			const samples = [];
			for (const epoch of [1798791517, 1798791538, 1798791557, 1798791597]) {
				r.observeLife(JSON.stringify([{ rx, ry, epoch, strike: 0, cracksLo: 0, cracksHi: 0,
					workshop: 0, crops: 0, woodland: '' }]));
				r.sync('[]', 33);
				r.render(33);
				await device.queue.onSubmittedWorkDone();
				const { wind } = JSON.parse(r.worldInfo());
				// The acoustic frame and vegetation read the same local weather.
				// Wind in the acoustic frame reaches full intensity at 14 m/s.
				samples.push([Math.hypot(...wind), r.soundFrame()[1]]);
			}
			return samples;
		} finally { r.free(); }
	}, PIT_WORLD);
	assert.ok(samples.some(([speed]) => speed < 5) && samples.some(([speed]) => speed > 14));
	for (const [speed, heard] of samples) {
		assert.ok(Math.abs(heard - Math.min(1, speed / 14)) < .0001, JSON.stringify({ speed, heard }));
	}
});

async function visit(h, name, room, options = {}, prepare) {
	const tab = await openPit(h, 'webgpu', name, room, { world: 'habitats', weather: 'clear', hour: '15', ...options }, prepare);
	await tab.page.waitForFunction(() => {
		const g = window.mobpit;
		return g.pit.arrival.snapshot()?.status === 'playable' && g.feel().world?.epoch > 0
			&& g.renderer.habitatRooms() > 0 && g.renderer.triangles() > 0;
	});
	return tab;
}

async function action(page, word) {
	await page.waitForFunction(s => window.mobpit.feel().world?.action?.includes(s), word, { timeout: 22_000 });
}

async function mode(page, expected) {
	await page.waitForFunction(want => {
		const g = window.mobpit;
		const actual = g.pit.me()?.fields.travel;
		return actual !== undefined && (actual & 7) === want && g.feel().world?.mode === want;
	}, expected, { timeout: 8000 });
}

async function use(page) {
	await page.keyboard.press('KeyF', { delay: 85 });
	await page.waitForFunction(() => (window.mobpit.pit.me().fields.travel & 8) === 0);
}

test('a local clear sky with reduced motion still warns about the live tornado', { timeout }, async () => {
	const h = await startBrowserPit();
	try {
		// The storm moves on the authority clock. Read its actual position
		// from the first player, then enter the nearest room as another.
		let x = 0, y = 0;
		for (let i = 0; i < 4; i++) {
			const { page, errors } = await visit(h, 'StormScout' + i, 'pit.' + x + '.' + y, {},
				p => p.emulateMedia({ reducedMotion: 'reduce' }));
			const at = await page.evaluate(() => {
				const g = window.mobpit, w = g.feel().world, p = g.pit.me().fields;
				const risk = document.querySelector('.field-risk');
				return {
					x: p.x, y: p.y, vortex: w.vortex, radius: w.dangerRadius, storm: w.storm,
					visible: !risk.hidden, text: risk.innerText, retreat: risk.querySelector('svg').style.transform
				};
			});
			assert.deepEqual(errors, []);
			assert.equal(at.storm, null, 'there is no visible local funnel');
			assert.equal(at.radius, 7);
			const distance = Math.hypot(...at.vortex);
			assert.equal(at.visible, distance < at.radius + 24);
			if (at.visible) {
				assert.match(at.text, distance < at.radius ? /Inside tornado/ : /Live tornado nearby/);
				assert.match(at.retreat, /rotate/);
				return;
			}
			x += Math.round((at.x + at.vortex[0] - 4.5) / PIT_WORLD.roomSize);
			y += Math.round((at.y + at.vortex[1] - 4.5) / PIT_WORLD.roomSize);
			await page.close();
		}
		assert.fail('could not intercept a moving front');
	} finally {
		await h.stop();
	}
});

test('the WebGPU frame receives creature draft and travel directly from the room', { timeout }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await visit(h, 'Sounder', 'pit.6.8', { toward: 'north' });
		// Observe the live replication and Wasm boundaries on the same frame.
		// The viewing season can change independently of local ice formation.
		await page.evaluate(() => {
			const g = window.mobpit, draw = g.renderer.sync.bind(g.renderer), read = g.client.render.bind(g.client);
			let entities;
			window.creatureContacts = [];
			g.client.render = (...args) => (entities = read(...args));
			g.renderer.sync = (json, dt) => {
				draw(json, dt);
				if (window.creatureContacts.length >= 12) return;
				for (const row of JSON.parse(json)) {
					if (row.kind !== 'mob' || row.rx !== 6 || row.ry !== 8 || row.held) continue;
					const e = entities?.find(e => e.key === row.k);
					if (!e || ![1, 4].includes(e.fields.travel)) continue;
					window.creatureContacts.push([row.z, row.travel, row.tier, e.fields.z, e.fields.travel, g.feel().world.level]);
				}
			};
		});
		await page.waitForFunction(() => window.creatureContacts.length >= 6, undefined, { timeout: 8000 });
		const contacts = await page.evaluate(() => window.creatureContacts);
		for (const [z, mode, tier, feet, travel, level] of contacts) {
			assert.equal(mode, travel);
			assert.equal(z, feet);
			const draft = mode === 1 ? PIT_RULES.mobHeights[tier] * 0.58 : -0.018;
			// Neighbouring samples can have different stages in a sloping reach.
			assert.ok(Math.abs(z + draft - level) < 0.36, JSON.stringify({ z, draft, level }));
		}
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});

test('the rider stays attached to a pitching skiff through delayed admission and the wake continues', { timeout }, async () => {
	const h = await startBrowserPit();
	try {
		const next = 'pit.6.9';
		const { page, errors } = await visit(h, 'Skipper', 'pit.6.8', { toward: 'north', sea: 'windsea' },
			p => delayRoomAdmission(p, next, 400));
		await action(page, 'Board skiff');
		await use(page);
		await mode(page, 3);
		await page.waitForFunction(() => window.mobpit.renderer.skiffStats().length);
		await page.evaluate(next => {
			const g = window.mobpit;
			window.voyage = [];
			const read = () => {
				const p = g.pit.me()?.fields;
				if (!window.voyage) return;
				const room = g.pit.room();
				if (p && room !== next) {
					// Head for the middle of the aperture, correcting for drift.
					g.setCamera(Math.atan2(Math.min(-2, p.y - 20), p.x), 1.13, 10.8);
				}
				window.voyage.push({ room, waiting: !g.client.predictor.active,
					mode: (p?.travel ?? 0) & 7, pose: Array.from(g.renderer.skiffStats()) });
				requestAnimationFrame(read);
			};
			read();
		}, next);
		await page.keyboard.down('KeyW');
		try {
			await page.waitForFunction(to => {
				const g = window.mobpit;
				return g.pit.room() === to && g.client.predictor.active && g.pit.me()?.fields.y > -17;
			}, next, { timeout: 15_000 });
			// A frame moves the oars by a tenth of a second at most. Where frames take
			// longer than that, the skiff is across before the first whole stroke.
			await page.waitForFunction(() => {
				const tips = window.voyage.filter(r => r.pose[11] > 0.85).map(r => r.pose[9]);
				return tips.some(y => y < -0.08) && tips.some(y => y > 0.25);
			}, null, { timeout: 15_000 });
		} finally {
			await page.keyboard.up('KeyW');
		}
		const rows = await page.evaluate(() => {
			const voyage = window.voyage;
			window.voyage = null;
			return voyage;
		});
		assert.ok(rows.some(r => r.room === next && r.waiting), 'saw the transfer bridge');
		assert.ok(rows.every(r => r.mode === 3 && r.pose.length === 15 && r.pose.every(Number.isFinite)), 'continuously aboard');
		assert.ok(rows.every(r => r.pose[5] < 1e-5 && r.pose[6] < 1e-7), 'deck height and tilt match the actual hull');
		assert.ok(rows.every(r => r.pose[7] < 1e-5 && r.pose[8] < 1.52), 'both rendered oars pivot within the hull clearance and meet the gloves');
		assert.ok(rows.every(r => r.pose[14] === 0), 'sword stowed while rowing');
		const pulls = rows.filter(r => r.pose[11] > 0.85);
		assert.ok(pulls.some(r => r.pose[9] < -0.08) && pulls.some(r => r.pose[9] > 0.25), 'blades dip on the pull and feather on return');
		assert.ok(rows.at(-1).pose[10] >= 2, 'both blades disturb the surface');
		assert.ok(pulls.some(r => r.pose[12] > 0.02), 'water rises ahead of the moving bow');
		assert.ok(rows.every(r => r.pose[13] > 0.99), 'the water surface excludes the open hull');
		assert.ok(rows.some(r => Math.abs(r.pose[1]) + Math.abs(r.pose[2]) > 0.001), 'the hull tilts');
		assert.ok(rows.every((r, i) => i === 0 || r.pose[3] >= rows[i - 1].pose[3]), 'hull history survived the handoff');
		for (const dest of [false, true]) {
			assert.ok(rows.some(r => (r.room === next) === dest && r.pose[4] > 0), 'wake on both sides');
		}
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});

test('a skiff enters deep water, its swimmer dives, surfaces and crosses into another flooded room', { timeout }, async () => {
	const h = await startBrowserPit();
	try {
		const next = 'pit.6.9';
		const { page, errors } = await visit(h, 'Mariner', 'pit.6.8', { toward: 'north' }, p => delayRoomAdmission(p, next, 400));
		await action(page, 'Board skiff');
		await use(page);
		await mode(page, 3);
		await page.keyboard.down('KeyW');
		try {
			await page.waitForFunction(() => window.mobpit.feel().world.depth > 2.65, null, { timeout: 9000 });
		} finally {
			await page.keyboard.up('KeyW');
		}
		await use(page);
		await mode(page, 1);
		await page.keyboard.down('KeyX');
		try {
			await mode(page, 2);
			await page.waitForFunction(() => window.mobpit.feel().world.submerged > 0.7);
			await page.keyboard.press('KeyV');
			await page.waitForFunction(() => window.mobpit.renderer.view() === 'first');
			const d = await page.evaluate(() => window.mobpit.feel().world.depth);
			assert.ok(d > PIT_WORLD.diveDepthMm / 1000);
		} finally {
			await page.keyboard.up('KeyX');
		}
		await mode(page, 1);
		await page.keyboard.press('KeyV');
		// Point down the channel and correct for lateral drift before
		// sampling the actual water on both sides of the authority change.
		await page.evaluate(() => {
			const g = window.mobpit;
			const p = g.pit.me().fields;
			g.setCamera(Math.atan2(p.y - 20, p.x), 1.13, 10.8);
			window.swimCrossing = [];
			const read = () => {
				const p = g.pit.me()?.fields;
				if (p && Math.abs(p.y) > 17) {
					window.swimCrossing.push({ room: g.pit.room(), y: p.y, z: p.z, air: p.air, mode: p.travel & 7, waiting: !g.client.predictor.active });
				}
				if (!window.swimComplete) requestAnimationFrame(read);
			};
			requestAnimationFrame(read);
		});
		await page.keyboard.down('KeyW');
		try {
			await page.waitForFunction(to => window.mobpit.pit.room() === to && window.mobpit.client.predictor.active, next, { timeout: 16_000 });
		} finally {
			await page.keyboard.up('KeyW');
		}
		const rows = await page.evaluate(() => {
			window.swimComplete = true;
			return window.swimCrossing;
		});
		const before = rows.findLast(r => r.room !== next);
		const after = rows.find(r => r.room === next);
		assert.ok(before && after && rows.some(r => r.room === next && r.waiting), 'rendered while waiting for admission');
		assert.ok(Math.abs(after.y + PIT_WORLD.roomSize - before.y) < 1, 'continuous horizontal position');
		assert.ok(Math.abs(after.z - before.z) < 0.08, 'continuous swimming draft');
		assert.ok(rows.every(r => !r.air && r.mode === 1), 'no dry frame or jump at the gate');
		await mode(page, 1);
		// A normal launch has no find parameter. The new room should
		// offer its own deep shelf when cycling local landmarks.
		assert.equal(new URL(page.url()).searchParams.has('find'), false);
		const mark = await page.evaluate(() => {
			const pit = window.mobpit.pit;
			const [x, y] = pit.room().split('.').slice(1).map(Number);
			const site = pit.pures.fieldGuide({ seed: pit.hello().seed, x, y }).places.find(p => p.kind === 7);
			return [site.x, site.y];
		});
		await page.waitForFunction(([x, y]) => {
			const site = window.mobpit.feel().world.deep;
			return site?.[0] === x && site?.[1] === y;
		}, mark, { timeout: 5000 });
		const bearing = page.locator('.field-bearing');
		for (let i = 0; i < 8 && !(await bearing.textContent()).includes('Dive site'); i++) {
			await page.keyboard.press('KeyL', { delay: 85 });
		}
		assert.match(await bearing.textContent(), /Dive site/);
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});

test('two players see the same thermal process through a remount, forging, welding and launch', { timeout }, async () => {
	const h = await startBrowserPit();
	try {
		const smith = await visit(h, 'Smith', 'pit.4.-17', { find: 'smithy' });
		const watcher = await visit(h, 'Apprentice', 'pit.4.-17');
		const { page } = smith;
		const workshopSoundId = async (tab, stage) => {
			// This only reads the same compact packet as the opt-in worklet.
			// The browser test never starts an audio device.
			const handle = await tab.page.waitForFunction(stage => {
				const frame = window.mobpit.renderer.soundFrame();
				if (frame.length !== 114 || !frame.every(Number.isFinite)) return false;
				for (const start of [57, 66]) {
					if (frame[start + 2] === stage && (frame[start] || frame[start + 1])) {
						return frame[start] + 65536 * frame[start + 1];
					}
				}
				return false;
			}, stage, { timeout: 6000 });
			const id = await handle.jsonValue();
			await handle.dispose();
			return id;
		};
		const shared = async step => {
			for (const tab of [smith, watcher]) {
				await tab.page.waitForFunction(stage => window.mobpit.feel().world?.stage === stage, step, { timeout: 9000 });
			}
			const ids = await Promise.all([workshopSoundId(smith, step), workshopSoundId(watcher, step)]);
			assert.equal(ids[0], ids[1], 'same spatial workshop on both clients');
			return ids[0];
		};
		await action(page, 'Light furnace');
		await use(page);
		const workshopId = await shared(1);
		await watcher.page.evaluate(() => window.mobpit.remountRenderer());
		assert.equal(await shared(1), workshopId, 'renderer remount preserves workshop source identity');
		await action(page, 'Pour steel');
		assert.ok(await page.evaluate(() => window.mobpit.feel().world.metal >= 0.45));
		for (const [step, cue] of [[2, 'Pour steel'], [3, 'Forge fins'], [4, 'Weld seams'], [5, 'Launch rocket']]) {
			await action(page, cue);
			if (step === 3) assert.ok(await page.evaluate(() => window.mobpit.feel().world.metal <= 0.2 && window.mobpit.feel().world.elapsed >= 3.85));
			if (step === 4) assert.ok(await page.evaluate(() => window.mobpit.feel().world.elapsed >= 9.68));
			if (step === 5) assert.ok(await page.evaluate(() => window.mobpit.feel().world.elapsed >= 4.5));
			await use(page);
			await shared(step);
			if (step === 3 || step === 4) {
				await action(page, step === 3 ? 'Forging fins' : 'Welding seams');
				await use(page);
				await shared(step);
				await page.waitForFunction(message => document.querySelector('.field-message')?.textContent?.includes(message), step === 3 ? 'hammer is still falling' : 'Finishing the weld');
			}
		}
		assert.match(await page.locator('.field-message').innerText(), /Rocket launched/);
		assert.deepEqual([...smith.errors, ...watcher.errors], []);
	} finally {
		await h.stop();
	}
});

test('ice carries the player until a dash fractures it, and a harvested plot starts growing again', { timeout }, async () => {
	const h = await startBrowserPit();
	try {
		// A deep lake that is frozen all year at every place where a player can come in.
		const ice = await visit(h, 'Skater', 'pit.-8.8');
		await mode(ice.page, 4);
		await ice.page.keyboard.press('KeyM');
		await ice.page.waitForFunction(() => document.querySelector('.chart-key b')?.textContent?.endsWith(' · ice'));
		await ice.page.keyboard.press('KeyM');
		await ice.page.keyboard.press('KeyE', { delay: 85 });
		await ice.page.waitForFunction(() => window.mobpit.feel().world.broken > 0);
		await mode(ice.page, 1);
		assert.deepEqual(ice.errors, []);
		await ice.page.close();
		const { page, errors } = await visit(h, 'Gardener', 'pit.-12.18', { find: 'garden', roots: '1' });
		// Browsing the collection is free of gameplay actions. No image
		// transfer is needed for a player who never opens it.
		assert.equal(await page.evaluate(() => performance.getEntriesByType('resource').some(r => r.name.endsWith('/garden.png'))), false);
		await page.keyboard.press('KeyI');
		const collection = page.getByRole('dialog', { name: 'Seed collection' });
		await collection.waitFor();
		const choice = collection.locator('.seed-grid button');
		assert.equal(await choice.count(), 10);
		await page.keyboard.press('Digit2');
		assert.equal(await choice.count(), 9);
		await page.keyboard.press('Digit3');
		assert.equal(await choice.count(), 12);
		await page.keyboard.press('ArrowRight');
		assert.equal(await collection.locator('.seed-grid [aria-pressed=true]').getAttribute('value'), '21');
		await page.keyboard.press('Digit1');
		await collection.getByRole('button', { name: 'Beetroot', exact: true }).click();
		await collection.getByRole('button', { name: 'Keep selection' }).click();
		await page.waitForFunction(() => performance.getEntriesByType('resource').some(r => r.name.endsWith('/garden.png') && r.decodedBodySize > 1000));
		await page.keyboard.down('KeyW');
		try {
			await page.waitForFunction(() => {
				const w = window.mobpit.feel().world;
				return w.bed?.within && w.action.includes('Harvest');
			}, null, { timeout: 9000 });
		} finally {
			await page.keyboard.up('KeyW');
		}
		// The next plot begins a step further on, and who lets go of a key slides a little.
		const released = await page.evaluate(() => window.mobpit.client.authority.connection.lastSeq);
		await page.waitForFunction(seq => {
			const { pit, client } = window.mobpit;
			const places = [pit.me()?.fields, client.predictor?.authoritative()];
			return client.predictor?.lastAck > seq && places.every(p => p && Math.hypot(p.vx, p.vy) < 0.05);
		}, released);
		await action(page, 'Harvest');
		await use(page);
		await action(page, 'growing');
		const index = await page.evaluate(() => window.mobpit.feel().world.plots.slice(0, 3).findIndex(p => p < 0.1));
		assert.ok(index >= 0, 'the picked vegetable was removed from the shared bed');
		await page.waitForFunction(i => window.mobpit.feel().world.plots[i] > 0.04, index, { timeout: 9000 });
		await page.locator('.seed-offer').click();
		assert.equal(await collection.locator('.seed-choice strong').textContent(), 'Beetroot');
		await collection.getByRole('button', { name: 'Plant now' }).click();
		const planted = i => {
			const w = window.mobpit.feel().world;
			return w?.varieties?.[i] === 2 && w.bed?.remaining === 0 && w.action.includes('Beetroot growing');
		};
		await page.waitForFunction(planted, index, { timeout: 5000 });
		const before = await page.evaluate(() => window.mobpit.cameraState());
		await page.evaluate(async () => {
			const g = window.mobpit;
			const remount = g.remountRenderer();
			g.cameraState();
			await new Promise(resolve => requestAnimationFrame(resolve));
			g.feel();
			g.cameraState();
			await remount;
		});
		await page.waitForFunction(planted, index, { timeout: 7000 });
		assert.deepEqual(await page.evaluate(() => window.mobpit.cameraState()), before);
		assert.ok(await page.locator('.seed-offer').isHidden());
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});
