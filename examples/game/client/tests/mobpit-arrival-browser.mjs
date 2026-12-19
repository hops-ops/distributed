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

test('initial arrival and real handoff have distinct first playable frames', { timeout: 120_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const source = 'pit.23.-6';
		const target = 'pit.24.-6';
		const { page, errors } = await openPit(h, 'babylon', 'ArrivalBrowser', source);
		await page.waitForFunction(() => window.mobpit.pit.arrival.snapshot()?.status === 'playable', null, { timeout: 30_000 });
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
		const pos = () => page.evaluate(() => {
			const p = window.mobpit.pit;
			return { x: p.me()?.fields.x, y: p.me()?.fields.y, zone: p.room() };
		});
		// The seeded colonnades share a clear east-west lane along y=0.
		const steerDeadline = Date.now() + 10_000;
		while (Math.abs((await pos()).y) > 0.55 && Date.now() < steerDeadline) {
			const key = (await pos()).y > 0 ? 'KeyS' : 'KeyW';
			await page.keyboard.down(key);
			await page.waitForTimeout(100);
			await page.keyboard.up(key);
		}
		assert.ok(Math.abs((await pos()).y) <= 1.5, 'aligned with clear lane');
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
