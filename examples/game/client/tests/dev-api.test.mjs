import assert from 'node:assert/strict';
import test from 'node:test';
import { DevApi } from '../src/shared/dev-api.ts';

test('a first visit shares the player identity with simultaneous room observers, including after reload', async t => {
	const storage = new Map();
	const options = { storage: { getItem: key => storage.get(key), setItem: (key, value) => storage.set(key, value) } };
	const api = new DevApi(options);
	let guests = 0;
	let sequence = 0;
	t.mock.method(globalThis, 'fetch', async (_, { body }) => {
		const { role, zone, guest } = JSON.parse(body);
		const principal = guest ?? `guest-${++guests}`;
		return Response.json({ principal, guest: principal, zone, ticket: `${role}-${++sequence}` });
	});

	const tickets = await Promise.all([
		api.ticket('pit.0.0'),
		api.ticket('pit.1.0', 'observer'),
		api.ticket('pit.0.1', 'observer')
	]);
	const restored = await new DevApi(options).ticket('pit.0.0');
	assert.equal(guests, 1);
	assert.deepEqual(tickets.map(t => t.principal), Array(3).fill(restored.principal));
	assert.deepEqual(tickets.map(t => t.zone), ['pit.0.0', 'pit.1.0', 'pit.0.1']);
	assert.equal(new Set(tickets.map(t => t.ticket)).size, 3);
	assert.deepEqual(tickets.map(t => t.ticket.split('-')[0]), ['player', 'observer', 'observer']);
});

test('a failed first admission allows a fresh attempt', async t => {
	const api = new DevApi({ storage: { getItem: () => null, setItem: () => {} } });
	const request = t.mock.method(globalThis, 'fetch', async () => Response.json({ guest: 'retry' }));
	request.mock.mockImplementationOnce(async () => new Response('offline', { status: 503 }));
	await assert.rejects(api.ticket('pit.0.0'), /503/);
	assert.equal((await api.ticket('pit.0.0')).guest, 'retry');
});
