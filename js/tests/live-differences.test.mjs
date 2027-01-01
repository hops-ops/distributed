/**
 * A live query over differences: after its first frame the server sends only
 * what changed (`docs/live-query-delivery.md`), and everything after the
 * transport sees the complete results that it would have sent.
 */
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

import { follow } from '../dist/difference.js';
import { DistributedProtocolError, parseDistributedProtocolEnvelope } from '../dist/index.js';
import {
	createDistributedReplica,
	createReplicaDiagnostics,
	createReplicaGraphqlTransport
} from '../dist/replica/index.js';
import { FakeScheduler, flush } from './fixtures/game-harness.mjs';
import { scripted, Todo, Todos, wireFrame } from './fixtures/replica-todos.mjs';

const corpus = JSON.parse(
	readFileSync(
		new URL('../../tests/fixtures/live-difference-corpus.json', import.meta.url),
		'utf8'
	)
);

test("the server's frames make its complete results", () => {
	const last = new Map();
	let differences = 0;
	for (const [line, { read, sent, shows }] of corpus.entries()) {
		const before = JSON.stringify(last.get(read)?.payload);
		const next = follow(last.get(read), sent);
		// `null`: the server's own reader refuses it.
		assert.deepEqual(next?.payload ?? null, shows, `${read}, line ${line + 2}`);
		assert.equal(JSON.stringify(last.get(read)?.payload), before, 'the last result is not written to');
		if (sent.extensions.distributed.difference !== undefined) differences += 1;
		last.set(read, next);
	}
	assert.ok(differences > 15, `the corpus has ${differences} differences`);
});

const row = (id, title) => ({ id, title });
const numbered = (options, frame) => {
	const complete = wireFrame({
		operation: Todos.live.id,
		live: { reset: frame === 1 },
		...options
	});
	complete.extensions.distributed.live.frame = frame;
	return complete;
};
/** What a complete `next` says beside its rows, as a difference. */
const changed = (next, change, frame = next.extensions.distributed.live.frame) => {
	const { indexes, observations } = next.extensions.distributed.snapshot;
	return {
		data: null,
		extensions: {
			distributed: { protocolVersion: 1, difference: { frame, change, indexes, observations } }
		}
	};
};
const evidence = (id, revision) => ({
	path: [],
	model: 'TodoView',
	scopeToken: `record:${id}`,
	incarnation: '1',
	revision,
	tombstone: false
});

/** An accepted command that is done once a frame observes its projection. */
const obligation = {
	projection: 'todos-projector',
	model: 'TodoView',
	scopeToken: 'expect:c'
};
const accepted = parseDistributedProtocolEnvelope({
	...wireFrame().extensions.distributed,
	command: {
		commandId: 'command',
		causationId: 'cause',
		state: 'succeeded_pending_projection',
		consistency: 'eventual',
		expects: [obligation]
	}
}).command;

/** One list as complete frames, and as the differences between them. */
const states = [
	numbered({ position: '1', rows: [row('a', 'A'), row('b', 'B'), row('c', 'C')], revision: '1' }, 1),
	// `b` leaves, `a` goes to the end.
	numbered({ position: '2', rows: [row('c', 'C'), row('a', 'A')], revision: '1' }, 2),
	// `c` changes and `d` enters; both are written at revision 2.
	numbered(
		{
			position: '3',
			rows: [row('d', 'D'), row('c', 'new')],
			revision: '2',
			observations: [{ causationId: 'cause', ...obligation }]
		},
		3
	),
	numbered({ position: '4', rows: [], revision: '2' }, 4)
];
const wire = [
	states[0],
	changed(states[1], { items: [[2, 1], [0, 1]] }),
	changed(states[2], {
		items: [
			{ value: row('d', 'D'), records: [evidence('d', '2')] },
			[0, { fields: { title: { value: 'new' } }, revision: ['1', '2'] }]
		]
	}),
	changed(states[3], { value: [] })
];

/** A replica over the real transport and a scripted socket. */
function connected(options) {
	class Socket {
		static OPEN = 1;
		static opened = [];
		readyState = 0;
		sent = [];
		constructor() {
			Socket.opened.push(this);
		}
		send(value) {
			this.sent.push(JSON.parse(value));
		}
		close() {
			this.readyState = 3;
		}
		accept() {
			this.readyState = Socket.OPEN;
			this.onopen?.();
			this.message({ type: 'connection_ack' });
		}
		message(value) {
			this.onmessage?.({ data: JSON.stringify(value) });
		}
		get subscribed() {
			return this.sent.filter(({ type }) => type === 'subscribe');
		}
	}
	const scheduler = new FakeScheduler();
	const transport = createReplicaGraphqlTransport({
		getUrl: () => '/graphql',
		getAuth: () => ({ userId: 'alice', role: 'user' }),
		webSocket: Socket,
		fetch: () => new Promise(() => undefined),
		scheduler,
		random: () => 0
	});
	const replica = createDistributedReplica({ transport, scheduler, random: () => 0, ...options });
	return { replica, transport, scheduler, sockets: Socket.opened };
}

