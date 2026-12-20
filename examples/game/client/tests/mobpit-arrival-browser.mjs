/** First playable frame evidence across a real rendered Mob Pit doorway. */
import assert from 'node:assert/strict';
import test from 'node:test';
import { openPit, startBrowserPit } from './helpers/webgpu-browser.mjs';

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

async function alignWithDoorway(page) {
	const y = () => page.evaluate(() => window.mobpit.pit.me().fields.y);
	// The seeded colonnades share a clear east-west lane along y=0.
	// A fixed key pulse can fall entirely between frames on a software GPU.
	// Hold until the player reaches or crosses the centre, then let braking settle.
	for (let attempt = 0; attempt < 3; attempt++) {
		const start = await y();
		if (Math.abs(start) <= 0.55) break;
		const key = start > 0 ? 'KeyS' : 'KeyW';
		await page.keyboard.down(key);
		try {
			await page.waitForFunction(sign => sign * window.mobpit.pit.me().fields.y <= 0.55,
				Math.sign(start), { timeout: 10_000 });
		} finally {
			await page.keyboard.up(key);
		}
		await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve()))));
	}
	const offset = await y();
	assert.ok(Math.abs(offset) <= 1.5, `aligned with clear lane, y=${offset}`);
}

// Exercise the real Babylon render loop with a smaller framebuffer on CPU renderers.
const viewport = { width: 640, height: 360 };

test('repeated doorways keep the moving server ghost and input queue close to baseline', { timeout: 120_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const page = await h.browser.newPage({ viewport });
		const errors = [];
		page.on('pageerror', error => errors.push(error.message));
		let delayNext = false;
		// Let the receiving room tick for half a second after admission
		// before the client can see Welcome and replay its commands.
		await page.routeWebSocket('**/zones/pit.24.-6', socket => {
			const server = socket.connectToServer();
			if (!delayNext) return;
			delayNext = false;
			const inbox = [];
			let released = false;
			server.onMessage(message => {
				if (released) return socket.send(message);
				if (inbox.push(message) === 1) setTimeout(() => {
					released = true;
					for (const frame of inbox.splice(0)) socket.send(frame);
				}, 500);
			});
		});
		await page.goto(h.url + '/mobpit/?name=GhostBrowser&zone=pit.23.-6');
		await page.waitForFunction(() => window.mobpit?.pit?.arrival.snapshot()?.status === 'playable');
		await page.evaluate(() => {
			window.mobpit.pit.client.on('handoffMetrics', m => { window.lastWelcome = m.welcomeMs; });
		});
		await alignWithDoorway(page);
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
		const startup = await idleQueue();
		const returns = [];
		const samples = [];
		for (let i = 0; i < 12; i++) {
			if (i === 6) delayNext = true;
			const target = i % 2 ? 'pit.23.-6' : 'pit.24.-6';
			const key = i % 2 ? 'KeyA' : 'KeyD';
			await page.keyboard.down(key);
			try {
				await page.waitForFunction((zone) => {
					const p = window.mobpit.pit;
					return p.room() === zone && p.arrival.snapshot()?.status === 'playable' && p.client.predictor.active;
				}, target, { timeout: 15_000 });
				if (i === 6) assert.ok(await page.evaluate(() => window.lastWelcome >= 490), 'delayed actual Welcome');
				// Sample in motion, after the bridge settles. Idle poses can coincide
				// even with a full queue of unacknowledged commands.
				await page.waitForTimeout(350);
				samples.push(await page.evaluate(async direction => {
					const p = window.mobpit.pit;
					const frames = [];
					const start = performance.now();
					// Several renders can see one authoritative snapshot. Keep those
					// samples, but require a moving window within a bounded time.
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
					} while (performance.now() - start < 1_500);
					return frames;
				}, i % 2 ? -1 : 1));
			} finally {
				await page.keyboard.up(key);
			}
			// Same room, socket path, direction and key release every time.
			if (i % 2 === 1) returns.push(await idleQueue());
		}
		assert.deepEqual(errors, []);
		const summary = samples.map((frames, i) => {
			assert.ok(frames.length >= 3, `insufficient renders at doorway ${i + 1}: ${frames.length}`);
			const movement = (frames.at(-1).x - frames[0].x) * (i % 2 ? -1 : 1);
			assert.ok(movement > 0.5, `server moved through doorway ${i + 1}: ${movement}`);
			return { gap: median(frames.map(f => f.gap)), pending: median(frames.map(f => f.pending)) };
		});
		console.log('moving server ghost', { startup, returns, crossings: summary });
		const growth = visits => median(visits.slice(3)) - median(visits.slice(0, 3));
		assert.ok(growth(returns) <= 2, 'pending commands accumulated on return to the original room');
		// Only the eastbound socket goes through Playwright. Compare three
		// moving visits per direction before and after the delayed admission
		// so a constant extra packet batch on one route cancels out.
		for (const direction of [0, 1]) {
			const visits = summary.filter((_, i) => i % 2 === direction);
			assert.ok(growth(visits.map(s => s.pending)) <= 2, 'pending commands accumulated across handoffs');
			assert.ok(growth(visits.map(s => s.gap)) <= 0.45, 'server ghost drifted across handoffs');
		}
	} finally {
		await h.stop();
	}
});

