/** First playable frame evidence across a real rendered Mob Pit doorway. */
import assert from 'node:assert/strict';
import test from 'node:test';
import { BUTTON } from '../src/generated/mobpit/index.ts';
import { market } from './helpers/coppercross.mjs';
import { alignWithDoorway, delayDisplay, delayRoomAdmission, openPit, recordCommands, startBrowserPit } from './helpers/webgpu-browser.mjs';

function assertPlayable(sample, kind, destination) {
	assert.equal(sample.kind, kind);
	assert.equal(sample.destination, destination);
	assert.equal(sample.status, 'playable');
	assert.deepEqual(Object.keys(sample.readyAt).sort(), ['authority', 'controls', 'player', 'scene']);
	for (const time of Object.values(sample.readyAt)) {
		assert.ok(time >= sample.startedAt && time <= sample.renderedAt);
	}
	assert.ok(sample.firstPlayableMs >= 0);
	assert.equal(sample.firstPlayableMs, sample.renderedAt - sample.startedAt);
}

// Keep the framebuffer small on software GPUs.
const software = process.env.MOBPIT_WEBGPU_SWIFTSHADER === '1';
const pageOptions = {
	viewport: { width: 640, height: 360 },
	deviceScaleFactor: software ? 0.25 : 1
};
// SwiftShader can still be compiling material pipelines after the first
// playable frame. Allow for that on the initial approach in each test.
const coldStartMs = 90_000;

// The first picture is ready. Give SwiftShader a few more frames for
// late arrivals and material uploads before starting a timed walk.
async function warmUp(page) {
	if (!software) return;
	await page.evaluate(async () => {
		const context = document.querySelector('#stage').getContext('webgpu');
		const { queue } = context.getConfiguration().device;
		for (let i = 0; i < 3; i++) {
			await new Promise(requestAnimationFrame);
			await queue.onSubmittedWorkDone();
		}
	});
}

async function assertWebGpu(page) {
	const backend = await page.evaluate(() => window.mobpit.renderer?.info());
	assert.match(backend, /three-rs-wasm.*WebGPU/i);
	console.log('arrival renderer', backend);
}

test('repeated doorways keep the moving server ghost and input queue close to baseline', { timeout: 300_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const page = await h.browser.newPage(pageOptions);
		const errors = [];
		page.on('pageerror', error => errors.push(error.message));
		await page.goto(h.url + '/mobpit/?world=grid&name=GhostBrowser&zone=pit.23.-6');
		await page.waitForFunction(() => window.mobpit?.pit?.arrival.snapshot()?.status === 'playable');
		await assertWebGpu(page);
		await page.evaluate(() => {
			window.mobpit.pit.client.on('handoffMetrics', m => { window.lastWelcome = m.welcomeMs; });
		});
		const median = (values) => values.sort((a, b) => a - b)[Math.floor(values.length / 2)];
		const idleQueue = async () => median(await page.evaluate(async () => {
			const pending = [];
			const until = performance.now() + 500;
			do {
				await new Promise(requestAnimationFrame);
				pending.push(window.mobpit.pit.client.predictor.pending.length);
			} while (performance.now() < until);
			return pending;
		}));
		// Startup is a different workload. In particular, software renderers
		// may send several more commands per frame once the walk is underway.
		await warmUp(page);
		const startup = await idleQueue();
		const returns = [];
		const samples = [];
		// What accumulates is still there on the last two visits. A queue that was
		// long on only one of them was long because the machine was busy.
		const growth = visits => Math.min(...visits.slice(-2)) - median(visits.slice(0, 3));
		const found = () => {
			if (growth(returns) > 2) return 'pending commands accumulated on return to the original room';
			// Compare three moving visits per direction before and after the
			// delayed admission, keeping terrain and direction consistent.
			for (const direction of [0, 1]) {
				const visits = samples.filter((_, i) => i % 2 === direction);
				if (growth(visits.map(s => s.pending)) > 2) return 'pending commands accumulated across handoffs';
				if (growth(visits.map(s => s.gap)) > 0.45) return 'server ghost drifted across handoffs';
			}
		};
		// Some machines get busy for a minute or two, which looks the same until
		// that is over. So walk on for a while: what accumulates only gets worse.
		for (let i = 0; i < 12 || (i < 40 && (i % 2 || found())); i++) {
			// Keep the approach centred before measuring either direction.
			await alignWithDoorway(page, software && i === 0 ? coldStartMs : undefined);
			const target = i % 2 ? 'pit.23.-6' : 'pit.24.-6';
			// A neighbour observer can reconnect before the player's handoff.
			if (i === 6) await delayRoomAdmission(page, target, 500, { nextOnly: true, playerOnly: true });
			const key = i % 2 ? 'KeyA' : 'KeyD';
			await page.keyboard.down(key);
			try {
				await page.waitForFunction((zone) => {
					const p = window.mobpit.pit;
					return p.room() === zone && p.arrival.snapshot()?.status === 'playable' && p.client.predictor.active;
				}, target, { timeout: software && i === 0 ? coldStartMs : 15_000 });
				if (i === 6) assert.ok(await page.evaluate(() => window.lastWelcome >= 490), 'delayed actual Welcome');
				// Sample in motion, after the bridge settles. Idle poses can coincide
				// even with a full queue of unacknowledged commands.
				await page.waitForTimeout(350);
				const frames = await page.evaluate(async direction => {
					const p = window.mobpit.pit;
					const frames = [];
					const start = performance.now();
					// Several renders can see one authoritative snapshot. Keep those
					// samples, but require a moving window within a bounded time. It is
					// a long time because celld holds a room's messages until the writes
					// of an arrival are on disk: 1.4 s was seen on a busy machine.
					do {
						await new Promise(requestAnimationFrame);
						const { authority, predictor } = p.client;
						const me = p.me();
						const g = predictor.authoritative();
						const raw = authority.replica.get(p.hello().entity).fields;
						if (me.zoneId !== authority.zoneId || g.x !== raw.x || g.y !== raw.y) throw Error('ghost/authority mismatch');
						frames.push({ gap: Math.hypot(me.fields.x - g.x, me.fields.y - g.y), pending: predictor.pending.length, x: g.x });
						if (frames.length >= 3 && performance.now() - start >= 300 &&
							(g.x - frames[0].x) * direction > 0.5) break;
					} while (performance.now() - start < 8_000);
					return frames;
				}, i % 2 ? -1 : 1);
				assert.ok(frames.length >= 3, `insufficient renders at doorway ${i + 1}: ${frames.length}`);
				const movement = (frames.at(-1).x - frames[0].x) * (i % 2 ? -1 : 1);
				assert.ok(movement > 0.5, `server moved through doorway ${i + 1}: ${movement}`);
				samples.push({ gap: median(frames.map(f => f.gap)), pending: median(frames.map(f => f.pending)) });
			} catch (error) {
				console.error('doorway', i + 1, target, await page.evaluate(() => {
					const { pit, renderer } = window.mobpit;
					const { x, y, hp } = pit.me()?.fields ?? {};
					return { room: pit.room(), x, y, hp, frame: renderer?.info(), arrival: pit.arrival.snapshot() };
				}).catch(() => null));
				throw error;
			} finally {
				await page.keyboard.up(key);
			}
			// Same room, socket path, direction and key release every time.
			if (i % 2 === 1) returns.push(await idleQueue());
		}
		await assertWebGpu(page);
		assert.deepEqual(errors, []);
		console.log('moving server ghost', { startup, returns, crossings: samples });
		assert.equal(found(), undefined);
	} finally {
		await h.stop();
	}
});

