/**
 * Headless Mob Pit world events (Node): rooms and tier cells on their own
 * `celld dev`, the services binary, a scripted player.
 *
 * The room tells its borough it woke (a zone fact); the borough's cell
 * arms its event cycle and, on its own schedule (`ctx.schedule`), starts
 * an invasion: the room reads it off the tick and tells its players
 * (`world.event`), the services see it in the borough cell, and the effect
 * is real — a mob slain during the invasion is back within a second or so
 * (normally four).
 */
import assert from 'node:assert/strict';
import { renameSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import test from 'node:test';

import { isMob } from '../src/generated/mobpit/index.ts';
import { createMobPitClient, MobPitApi } from '../src/mobpit/client.ts';
import { DevApi } from '../src/shared/dev-api.ts';
import { eventually, memoryStorage, until } from './helpers/demo-server.mjs';
import { hunt, startPit } from './helpers/mobpit.mjs';

test('a borough schedules a world event, affects its rooms and restores the event by object ID', { timeout: 600_000 }, async () => {
	const server = await startPit('mobpit');
	const clients = [];
	try {
		const pitApi = new MobPitApi(server.httpUrl, server.roomsUrl);
		const pit = createMobPitClient({
			api: new DevApi({ base: server.httpUrl, name: () => 'Eventer', storage: memoryStorage() }),
			roomsBase: server.roomsUrl,
			neighbours: false
		});
		clients.push(pit);
		await pit.client.connect('pit.0.0');
		const hello = await pit.ready;
		await until(() => pit.world()?.event === 'invasion', 40_000, 'the borough starts an invasion');
		const w = pit.world();
		assert.ok(w.eventUntilMs > Date.now(), 'it runs for a while');
		console.error(`world event: ${w.event} in borough ${w.boroughX},${w.boroughY}, ${Math.round((w.eventUntilMs - Date.now()) / 1000)} s left`);
		const tiers = await eventually(async () => {
			const t = await pitApi.tiers('pit.0.0');
			return t.boroughs.find((b) => b.borough === '0.0')?.event === 'invasion' && t;
		}, 10_000, 'the borough cell shows it');
		assert.ok(tiers);

		// The effect: the fallen rise again at once.
		const layout = pit.pures.pitRoom({ seed: hello.seed, x: 0, y: 0 });
		const mobs = () => pit.client.render().filter((e) => isMob(e) && e.zoneId === 'pit.0.0' && !e.stale).length;
		let killedAt = 0;
		pit.on('kill', () => (killedAt ||= Date.now()));
		await hunt(pit, () => killedAt > 0, 45_000);
		await until(() => mobs() === layout.mobs.length, 3_000, 'the slain mob is back within seconds');
		console.error(`back after ${Date.now() - killedAt} ms`);
		assert.ok(Date.now() - killedAt < 3_500);

		// A cold alarm on a large store may get a valid ID with no name.
		// Exercise that activation deterministically, keeping the real worker,
		// namespace and stored events. Only this temporary entry point changes.
		clients.pop().close();
		const wrapper = join(server.celld.project, 'build/worker');
		renameSync(join(wrapper, 'shim.mjs'), join(wrapper, 'normal.mjs'));
		writeFileSync(join(wrapper, 'shim.mjs'), `
			export * from './normal.mjs';
			export { default } from './normal.mjs';
			import { BoroughCell as Borough } from './normal.mjs';
			export class BoroughCell extends Borough {
				constructor(state, env) {
					if (state.id.equals(env.BOROUGH.idFromName('0.0'))) {
						const id = env.BOROUGH.idFromString(state.id.toString());
						if (id.name !== undefined) throw new Error('expected an unnamed id');
						state = Object.create(state, { id: { value: id } });
					}
					super(state, env);
				}
			}
		`);
		await server.restartCelld();
		const restored = await eventually(async () => {
			const t = await pitApi.tiers('pit.0.0').catch(() => undefined);
			return t?.boroughs.find((b) => b.borough === '0.0');
		}, 15_000, 'unnamed borough reads its own stream');
		// A slow restart can outlive the invasion. Require either its
		// original timer or proof that the same cycle advanced.
		if (Date.now() < w.eventUntilMs || restored.event === w.event) {
			assert.equal(restored.event, w.event);
			assert.equal(restored.eventUntilMs, w.eventUntilMs);
		} else {
			if (!restored.event) assert.equal(restored.eventUntilMs, 0);
			const next = restored.event ? restored : await eventually(async () => {
				const t = await pitApi.tiers('pit.0.0');
				return t.boroughs.find((b) => b.borough === '0.0' && b.event);
			}, 45_000, 'the recovered borough schedules its next event');
			assert.ok(['frenzy', 'blessing'].includes(next.event));
			assert.ok(next.eventUntilMs > w.eventUntilMs);
		}
	} finally {
		for (const c of clients) c.close();
		await server.stop();
	}
});
