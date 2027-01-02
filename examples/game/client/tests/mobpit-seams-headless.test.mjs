/**
 * A fracture's durable room-ecology fact can arrive while its destination
 * is entirely cold. The same production fact route pushes to active rooms,
 * and a dormant or hibernated room recovers unexpired disturbances.
 */
import assert from 'node:assert/strict';
import test from 'node:test';
import { createMobPitClient } from '../src/mobpit/client.ts';
import { DevApi } from '../src/shared/dev-api.ts';
import { isPit, pitFields } from '../src/generated/mobpit/index.ts';
import { eventually, memoryStorage, until } from './helpers/demo-server.mjs';
import { startPit } from './helpers/mobpit.mjs';

test('room ecology facts survive cold, active and dormant room lifecycle', { timeout: 120_000 }, async () => {
	const server = await startPit('mobpit', { ZONE_HIBERNATE_AFTER_MS: '12000' });
	const clients = [];
	const source = 'pit.-15.-18';
	const destination = 'pit.-14.-18';
	const base = `${server.celld.url}/room-ecology/${destination}`;
	const info = () => fetch(`${server.celld.url}/zones/${destination}/info`).then(r => r.json());
	let seq = 0;
	const current = () => Math.floor(Date.now() / 1000);
	const fact = async (disturbance, from = source) => {
		const step = ++seq;
		const principal = `zone:${from}`;
		const response = await fetch(`${base}/room_ecology.disturb`, {
			method: 'POST',
			headers: {
				'content-type': 'application/json',
				'x-distributed-internal-secret': server.celld.secret,
				'x-distributed-service-id': 'mobpit-seam-test',
				'x-distributed-principal-partition': principal,
				'x-user-id': principal,
				'x-game-zone': from,
				'x-game-tick': String(step),
				'x-game-content-version': 'test',
				'x-game-emitted-at-ms': String(Date.now()),
				'x-game-activation': '1',
				'x-game-config-version': 'test',
				'x-game-seq': String(step),
			},
			body: JSON.stringify({ commandId: `seam-test-${step}`, input: { destination, disturbance } }),
		});
		return { status: response.status, body: await response.text() };
	};
	const read = async () => {
		const r = await fetch(base, { headers: { 'x-distributed-internal-secret': server.celld.secret } });
		assert.equal(r.status, 200);
		return r.json();
	};
	const fracture = (cell, until) => ({ kind: 'ice', fracture: { plate: { x: -14, y: -18, cell }, until } });
	const exact = async (event, expected = 200, from = source) => {
		const result = await fact(event, from);
		assert.equal(result.status, expected, result.body);
	};
	const connect = async (name) => {
		const api = new DevApi({ base: server.httpUrl, name: () => name, storage: memoryStorage() });
		const pit = createMobPitClient({ api, roomsBase: server.roomsUrl, wake: false });
		clients.push(pit.client);
		await pit.client.connect(destination);
		await pit.ready;
		await until(() => pit.client.predictor?.active, 10_000, 'bound');
		return pit;
	};
	const cracks = (pit) => {
		const entity = pit.client.render().find(e => isPit(e) && e.zoneId === destination);
		return entity ? pitFields(entity).cracksLo : null;
	};
	try {
		assert.equal((await fetch(base)).status, 401, 'cell requires the internal secret');
		assert.equal((await info()).awake, false);
		assert.deepEqual(await read(), { version: 0, fractures: [], embers: [] }, 'a virgin ecology inbox has an empty view');
		assert.equal((await info()).awake, false, 'an empty view read keeps the destination cold');
		const expiry = current() + 40;
		await exact(fracture(0, expiry));
		await exact(fracture(0, expiry - 1));
		await exact(fracture(63, expiry), 422, 'pit.-15.-18'); // outside sender's apron
		await exact(fracture(8, expiry), 422, 'pit.-16.-18');
		const sent = current() - 20;
		const ember = { kind: 'fire', ember: { x: -15, y: -18, lane: 2, hops: 0, sent } };
		await exact(ember);
		await exact(ember);
		const cold = await read();
		assert.deepEqual(cold.fractures, [{ plate: { x: -14, y: -18, cell: 0 }, until: expiry }]);
		assert.deepEqual(cold.embers, [ember.ember]);
		assert.equal((await info()).awake, false, 'durable disturbances never wake a cold room');
		await server.restartCelld();
		// No crack lasts longer than 44 s, and on a busy machine the restart can.
		const kept = await read();
		const thawed = !kept.fractures.length && current() >= expiry;
		assert.deepEqual(kept, thawed ? { ...cold, fractures: [] } : cold, 'durable room state survives celld process restart');
		assert.equal((await info()).awake, false);

		// The restart may have taken most of the 40 s that it had.
		await exact(fracture(0, current() + 40));
		let pit = await connect('SeamSkater');
		await until(() => cracks(pit) === 1, 8_000, 'cold fracture hydrated');
		await exact(fracture(8, current() + 40));
		await until(() => cracks(pit) === 257, 8_000, 'active pushed fracture');

		pit.client.close();
		await eventually(async () => { const s = await info(); return s.awake && !s.ticking; }, 20_000, 'dormant room');
		// No crack lasts longer than 44 s: renew those from before.
		for (const cell of [0, 8, 16]) await exact(fracture(cell, current() + 40));
		await eventually(async () => !(await info()).awake, 30_000, 'hibernated room');
		await exact(fracture(24, current() + 40));
		assert.equal((await info()).awake, false, 'hibernated destination stays asleep');

		pit = await connect('SeamReturn');
		await until(() => cracks(pit) === 0x01010101, 8_000, 'all four fractures restored');
		assert.equal((await read()).fractures.length, 4);
	} finally {
		for (const client of clients) client.close();
		await server.stop();
	}
});