async function watching(options) {
	const client = connected(options);
	const watch = client.replica.watch(Todos, {}, { live: true });
	await flush();
	const [socket] = client.sockets;
	socket.accept();
	await flush();
	const receive = (payload, id = socket.subscribed.at(-1).id) =>
		socket.message({ type: 'next', id, payload });
	return { ...client, watch, socket, receive };
}

test('the replica asks for differences, and a plain live document does not', async () => {
	const { transport, socket } = await watching();
	transport.live('subscription Board { board }', {}, { next() {}, error() {}, complete() {} });
	await flush();
	const [replica, plain] = socket.subscribed.map(({ payload }) => payload.extensions);
	assert.equal(replica.distributed.differences, true);
	assert.equal(plain, undefined);
});

test('a replica over differences is the replica over complete frames', async () => {
	const { replica, watch, receive } = await watching();
	const complete = scripted();
	const reference = complete.replica.watch(Todos, {}, { live: true });
	await flush();
	const titles = [];
	for (const [index, state] of states.entries()) {
		receive(wire[index]);
		complete.subscriptions[0].observer.next(state);
		if (index === 0) {
			// Shown until the frame that names the command which wrote it.
			for (const client of [replica, complete.replica]) {
				client.createOptimisticLayer(accepted.commandId, (writer) => {
					writer.writeRecord(Todo, 'c', { fields: { title: 'optimistic' } });
				});
				client.markOptimisticLayerAccepted(accepted.commandId, accepted);
			}
		}
		assert.deepEqual(watch.get(), reference.get(), `frame ${index + 1}`);
		assert.deepEqual(replica.dehydrate().payload, complete.replica.dehydrate().payload);
		titles.push(watch.get().data.todos.map(({ title }) => title).join());
	}
	assert.deepEqual(titles, ['A,B,optimistic', 'optimistic,A', 'D,new', '']);
	watch.destroy();
	reference.destroy();
});

/** A difference that fits, and says more than what changed. */
const saying = (more, envelope, difference) => {
	const frame = { ...structuredClone(wire[1]), ...more };
	Object.assign(frame.extensions.distributed, envelope);
	Object.assign(frame.extensions.distributed.difference, difference);
	return frame;
};

for (const [name, frames] of Object.entries({
	'a difference with errors': [wire[0], saying({ errors: [{ message: 'no' }] })],
	'a difference with data': [wire[0], saying({ data: states[1].data })],
	'a difference of another protocol': [wire[0], saying({}, { protocolVersion: 2 })],
	'a difference with a member of a complete frame': [wire[0], saying({}, { cacheScope: 'other' })],
	'a difference with a member nobody knows': [wire[0], saying({}, {}, { newer: 1 })],
	lost: [wire[0], wire[2]],
	repeated: [wire[0], wire[1], wire[1]],
	overtaken: [wire[0], wire[1], wire[0]],
	'first and not complete': [changed(states[0], { items: [[0, 1]] })],
	'of another result': [wire[0], changed(states[1], { items: [[3, 1]] })],
	'of a column the row does not show': [
		wire[0],
		changed(states[1], { items: [[0, { fields: { hidden: { value: 1 } } }]] })
	],
	'of a value that is no list': [wire[0], changed(states[1], { items: [[0, { items: [[0, 1]] }]] })]
})) {
	test(`a frame that is ${name} makes the replica subscribe again`, async () => {
		const { watch, transport, scheduler, socket, receive } = await watching();
		// Another subscription, which the socket stays open for.
		transport.live('subscription Board { board }', {}, { next() {}, error: assert.fail, complete() {} });
		await flush();
		const [{ id }] = socket.subscribed;
		for (const frame of frames.slice(0, -1)) receive(frame, id);
		const shown = watch.get().data;
		receive(frames.at(-1), id);
		assert.deepEqual(watch.get().data, shown, 'nothing of it is shown');
		assert.equal(watch.get().live, 'reconnecting');
		assert.deepEqual(watch.get().errors, []);
		assert.deepEqual(socket.sent.at(-1), { type: 'complete', id });

		await scheduler.advance(1_000);
		assert.equal(socket.subscribed.length, 3, 'on the same socket');
		assert.equal(socket.subscribed[2].payload.extensions.distributed.differences, true);
		// Whatever is still under way for the old subscription is nothing.
		receive(wire[1], id);
		receive(numbered({ position: '9', rows: [row('z', 'Z')] }, 1));
		assert.deepEqual(watch.get().data, { todos: [row('z', 'Z')] });
		assert.equal(watch.get().live, 'active');
		watch.destroy();
	});
}

