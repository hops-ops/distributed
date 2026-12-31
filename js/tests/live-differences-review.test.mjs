/** An independent review of the browser's side of difference frames. */
import assert from 'node:assert/strict';
import test from 'node:test';

import { follow } from '../dist/difference.js';
import { createReplicaGraphqlTransport } from '../dist/replica/index.js';
import { FakeScheduler, flush } from './fixtures/game-harness.mjs';
import { wireFrame } from './fixtures/replica-todos.mjs';

const row = (id) => ({ id, title: id.toUpperCase() });
const first = (data) => {
	const frame = wireFrame({ live: { reset: true }, rows: [row('a'), row('b'), row('c')] });
	frame.extensions.distributed.live.frame = 1;
	if (data !== undefined) {
		frame.data = data;
		frame.extensions.distributed.snapshot.records = [];
	}
	return follow(undefined, frame);
};
const changed = (change, more) => ({
	data: null,
	extensions: { distributed: { protocolVersion: 1, difference: { frame: 2, change, ...more } } }
});

for (const [name, change, data] of [
	['a run before the first item', { items: [[0, 2], [-1, 1]] }],
	['a run of fewer than no items', { items: [[0, -1]] }],
	['a run from between two items', { items: [[0.5, 1]] }],
	['a change of an item before the first', { items: [[-1, { fields: {} }]] }],
	['new items of an object', { items: [{ value: 1 }] }, { todos: { id: 'a' } }],
	['new items of nothing', { items: [{ value: 1 }] }, { todos: null }],
	['no change of nothing', { fields: {} }, { todos: null }],
	['no change of a list', { fields: {} }],
	['a run of a text', { items: [[0, 1]] }, { todos: 'text' }],
	['a run of a part of an item', { items: [[0, 0.5]] }],
	['an item twice', { items: [[0, 1], [0, 1]] }],
	['an item of an earlier run', { items: [[0, 2], [1, { fields: {} }]] }],
	['two runs that overlap', { items: [[1, 2], [0, 2]] }],
	['a new item that is a change', { items: [{ fields: {} }] }],
	['a new item that is a list of old ones', { items: [{ items: [] }] }],
	['a revision of what is no row', { fields: {}, revision: ['1', '2'] }, { todos: { id: 'a' } }],
	['a root that does not exist', { items: [] }, {}],
	['a root of nothing', { value: [] }, null],
	...['constructor', '__proto__', 'toString'].map((key) => [
		`a member that every object has, ${key},`,
		{ items: [[0, { fields: JSON.parse(`{"${key}":{"value":1}}`) }]] }
	])
]) {
	test(`${name} does not follow`, () => {
		const last = first(data);
		assert.ok(last);
		const next = follow(last, changed(change));
		assert.equal(next, undefined, JSON.stringify(next?.payload.data));
	});
}

test('a frame that comes again and would fit does not follow', () => {
	const again = changed({ items: [[0, 3]] });
	const second = follow(first(), again);
	assert.ok(second);
	assert.equal(follow(second, again), undefined);
});

test('a difference brings new incarnations and the records that are nowhere shown', () => {
	const gone = {
		model: 'TodoView',
		scopeToken: 'record:z',
		incarnation: '1',
		revision: '9',
		tombstone: true
	};
	const change = { items: [[0, { fields: {}, revision: ['2', '1'] }], [1, 2]] };
	const { records } = follow(first(), changed(change, { records: [gone] })).payload.extensions
		.distributed.snapshot;
	assert.deepEqual(records.filter(({ path }) => path === undefined), [gone]);
	const [recreated] = records.filter(({ scopeToken }) => scopeToken === 'record:a');
	assert.deepEqual([recreated.incarnation, recreated.revision], ['2', '1']);
	assert.deepEqual(recreated.path, ['todos', '0']);
});

test('live queries on one socket each follow their own frames', async () => {
	let socket;
	class Socket {
		static OPEN = 1;
		readyState = 1;
		sent = [];
		constructor() {
			socket = this;
		}
		send(value) {
			this.sent.push(JSON.parse(value));
		}
		close() {}
		receive(message) {
			this.onmessage({ data: JSON.stringify(message) });
		}
	}
	const transport = createReplicaGraphqlTransport({
		getUrl: () => '/graphql',
		getAuth: () => ({ userId: 'alice', role: 'user' }),
		webSocket: Socket,
		fetch: () => new Promise(() => undefined),
		scheduler: new FakeScheduler(),
		random: () => 0
	});
	const shown = [[], []];
	const close = shown.map((seen, n) =>
		transport.subscribe(
			{ document: `subscription Todos${n} { todos { id title } }`, variables: {} },
			{
				next: ({ data }) => seen.push(data.todos.map(({ id }) => id).join('')),
				error: assert.fail,
				complete: assert.fail
			}
		)
	);
	await flush();
	socket.onopen();
	socket.receive({ type: 'connection_ack' });
	await flush();
	const ids = socket.sent.filter(({ type }) => type === 'subscribe').map(({ id }) => id);
	const send = (n, payload) => socket.receive({ type: 'next', id: ids[n], payload });
	for (const [n, rows] of [[row('a'), row('b')], [row('y'), row('z')]].entries()) {
		const frame = wireFrame({ live: { reset: true }, rows });
		frame.extensions.distributed.live.frame = 1;
		send(n, frame);
	}
	const { indexes } = wireFrame().extensions.distributed.snapshot;
	for (const n of [0, 1]) send(n, changed({ items: [[1, 1], [0, 1]] }, { indexes }));
	assert.deepEqual(shown, [['ab', 'ba'], ['yz', 'zy']]);
	for (const end of close) end();
});
