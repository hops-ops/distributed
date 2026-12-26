import assert from 'node:assert/strict';
import test from 'node:test';
import { DevApi } from '../src/shared/dev-api.ts';
import { memoryStorage } from './helpers/demo-server.mjs';

test('a slow first join and concurrent watches create one guest with distinct tickets', async t => {
	const storage = memoryStorage();
	const first = Promise.withResolvers();
	const requests = [];
	t.mock.method(globalThis, 'fetch', async (_url, { body }) => {
		const input = JSON.parse(body);
		const n = requests.push(input);
		if (n === 1) await first.promise;
		return Response.json({ guest: input.guest ?? 'guest-' + n, ticket: n, zone: input.zone });
	});
	const api = new DevApi({ storage });
	const player = api.ticket('pit.0.0');
	const neighbours = Array.from({ length: 8 }, (_, i) => api.ticket('pit.' + (i + 1) + '.0', 'observer'));
	assert.equal(requests.length, 1);
	first.resolve();
	const tickets = await Promise.all([player, ...neighbours]);
	assert.equal(new Set(tickets.map(t => t.ticket)).size, 9);
	assert.ok(requests.slice(1).every(r => r.role === 'observer' && r.guest === tickets[0].guest));
	assert.equal(new DevApi({ storage }).guest, tickets[0].guest);
});

test('a failed first join releases observers and allows a fresh retry', async t => {
	let attempts = 0;
	t.mock.method(globalThis, 'fetch', async () => {
		if (++attempts === 1) throw Error('disconnected');
		return Response.json({ guest: 'reconnected', ticket: attempts });
	});
	const api = new DevApi({ storage: memoryStorage() });
	await Promise.all([
		assert.rejects(api.ticket('pit.0.0'), /disconnected/),
		assert.rejects(api.ticket('pit.1.0', 'observer'), /disconnected/)
	]);
	assert.equal(attempts, 1);
	assert.equal((await api.ticket('pit.0.0')).guest, 'reconnected');
});