const misfit = (frame) => changed(states[1], { items: [[9, 1]] }, frame);
/** What each subscription of the replica asked for, on a socket that stays open. */
async function reopening(options) {
	const client = await watching(options);
	client.transport.live('subscription Board { board }', {}, { next() {}, error: assert.fail, complete() {} });
	await flush();
	const asked = () =>
		client.socket.subscribed
			.filter(({ payload }) => payload.extensions !== undefined)
			.map(({ payload }) => payload.extensions.distributed.differences);
	const receive = (payload) => {
		const { id } = client.socket.subscribed.findLast(({ payload }) => payload.extensions !== undefined);
		client.receive(payload, id);
	};
	return { ...client, asked, receive };
}

test('after two differences in a row that do not fit, complete results are asked for', async () => {
	const diagnostics = createReplicaDiagnostics({ maxEvents: 5_000 });
	const { watch, scheduler, socket, asked, receive } = await reopening({ diagnostics });
	const refused = () =>
		diagnostics.snapshot().events.filter(({ kind }) => kind === 'differences-refused');
	for (const [expected, difference] of [
		[[true], misfit(2)],
		[[true, true], saying({ errors: [] })]
	]) {
		assert.deepEqual(asked(), expected);
		assert.deepEqual(refused(), []);
		receive(wire[0]);
		receive(difference);
		await scheduler.advance(1_000);
	}
	const [{ operation }] = refused();
	assert.equal(operation, Todos.live.id);
	// Ten minutes of changes later it is still the same subscription.
	for (let second = 1; second <= 600; second += 1) {
		const frame = numbered({ position: `${second}`, rows: [row('a', `${second}`)] });
		delete frame.extensions.distributed.live.frame;
		receive(frame);
		await scheduler.advance(1_000);
	}
	assert.deepEqual(asked(), [true, true, undefined]);
	assert.equal(refused().length, 1);
	assert.deepEqual(watch.get().data, { todos: [row('a', '600')] });
	assert.equal(watch.get().live, 'active');
	// Nor are they asked for when the stream is opened again for another reason.
	const { id } = socket.subscribed.at(-1);
	socket.message({ type: 'error', id, payload: [{ extensions: { code: 'LIVE_RESET_REQUIRED' } }] });
	await scheduler.advance(1_000);
	assert.deepEqual(asked(), [true, true, undefined, undefined]);
	watch.destroy();
});

test('a difference that fits forgets the one that did not', async () => {
	const { watch, scheduler, asked, receive } = await reopening();
	for (let round = 0; round < 3; round += 1) {
		receive(wire[0]);
		receive(wire[1]);
		receive(misfit(3));
		// The longest of the growing delays before it is begun anew.
		await scheduler.advance(4_000);
	}
	assert.deepEqual(asked(), [true, true, true, true]);
	watch.destroy();
});

test('a difference does not follow a result that was not counted', () => {
	const uncounted = numbered({ rows: [row('a', 'A')] });
	delete uncounted.extensions.distributed.live.frame;
	const first = follow(undefined, uncounted);
	assert.ok(first);
	assert.equal(follow(first, changed(states[1], { items: [[0, 1]] }, 1)), undefined);
});

test('a difference that nobody asked for shows nothing', async () => {
	const { transport, socket } = await watching();
	const seen = [];
	transport.live(
		'subscription Board { board }',
		{},
		{ next: (result) => seen.push(result), error: (error) => seen.push(error), complete() {} }
	);
	await flush();
	const { id } = socket.subscribed.at(-1);
	socket.message({ type: 'next', id, payload: wire[1] });
	assert.equal(seen.length, 1);
	assert.ok(seen[0] instanceof DistributedProtocolError, String(seen[0]));
	assert.deepEqual(socket.sent.at(-1), { type: 'complete', id });
});

test('a server that does not know differences is followed as before', async () => {
	const { watch, receive } = await watching();
	for (const position of ['1', '2', '3']) {
		const frame = numbered({ position, rows: [row('a', position)] });
		delete frame.extensions.distributed.live.frame;
		receive(frame);
		assert.deepEqual(watch.get().data, { todos: [row('a', position)] });
	}
	assert.equal(watch.get().live, 'active');
	watch.destroy();
});