test('a covered street arrival keeps the first movement command free of repeated idle updates', { timeout: software ? 240_000 : 120_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await openPit(h, 'StreetArrival', market, { world: 'habitats', hour: '16', weather: 'clear' },
			async page => {
				await delayDisplay(page);
				await page.addInitScript(recordCommands, { holdInitial: true });
			}, pageOptions);
		// Keep a genuinely ready scene covered while the normal input clock
		// runs. The first protection command can be sent outside that clock.
		await page.waitForFunction(() => {
			const arrival = window.mobpit.pit.arrival.snapshot();
			return window.releaseInitialArrival && arrival?.status === 'pending' &&
				['authority', 'player', 'controls'].every(gate => arrival.readyAt[gate] !== undefined);
		}, null, { polling: 50, timeout: software ? 180_000 : coldStartMs });
		const baseline = await page.evaluate(() => ({ at: performance.now(), count: window.sent.initial.length }));
		const quiet = await page.waitForFunction(({ at, count }) => {
			const sent = window.sent.initial;
			const now = performance.now();
			// Require real keepalives during the hold and budget for the
			// elapsed time, even if the renderer or test process stalls.
			if (now - at < 1500 || sent.length - count < 2) return;
			return { count: sent.length, elapsed: now - sent[0] };
		}, baseline, { polling: 50, timeout: 30_000 });
		const paced = await quiet.jsonValue();
		assert.ok(paced.count <= Math.ceil(paced.elapsed / 500) + 3, JSON.stringify(paced));
		const initial = await page.evaluate(() => window.releaseInitialArrival());
		assertPlayable(initial, 'initial', market);
		const early = await page.evaluate(() => window.sent.pending);
		assert.ok(early.length > 0 && early.every(buttons => buttons & BUTTON.explore), JSON.stringify(early));

		// Even if the next presentation stalls, the room must receive the
		// first steps into the open crossing and the release that stops them.
		const at = await page.waitForFunction(() => {
			const { client, renderer } = window.mobpit;
			const p = client.predictor.authoritative();
			const me = client.predicted();
			if (!p || !me || p.vx || p.vy || p.travel || me.vx || me.vy || me.travel) return;
			renderer.setCameraBearing(Math.atan2(p.y, p.x));
			window.holdingDisplay = true;
			return { x: p.x, y: p.y };
		}, null, { polling: 50, timeout: 30_000 });
		const before = await at.jsonValue();
		const input = { polling: 50, timeout: software ? coldStartMs : 10_000 };
		try {
			await page.keyboard.down('KeyW');
			try {
				await page.waitForFunction(({ x, y }) => {
					const p = window.mobpit.client.predictor.authoritative();
					return Math.hypot(p.x - x, p.y - y) > 0.35;
				}, before, input);
			} finally {
				await page.keyboard.up('KeyW');
			}
			await page.waitForFunction(() => {
				const p = window.mobpit.client.predictor.authoritative();
				return !p.vx && !p.vy;
			}, null, input);
		} finally {
			await page.evaluate(() => { window.holdingDisplay = false; });
		}
		await assertWebGpu(page);
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});