test('initial arrival and real handoff have distinct first playable frames', { timeout: 120_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const source = 'pit.23.-6';
		const target = 'pit.24.-6';
		const { page, errors } = await openPit(h, 'babylon', 'ArrivalBrowser', source);
		await page.setViewportSize(viewport);
		await page.waitForFunction(() => window.mobpit.pit.arrival.snapshot()?.status === 'playable', null, { timeout: 30_000 });
		const prepared = () => page.evaluate(() => window.mobpit.preparation());
		await page.waitForFunction(() => {
			const stats = window.mobpit.preparation();
			return stats.ready > 0 && stats.ready === stats.predicted && stats.disk?.writes > 0;
		});
		const cold = await prepared();
		assert.ok(cold.retained <= 20);
		// A new document has a new worker. Only the bounded persistent grid
		// cache survives, with the exact same seed and WASM generator.
		await page.reload();
		await page.waitForFunction(() => {
			const g = window.mobpit;
			const stats = g?.preparation();
			return stats?.disk?.hits > 0 && stats.ready === stats.predicted && g.pit.arrival.snapshot()?.status === 'playable';
		});
		const warm = await prepared();
		assert.equal(warm.disk.corrupt, 0);
		assert.equal(warm.memoryHits, 0);
		assert.equal(warm.target, cold.target);
		const snapshot = () => page.evaluate(() => window.mobpit.pit.arrival.snapshot());
		const initial = await snapshot();
		assertPlayable(initial, 'initial', source);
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
		await alignWithDoorway(page);
		await page.keyboard.down('KeyD');
		try {
			await page.waitForFunction((zone) => {
				const p = window.mobpit.pit;
				return p.room() === zone && p.client.predictor.active;
			}, target, { timeout: 30_000 });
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
		const crossed = await prepared();
		assert.equal(crossed.memoryHits, 5, 'consumed the prepared leading edge of the 5×5 visible area');
		assert.notEqual(crossed.target, warm.target);
		assert.ok(crossed.retained <= 20);
		// Compare an actual prepared mesh with direct execution of the generated pure.
		assert.equal(await page.evaluate(async () => {
			const { visibleTerrain } = await import('/src/mobpit/presentation.ts');
			const { pit, scene } = window.mobpit;
			const at = { seed: pit.hello().seed, x: 26, y: -6 };
			const expected = visibleTerrain(pit.pures.terrain(at)).positions;
			const actual = scene.getMeshByName('pit.26.-6-terrain').getVerticesData('position');
			return actual.length === expected.length && actual.every((v, i) => Math.fround(v) === Math.fround(expected[i]));
		}), true, 'the worker and synchronous room surfaces agree');
		console.log('prepared rooms', { diskHits: warm.disk.hits, claimed: crossed.memoryHits });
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
		assert.deepEqual(errors, []);
		console.log('playable arrivals', JSON.stringify({ initial, handoff: await snapshot() }));
	} finally {
		await h.stop();
	}
});

test('a blocked room worker still lets Babylon render and accept authoritative input', { timeout: 60_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const page = await h.browser.newPage();
		const errors = [];
		page.on('pageerror', error => errors.push(error.message));
		await page.route('**/mobpit/room-worker.ts*', route => route.abort());
		await page.goto(h.url + '/mobpit/?name=NoWorker&zone=pit.23.-6');
		await page.waitForFunction(() => {
			const g = window.mobpit;
			return g?.preparation().unavailable && g.pit.arrival.snapshot()?.status === 'playable';
		});
		assert.equal(await page.evaluate(() => window.mobpit.preparation().memoryHits), 0);
		const before = await page.evaluate(() => window.mobpit.pit.me().fields.x);
		await page.keyboard.down('KeyD');
		try {
			await page.waitForFunction(x => {
				const p = window.mobpit.pit;
				return p.client.authority.replica.get(p.hello().entity)?.fields.x > x + 0.5;
			}, before);
		} finally {
			await page.keyboard.up('KeyD');
		}
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});