test('initial arrival and real handoff have distinct first playable frames', { timeout: software ? 240_000 : 120_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const source = 'pit.23.-6';
		const target = 'pit.24.-6';
		const { page, errors } = await openPit(h, 'ArrivalBrowser', source, { world: 'grid', perf: '1' }, page => page.addInitScript(recordCommands), pageOptions);
		await page.waitForFunction(() => window.mobpit.pit.arrival.snapshot()?.status === 'playable', null, { timeout: 30_000 });
		await assertWebGpu(page);
		const snapshot = () => page.evaluate(() => window.mobpit.pit.arrival.snapshot());
		const initial = await snapshot();
		await warmUp(page);
		assertPlayable(initial, 'initial', source);
		// Mobs leave a player alone who explores. That holds while the place
		// loads, and no longer.
		await page.waitForFunction(() => window.sent.playable.length > 0);
		const { pending: early, playable: late } = await page.evaluate(() => window.sent);
		assert.ok(early.length > 0 && early.every(buttons => buttons & BUTTON.explore), JSON.stringify(early));
		assert.ok(late.every(buttons => !(buttons & BUTTON.explore)), JSON.stringify(late));
		// Delay the arrival evidence from the renderer while the actual rendering,
		// movement and network handoff run normally. Even once the destination
		// is authoritative and ready to draw, playability requires a frame report.
		await page.evaluate(() => {
			const p = window.mobpit.pit;
			const report = p.reportArrivalFrame;
			window.handoffEvidence = undefined;
			window.suppressArrivalFrame = true;
			p.client.on('handoff', () => {
				window.handoffStart = p.arrival.snapshot();
			});
			p.reportArrivalFrame = (frame) => {
				if (p.arrival.snapshot()?.kind === 'handoff' && window.suppressArrivalFrame) {
					window.handoffEvidence = frame;
					return;
				}
				report(frame);
			};
		});
		await alignWithDoorway(page, software ? coldStartMs : undefined);
		await page.keyboard.down('KeyD');
		try {
			await page.waitForFunction((zone) => {
				const p = window.mobpit.pit;
				return p.room() === zone && p.client.predictor.active;
			}, target, { timeout: software ? coldStartMs : 30_000 });
		} finally {
			await page.keyboard.up('KeyD');
		}
		const started = await page.evaluate(() => window.handoffStart);
		assert.equal(started.kind, 'handoff');
		assert.equal(started.destination, target);
		assert.equal(started.status, 'pending');
		assert.deepEqual(started.readyAt, {});
		assert.ok(started.id > initial.id);
		await page.waitForFunction(() => {
			const sample = window.mobpit.pit.arrival.snapshot();
			return window.handoffEvidence?.sceneReady && window.handoffEvidence?.playerRendered && sample.readyAt.controls !== undefined;
		});
		const pending = await snapshot();
		assert.ok(pending.readyAt.authority >= pending.startedAt);
		assert.equal(pending.renderedAt, undefined);
		assert.equal(pending.firstPlayableMs, undefined, 'transport and scene readiness alone do not complete the metric');
		await page.evaluate(() => { window.suppressArrivalFrame = false; });
		await page.waitForFunction(() => window.mobpit.pit.arrival.snapshot()?.status === 'playable');
		assertPlayable(await snapshot(), 'handoff', target);
		// The player's body can advance under authoritative movement after crossing.
		const authoritativeX = () => page.evaluate(() => {
			const p = window.mobpit.pit;
			return p.client.authority.replica.get(p.hello().entity)?.fields.x;
		});
		const before = await authoritativeX();
		await page.keyboard.down('KeyD');
		try {
			await page.waitForFunction((x) => {
				const p = window.mobpit.pit;
				return p.client.authority.replica.get(p.hello().entity)?.fields.x > x + 0.5;
			}, before, { timeout: 5000 });
		} finally {
			await page.keyboard.up('KeyD');
		}
		await page.waitForFunction(() => {
			const meter = document.querySelector('.pit-perf-floating');
			return meter?.getBoundingClientRect().width && /GPU queue [0-9]/.test(meter.textContent)
				&& /RTT [0-9]/.test(meter.textContent) && window.mobpit.performance().fps > 0;
		});
		await assertWebGpu(page);
		assert.deepEqual(errors, []);
		console.log('playable arrivals', JSON.stringify({ initial, handoff: await snapshot() }));
	} finally {
		await h.stop();
	}
});
