/**
 * Live queries beside other queries of their list, in `snapshot` mode
 * (docs/live-query-delivery.md). No change is missed, and what it costs is bounded:
 *
 * 1. Each frame of an open stream writes the lists that it has. Once that has ended, they
 *    are as another open stream said them last.
 * 2. An answer leaves a list that an open stream brings, and completes its rows, unless a
 *    command asked for it.
 * 3. A stream that says nothing for five seconds of what another result says is taken for
 *    lost, once.
 */
import assert from 'node:assert/strict';
import test from 'node:test';

import { GraphqlWsError } from '../dist/index.js';
import { createDistributedReplica } from '../dist/replica/index.js';
import { random as randomFrom } from './fixtures/cache-engine-random.mjs';
import { FakeScheduler, flush } from './fixtures/game-harness.mjs';
import { liveFrame } from './fixtures/offline-client.mjs';
import { World } from './fixtures/offline-world.mjs';
import {
	commandArtifact,
	commandRuntime,
	eventualResponse,
	projectionObservation
} from './fixtures/replica-commands.mjs';
import { Ascending, listed, listFrame, SCOPE, writeTodo } from './fixtures/replica-lists.mjs';
import { scripted, Todo, Todos, wireFrame } from './fixtures/replica-todos.mjs';
import { add, edit, remove, sharedLists } from './fixtures/shared-lists.mjs';

const SECOND = 1_000;
const MINUTE = 60 * SECOND;
const TEN_MINUTES = 10 * MINUTE;

const rows = (...ids) => ids.map((id) => ({ id, revision: 1 }));
const only = (...ids) => (row) => ids.includes(row.id);
const right = (page, ...names) => {
	for (const name of names) assert.deepEqual(page.shown(name), page.fresh(name), name);
};
/** Queries of one list. `titles` is the live one wherever it matters. */
const QUERIES = {
	titles: { fields: ['title'] },
	states: { fields: ['done'] },
	dates: { fields: ['date'] }
};

/** Two queries of a list to which the service gives different rows. */
const NEVER = {
	titles: { ...QUERIES.titles, members: ({ id }) => !id.endsWith('1') },
	states: { ...QUERIES.states, members: ({ id }) => !id.endsWith('2') }
};

/** `done` of a row says whether the list `open` has it. */
const OPEN = { lists: { open: ({ done }) => done !== 'yes' } };

/** What a command asks for of which the client does not know the effect. */
const COMMAND = { dependencies: ['todos'], models: [], relationships: [] };

/* What the review of #664 (js/tests/request-loops-review*.test.mjs there) expects. */

test('a live query shows a new row beside another query of the list that was shown later', async () => {
	const page = sharedLists(QUERIES);
	page.rows = rows('1', '2');
	const live = page.show('titles');
	await page.scheduler.advance(SECOND);
	page.show('states', false);
	await page.scheduler.advance(SECOND);
	page.commit(add('3'));
	await page.scheduler.advance(TEN_MINUTES);
	assert.equal(live.get().status, 'ready');
	assert.equal(page.ids('titles'), '1,2,3');
});

test('a live query and another one of its list do not ask for each other without end, if the service gives them other rows', async () => {
	const page = sharedLists(
		{
			titles: { ...QUERIES.titles, members: only('1', '2') },
			states: { ...QUERIES.states, members: only('2', '3') }
		},
		{ latency: { there: 5, back: 5, begin: 50, frame: 50 }, most: 3_000 }
	);
	page.rows = rows('1', '2', '3');
	page.show('titles');
	await page.scheduler.advance(SECOND);
	page.show('states', false);
	await page.scheduler.advance(TEN_MINUTES);
	const { requests, streams } = page.cost();
	assert.ok(requests + streams < 100, `${requests} requests and ${streams} streams`);
});

test('nor if the frames of the live one fail in part, and each stream begins with two of them', async () => {
	const page = sharedLists(QUERIES, {
		latency: { there: 10, back: 10, begin: 50, frame: 50 },
		again: 50,
		most: 3_000
	});
	page.rows = rows('1', '2');
	page.stream = () => 'partly';
	page.show('titles');
	await page.scheduler.advance(10);
	page.show('states', false);
	await page.scheduler.advance(TEN_MINUTES);
	const { requests, streams } = page.cost();
	assert.ok(requests + streams < 200, `${requests} requests and ${streams} streams`);
});

test('rows that come after a partial failure are shown, beside another query of the list', async () => {
	const page = sharedLists(QUERIES, { latency: { there: 50, back: 50, begin: 5, frame: 5 } });
	page.rows = rows('1', '2');
	page.stream = () => 'partly';
	const live = page.show('titles');
	await page.scheduler.advance(SECOND);
	page.show('states', false);
	await page.scheduler.advance(SECOND);
	page.commit(add('3'));
	await page.scheduler.advance(MINUTE);
	// The failure is over, and each frame is whole from now on.
	page.stream = () => 'whole';
	page.commit(add('4'));
	await page.scheduler.advance(TEN_MINUTES);
	assert.equal(live.get().status, 'ready');
	assert.equal(page.ids('titles'), '1,2,3,4');
});

test('a query whose stream has gone silent is asked for when another shows that it lacks a row', async () => {
	const page = sharedLists(QUERIES, { mode: 'resumable' });
	page.rows = rows('1', '2');
	page.stream = () => 'partly';
	page.show('states');
	await page.scheduler.advance(SECOND);
	page.stream = () => 'silent';
	page.commit(add('3'));
	const other = page.show('titles', false);
	await page.scheduler.advance(SECOND);
	void other.refresh();
	await page.scheduler.advance(TEN_MINUTES);
	assert.equal(page.ids('titles'), '1,2,3');
	assert.equal(page.ids('states'), '1,2,3');
});

/* A frame and an answer that came later than its stream. */

test('a frame from before the answer of another query does not take its rows away', async () => {
	const page = sharedLists(QUERIES, { latency: { frame: 400 } });
	page.rows = rows('1', '2');
	const live = page.show('titles');
	await page.scheduler.advance(SECOND);
	const seen = [];
	live.subscribe(({ data: { todos } }) => todos && seen.push(todos.length));
	page.commit(add('3'));
	await page.scheduler.advance(100);
	// The frame with row 3 is on its way, and the one with row 4 is made.
	page.commit(add('4'));
	page.show('states', false);
	await page.scheduler.advance(MINUTE);
	assert.deepEqual(seen, [...seen].sort(), `rows at a time: ${seen}`);
	right(page, 'titles', 'states');
});

test('nor does an answer from before a frame, if another one has said the same as the frame', async () => {
	const requests = { states: { there: 20, back: 10 }, dates: { there: 5, back: 200 } };
	const page = sharedLists(QUERIES, {
		latency: (which, name) => requests[name]?.[which] ?? 25
	});
	page.rows = rows('1', '2');
	page.show('titles');
	await page.scheduler.advance(SECOND);
	page.show('states', false);
	page.show('dates', false);
	// `dates` is read before this, and `states`, which was asked for first, after it.
	await page.scheduler.advance(10);
	page.commit(add('3'));
	await page.scheduler.advance(MINUTE);
	right(page, 'titles', 'states', 'dates');
});

test('an answer leaves the list that a stream brings, and its row is whole once the stream has it', async () => {
	const page = sharedLists(QUERIES, { latency: { frame: 200 } });
	page.rows = rows('1', '2');
	page.show('titles');
	const other = page.show('states', false);
	await page.scheduler.advance(SECOND);
	page.commit((all) => add('3')(edit('1', { done: 'yes' })(all)));
	void other.refresh();
	await page.scheduler.advance(100);
	assert.equal(page.ids('states'), '1,2');
	assert.equal(page.shown('states').rows[0].done, 'yes');
	assert.equal(other.get().status, 'ready');
	await page.scheduler.advance(MINUTE);
	right(page, 'titles', 'states');
	assert.deepEqual(page.cost(), { requests: 3, streams: 1 });
});

test('an answer makes a stale list good that a stream brings, if it has the same rows', async () => {
	for (const [change, status] of [[undefined, 'ready'], [add('3'), 'stale']]) {
		const page = sharedLists(QUERIES, { latency: { frame: 200 } });
		page.rows = rows('1', '2');
		const live = page.show('titles');
		page.show('states', false);
		await page.scheduler.advance(SECOND);
		if (change) page.commit(change);
		page.replica.markIndexStale({ field: 'todos', arguments: { list: 'all' } }, 'by hand');
		await page.scheduler.advance(100);
		assert.equal(live.get().status, status);
		assert.equal(page.ids('titles'), '1,2');
		const { requests } = page.cost();
		await page.scheduler.advance(MINUTE);
		right(page, 'titles', 'states');
		assert.ok(page.cost().requests <= requests + 1, 'for what the new row lacks');
	}
});

test('an answer is taken that has a row twice, and older than a frame had it', async () => {
	const page = sharedLists(
		{ titles: QUERIES.titles, both: { fields: ['done'], and: 'open' } },
		{ ...OPEN, latency: (which, name) => (name === 'both' && which === 'back' ? 200 : 10) }
	);
	page.rows = rows('1', '2');
	page.show('titles');
	const both = page.show('both', false);
	await page.scheduler.advance(SECOND);
	void both.refresh();
	await page.scheduler.advance(50);
	page.commit(edit('1', { title: 'new' }));
	await page.scheduler.advance(MINUTE);
	assert.deepEqual(both.get().errors, []);
	right(page, 'titles', 'both');
});

test('rows without a key are of the query itself: its own answer writes them, and no other one', async () => {
	const board = (name) => ({
		...Todos,
		id: `query:${name}`,
		protocol: { ...Todos.protocol, operation: `query:${name}` },
		live: { ...Todos.live, id: `live:${name}` },
		roots: [
			{
				...Todos.roots[0],
				responseKey: 'board',
				field: 'board',
				selection: {
					typename: 'Entry',
					storage: { kind: 'embedded' },
					members: [Todos.roots[0].selection.members[1]]
				}
			}
		]
	});
	const says = (operation, ...titles) => ({
		...wireFrame({
			operation,
			rows: [],
			recordsComplete: false,
			indexesComparable: false,
			...(operation.startsWith('live:') && { live: { mode: 'snapshot', reset: true } })
		}),
		data: { board: titles.map((title) => ({ title })) }
	});
	const { replica, fetches, subscriptions } = scripted();
	const live = replica.watch(board('live'), {}, { live: true });
	const shown = () => live.get().data.board.map(({ title }) => title).join();
	await flush();
	fetches[0].resolve(says('query:live', 'x', 'y'));
	await flush();
	subscriptions[0].observer.next(says('live:live', 'x', 'y'));
	void live.refresh();
	await flush();
	fetches.at(-1).resolve(says('query:live', 'z', 'x', 'y'));
	await flush();
	assert.equal(shown(), 'z,x,y');
	subscriptions[0].observer.next(says('live:live', 'z', 'y'));
	const other = replica.watch(board('other'), {});
	void other.refresh();
	await flush();
	fetches.at(-1).resolve(says('query:other', 'w'));
	await flush();
	assert.equal(shown(), 'z,y');
	// A frame of which a row failed brings none.
	subscriptions[0].observer.next({
		...says('live:live', null, 'y'),
		errors: [{ message: 'it failed', path: ['board', 0, 'title'] }]
	});
	void other.refresh();
	await flush();
	fetches
		.findLast(({ request }) => request.artifact.id === 'query:other')
		.resolve(says('query:other', 'w'));
	await flush();
	assert.equal(shown(), 'w');
	live.destroy();
	other.destroy();
});

/**
 * Queries of `board`, a list of rows without a key, each with the fields that its name has.
 * If `nested`, they are in a row that has one. If `keyed`, they have a key and no evidence.
 */
function boards({ nested = false, keyed = false } = {}) {
	const scheduler = new FakeScheduler(flush);
	const page = { rows: ['x', 'y'], born: '1', fails: {}, requests: 0, streams: 0, watches: {} };
	const says = (name) => {
		const rows = page.rows.map((row) => ({
			...(keyed && { id: row }),
			...Object.fromEntries(name.split('+').map((field) => [field, `${field} of ${row}`]))
		}));
		return nested ? [{ id: '1', entries: rows }] : rows;
	};
	const [id, title] = Todos.roots[0].selection.members;
	const evidence = { model: 'TodoView', scopeToken: 'record:1', revision: '1', tombstone: false };
	const result = (operation, name, live) => ({
		...wireFrame({
			operation,
			records: nested ? [{ path: ['board', '0'], incarnation: page.born, ...evidence }] : [],
			recordsComplete: !keyed,
			indexesComparable: false,
			...(live && { live: { mode: 'snapshot', reset: true } })
		}),
		data: { board: page.fails[name]?.length === 1 ? null : says(name) },
		...(page.fails[name] && { errors: [{ message: 'it failed', path: page.fails[name] }] })
	});
	page.replica = createDistributedReplica({
		scheduler,
		random: () => 0,
		transport: {
			fetch: async ({ operationId }) => {
				page.requests += 1;
				// So that a test of a page that asks without end ends.
				if (page.requests > 500) await new Promise(() => undefined);
				return result(operationId, operationId.slice('query:'.length));
			},
			subscribe({ operationId }, observer) {
				page.streams += 1;
				const name = operationId.slice('live:'.length);
				scheduler.setTimeout(() => observer.next(result(operationId, name, true)), 10);
				return () => undefined;
			}
		}
	});
	page.show = (name, live = false) => {
		const fields = name.split('+').map((field) => ({ ...title, responseKey: field, field }));
		const entries = keyed
			? { ...Todos.roots[0].selection, members: [id, ...fields] }
			: { typename: 'Entry', storage: { kind: 'embedded' }, members: fields };
		const branch = {
			kind: 'branch',
			semantic: 'relationship',
			responseKey: 'entries',
			field: 'entries',
			cardinality: 'many',
			nullable: false,
			dependencies: ['todos'],
			selection: entries
		};
		const artifact = {
			...Todos,
			id: `query:${name}`,
			protocol: { ...Todos.protocol, operation: `query:${name}` },
			live: { ...Todos.live, id: `live:${name}` },
			roots: [
				{
					...Todos.roots[0],
					responseKey: 'board',
					field: 'board',
					selection: nested
						? { ...Todos.roots[0].selection, members: [id, branch] }
						: entries
				}
			]
		};
		page.watches[name] = page.replica.watch(artifact, {}, { live });
		page.watches[name].subscribe(() => undefined);
	};
	page.settle = () => scheduler.advance(MINUTE);
	page.right = (...names) => {
		for (const name of names) {
			const { status, data } = page.watches[name].get();
			assert.deepEqual({ status, rows: data.board }, { status: 'ready', rows: says(name) }, name);
		}
	};
	return page;
}

test('queries with other fields of rows without a key each have their own, and come to rest', async () => {
	const page = boards();
	for (const name of ['title', 'done']) {
		page.show(name);
		await page.settle();
	}
	page.right('title', 'done');
	assert.equal(page.requests, 2);
	// A list of another length is another one: who does not have it asks for it.
	page.rows = ['x', 'y', 'z'];
	void page.watches.title.refresh();
	await page.settle();
	void page.watches.done.refresh();
	await page.settle();
	page.right('title', 'done');
	assert.ok(page.requests <= 5, `${page.requests} requests`);
});

test('so do those with other fields of such rows in a row that has a key', async () => {
	const page = boards({ nested: true });
	for (const name of ['title', 'done']) {
		page.show(name);
		await page.settle();
	}
	page.right('title', 'done');
	assert.equal(page.requests, 2);
	// Those of a row that is another one now are not shown, whatever is known of them.
	page.born = '2';
	page.rows = ['v', 'w'];
	void page.watches.done.refresh();
	await page.settle();
	page.right('title', 'done');
	assert.equal(page.requests, 4);
});

test('a query with more fields is asked for again if another one has other values', async () => {
	const page = boards();
	for (const name of ['title+done', 'title']) {
		page.show(name);
		await page.settle();
	}
	assert.equal(page.requests, 1);
	page.rows = ['z', 'y'];
	void page.watches.title.refresh();
	await page.settle();
	page.right('title+done', 'title');
	assert.equal(page.requests, 3);
});

test('also if both are live, and no stream is taken for lost for the rows of the other', async () => {
	const page = boards();
	for (const name of ['title', 'done']) {
		page.show(name, true);
		await page.settle();
	}
	page.right('title', 'done');
	assert.equal(page.requests, 2);
	assert.equal(page.streams, 2);
});

test('but it is if it says nothing of what its own query is answered', async () => {
	const page = boards();
	page.show('title', true);
	await page.settle();
	page.rows = ['z', 'y'];
	void page.watches.title.refresh();
	await page.settle();
	page.right('title');
	assert.equal(page.streams, 2);
});

test('one whose rows failed in part is asked for again once another one has the list', async () => {
	const page = boards();
	page.fails = { title: ['board', 0, 'title'] };
	page.show('title');
	await page.settle();
	assert.equal(page.watches.title.get().status, 'error');
	page.show('done');
	await page.settle();
	assert.ok(page.requests < 10, `${page.requests} requests`);
	page.fails = {};
	void page.watches.done.refresh();
	await page.settle();
	page.right('title', 'done');
});

test('and so is one whose rows are whole, if the list fails for a stream', async () => {
	const page = boards();
	for (const name of ['title', 'done']) {
		page.show(name);
		await page.settle();
	}
	page.rows = ['z', 'y'];
	page.fails = { done: ['board'] };
	page.show('done', true);
	await page.settle();
	page.right('title');
	assert.equal(page.requests, 4);
});

test('but not for the rows that a live one had before', async () => {
	const page = boards();
	page.show('done', true);
	await page.settle();
	page.show('title');
	await page.settle();
	page.rows = ['x', 'y', 'z'];
	const { requests } = page;
	void page.watches.title.refresh();
	await flush();
	page.right('title');
	assert.equal(page.requests, requests + 1);
});

test('and they are stale from a command on until it has been asked for them', async () => {
	const page = boards();
	page.show('done', true);
	await page.settle();
	page.show('title');
	await page.settle();
	const shown = [];
	page.watches.title.subscribe(({ status }) => shown.push(status));
	page.rows = ['z', 'y'];
	await page.replica.revalidate(COMMAND);
	assert.deepEqual([...new Set(shown)], ['ready', 'stale']);
	page.right('title', 'done');
});

test('and rows that were gone do not come back with those of the other', async () => {
	for (const keyed of [false, true]) {
		const page = boards({ keyed });
		const shown = [];
		for (const name of ['title', 'done']) {
			page.show(name);
			await page.settle();
		}
		for (const [left, name] of [[[], 'title'], [['v', 'w'], 'done']]) {
			page.rows = left;
			void page.watches[name].refresh();
			await page.settle();
			page.right('title', 'done');
			page.watches.title.subscribe(({ data }) => shown.push(...data.board));
		}
		assert.ok(!shown.some(({ title }) => title === 'title of x'));
	}
});

test('and a page that is stored has both', async () => {
	const page = boards();
	for (const name of ['title', 'done']) {
		page.show(name);
		await page.settle();
	}
	const seed = page.replica.dehydrate();
	const other = boards();
	assert.equal(other.replica.hydrate(seed, { protocolVersion: 1, ...seed.scope }), true);
	for (const name of ['title', 'done']) other.show(name);
	other.right('title', 'done');
});

test('a page that is hydrated again takes the lists that no open stream brings', async () => {
	const pages = [];
	for (const ids of [['1'], ['1', '2']]) {
		const page = sharedLists(QUERIES);
		page.rows = rows(...ids);
		page.show('titles', pages.length === 0);
		await page.scheduler.advance(SECOND);
		pages.push(page);
	}
	const [page, { replica }] = pages;
	const seed = replica.dehydrate();
	const scope = { protocolVersion: 1, ...seed.scope };
	page.stream = () => 'silent';
	assert.equal(page.replica.hydrate(seed, scope), true);
	assert.equal(page.ids('titles'), '1');
	page.watches.titles.destroy();
	assert.equal(page.replica.hydrate(seed, scope), true);
	page.show('titles', false);
	assert.equal(page.ids('titles'), '1,2');
});

test('and they stay, whatever was left to a stream that the page closed just before', async () => {
	const page = sharedLists(QUERIES);
	page.rows = rows('1');
	page.show('titles');
	page.show('states', false);
	await page.scheduler.advance(SECOND);
	page.stream = () => 'silent';
	page.commit(add('2'));
	void page.watches.states.refresh();
	await page.scheduler.advance(SECOND);
	page.commit(add('3'));
	const server = sharedLists(QUERIES);
	server.rows = page.rows;
	server.show('titles', false);
	await server.scheduler.advance(SECOND);
	const seed = server.replica.dehydrate();
	page.watches.titles.destroy();
	assert.equal(page.replica.hydrate(seed, seed.scope), true);
	page.show('titles', false);
	await flush();
	right(page, 'titles');
});

test('and the later rows of one that a stream does bring', async () => {
	const pages = [];
	for (const title of ['old', 'new']) {
		const page = sharedLists(QUERIES);
		page.rows = rows('1', '2');
		if (title === 'new') page.commit(edit('1', { title }));
		page.show('titles');
		await page.scheduler.advance(SECOND);
		pages.push(page);
	}
	const [page, { replica, fresh }] = pages;
	page.stream = () => 'silent';
	const seed = replica.dehydrate();
	assert.equal(page.replica.hydrate(seed, seed.scope), true);
	assert.deepEqual(page.shown('titles'), fresh('titles'));
});

test('two live queries change a list no more often than their streams say something', async () => {
	// The frames of one come long after those of the other.
	const page = sharedLists(QUERIES, { latency: (which, name) => (name === 'states' ? 300 : 10) });
	page.rows = rows('1', '2');
	const live = page.show('titles');
	page.show('states');
	await page.scheduler.advance(SECOND);
	const shown = [page.ids('titles')];
	live.subscribe(() => page.ids('titles') !== shown.at(-1) && shown.push(page.ids('titles')));
	for (const id of ['3', '4', '5', '6']) {
		page.commit(add(id));
		await page.scheduler.advance(100);
	}
	await page.scheduler.advance(TEN_MINUTES);
	right(page, 'titles', 'states');
	assert.ok(shown.length > 5, 'an older frame has put rows back');
	assert.ok(shown.length <= 1 + 2 * 4, `lists in turn: ${shown.join(' ')}`);
});

/* A stream ends. */

const REFUSED = (_, { observer }) => observer.error(new GraphqlWsError('FORBIDDEN', false));
const LOST = (_, { observer }) => observer.error(new GraphqlWsError('the socket is lost', true));
const ENDS = {
	'its page closes it': ({ watches }) => watches.states.destroy(),
	'the service completes it': (_, { observer }) => observer.complete(),
	'it is refused': REFUSED,
	'it is lost': LOST,
	'its frame is no frame': (_, { observer }) => observer.next({ data: null })
};

/**
 * Two live queries. The stream of `titles` has told of `change`, and then a frame of
 * `states` arrives from before that.
 */
async function behind(change = remove('2')) {
	const page = sharedLists(QUERIES, {
		latency: (which, name) => (which === 'frame' && name === 'states' ? 200 : 10)
	});
	page.rows = rows('1', '2');
	page.show('titles');
	await page.scheduler.advance(SECOND);
	page.show('states');
	await page.scheduler.advance(50);
	page.commit(change);
	await page.scheduler.advance(165);
	assert.equal(page.ids('titles'), '1,2');
	return page;
}

for (const [how, end] of Object.entries(ENDS)) {
	test(`a list is as an open stream said it once another one has ended: ${how}`, async () => {
		const page = await behind();
		const { requests, streams } = page.cost();
		end(page, page.streams.at(-1));
		await flush();
		right(page, 'titles');
		assert.equal(page.cost().streams, streams);
		assert.ok(!page.requests.slice(requests).includes('titles'), 'it is not asked for');
		await page.scheduler.advance(TEN_MINUTES);
		right(page, 'titles', ...(how === 'it is lost' ? ['states'] : []));
	});
}

for (const how of ['failed', 'invalid']) {
	test(`and also if its frames bring the list no more: ${how}`, async () => {
		for (const reads of [undefined, () => ['todos']]) {
			const page = sharedLists(
				{ titles: { ...QUERIES.titles, reads }, states: { ...QUERIES.states, reads } },
				{ latency: (which, name) => (which === 'frame' && name === 'states' ? 200 : 10) }
			);
			page.rows = rows('1', '2');
			page.show('titles');
			page.show('states');
			await page.scheduler.advance(SECOND);
			const shown = [];
			page.stream = (name) => (name === 'states' ? how : 'whole');
			page.commit(remove('2'));
			await page.scheduler.advance(50);
			page.watches.titles.subscribe(() => shown.push(page.ids('titles')));
			await page.scheduler.advance(MINUTE);
			right(page, 'titles');
			assert.ok(!shown.includes('1,2'));
		}
	});
}

test('and it does not wait for an answer', async () => {
	for (const how of ['failed', 'invalid']) {
		const page = sharedLists(QUERIES, {
			latency: (which, name) =>
				which === 'frame' && name === 'states' ? 200 : which === 'wake' ? 25 : 10
		});
		page.rows = rows('1', '2');
		page.show('titles');
		page.show('states');
		await page.scheduler.advance(SECOND);
		page.commit(edit('1', { done: 'yes' }));
		await page.scheduler.advance(30);
		page.stream = (name) => (name === 'states' ? how : 'whole');
		page.commit(remove('2'));
		await page.scheduler.advance(200);
		assert.equal(page.ids('titles'), '1,2');
		await page.scheduler.advance(25);
		assert.equal(page.watches.states.get().status, 'error');
		assert.equal(page.ids('titles'), '1');
	}
});

test('an answer is taken that a stream which ends meanwhile cannot tell', async () => {
	const page = sharedLists(QUERIES, {
		latency: (which, name) =>
			which === 'frame' && name === 'titles' ? 200 : which === 'wake' ? 25 : 10
	});
	page.rows = rows('1', '2');
	page.show('titles');
	page.show('dates', false);
	page.show('states');
	await page.scheduler.advance(SECOND);
	page.stream = (name) => (name === 'states' ? 'failed' : 'whole');
	page.commit(remove('2'));
	// The list failed, so all three are asked for.
	await page.scheduler.advance(40);
	page.watches.titles.destroy();
	await page.scheduler.advance(SECOND);
	right(page, 'dates');
});

test('a list that was given back to a stream goes to the next one when that ends too', async () => {
	const page = sharedLists(QUERIES, {
		latency: (which, name) =>
			which === 'frame' ? { dates: 10, titles: 200, states: 250 }[name] : 10
	});
	page.rows = rows('1', '2');
	for (const name of ['dates', 'titles', 'states']) page.show(name);
	await page.scheduler.advance(SECOND);
	page.commit(add('3'));
	await page.scheduler.advance(30);
	page.stream = (name) => (name === 'dates' ? 'whole' : 'silent');
	page.commit(remove('3'));
	await page.scheduler.advance(300);
	assert.equal(page.ids('dates'), '1,2,3');
	page.watches.states.destroy();
	await flush();
	page.watches.titles.destroy();
	await flush();
	right(page, 'dates');
});

test('a list that a stream had only in part is whole again once that is closed', async () => {
	const page = sharedLists(QUERIES);
	page.rows = rows('1', '2');
	page.show('titles');
	page.show('states');
	await page.scheduler.advance(SECOND);
	page.stream = (name) => (name === 'states' ? 'partly' : 'whole');
	page.commit(edit('2', { state: 'new' }));
	await page.scheduler.advance(40);
	page.watches.states.destroy();
	await flush();
	// It was asked for meanwhile.
	assert.deepEqual(page.shown('titles'), { ...page.fresh('titles'), fetching: true });
});

/**
 * `titles` is live and the last one that said something of the list, and `states` and
 * `dates` are on the page, and a query of another list. Then a row goes, and `titles` is
 * closed before it says so.
 */
async function untold(shown = [['states', false], ['dates', false], ['titles', true]]) {
	const page = sharedLists({ ...QUERIES, another: { fields: ['another'], list: 'another' } });
	page.rows = rows('1', '2');
	for (const [name, live] of [['another', false], ...shown]) {
		page.show(name, live);
		await page.scheduler.advance(SECOND);
	}
	page.commit(edit('1', { title: 'new' }));
	await page.scheduler.advance(SECOND);
	page.commit(remove('2'));
	page.watches.titles.destroy();
	page.before = page.cost();
	page.more = () => page.cost().requests - page.before.requests;
	return page;
}

test('a list is asked for once, a while after the last stream of it was closed', async () => {
	const [titles, ...others] = [['titles', true], ['states', false], ['dates', false]];
	for (const order of [[titles, ...others], [...others, titles]]) {
		const page = await untold(order);
		const shown = new Set();
		page.watches.states.subscribe(({ status }) => shown.add(status));
		await page.scheduler.advance(20 * SECOND);
		assert.equal(page.more(), 0);
		await page.scheduler.advance(TEN_MINUTES);
		right(page, 'states', 'dates');
		assert.equal(page.more(), 1);
		assert.equal(page.cost().streams, page.before.streams);
		assert.deepEqual([...shown], ['ready']);
	}
});

test('but not if nothing on the page shows it, or that was answered since', async () => {
	for (const [meanwhile, more] of [
		[({ watches }) => void (watches.states.destroy(), watches.dates.destroy()), 0],
		[({ watches }) => void watches.dates.refresh(), 1],
		[(page) => void page.show('titles', true), 0]
	]) {
		const page = await untold();
		meanwhile(page);
		await page.scheduler.advance(TEN_MINUTES);
		assert.equal(page.more(), more);
	}
});

test('nor for one that was not live', async () => {
	const page = await untold([['states', false], ['titles', false]]);
	await page.scheduler.advance(TEN_MINUTES);
	assert.equal(page.more(), 0);
});

test('nor if positions say that what is shown is as late', async () => {
	const reads = () => ['todos'];
	const { titles, states } = QUERIES;
	const page = sharedLists(
		{ titles: { ...titles, reads }, states: { ...states, reads } },
		{ comparable: true }
	);
	page.rows = rows('1', '2');
	page.show('titles');
	page.show('states', false);
	await page.scheduler.advance(SECOND);
	const { requests } = page.cost();
	page.watches.titles.destroy();
	await page.scheduler.advance(TEN_MINUTES);
	assert.equal(page.cost().requests, requests);
});

test('but if they say that it is older', async () => {
	const { titles, states } = QUERIES;
	const page = sharedLists({ titles, states }, { mode: 'resumable', comparable: true });
	page.rows = rows('1', '2');
	page.show('titles');
	page.show('states', false);
	await page.scheduler.advance(SECOND);
	page.commit(remove('2'));
	await page.scheduler.advance(SECOND);
	const { requests } = page.cost();
	page.watches.titles.destroy();
	await page.scheduler.advance(TEN_MINUTES);
	assert.equal(page.cost().requests, requests + 1);
});

test('nor if another stream has it, or comes back to it', async () => {
	for (const end of [() => undefined, LOST]) {
		const page = await untold([['states', false], ['dates', true], ['titles', true]]);
		await page.scheduler.advance(30 * SECOND - 1);
		end(page, page.streams.find(({ name }) => name === 'dates'));
		await page.scheduler.advance(500);
		assert.equal(page.more(), 0);
		await page.scheduler.advance(TEN_MINUTES);
		right(page, 'states', 'dates');
		assert.equal(page.more(), end === LOST ? 1 : 0);
	}
});

test('a query that was asked for itself last and then closed has told no later change either', async () => {
	const page = sharedLists(QUERIES);
	page.rows = rows('1', '2');
	page.show('titles');
	page.show('states', false);
	await page.scheduler.advance(SECOND);
	for (const name of ['states', 'titles']) {
		void page.watches[name].refresh();
		await page.scheduler.advance(SECOND);
	}
	const { requests } = page.cost();
	page.commit(remove('2'));
	page.watches.titles.destroy();
	await page.scheduler.advance(TEN_MINUTES);
	right(page, 'states');
	assert.equal(page.cost().requests, requests + 1);
});

test('a query that the offline store asks for in its time is not asked for besides', async () => {
	const world = new World();
	const page = world.open();
	page.render('states');
	await world.advance(SECOND);
	page.render('all', { live: true });
	await world.advance(SECOND);
	page.live.next(liveFrame(world.service.answer('ada', 'all'), 1));
	world.online = false;
	page.refresh('states');
	await world.advance(SECOND);
	page.leave('all');
	await world.advance(30 * SECOND - 100);
	const { length } = page.requests;
	await world.advance(200);
	assert.equal(page.requests.length, length);
	world.online = true;
	await world.advance(TEN_MINUTES);
	assert.equal(page.shown('states').status, 'ready');
});

test('a list has the rows of the answer that was left to a stream, once that has ended', async () => {
	for (const end of [({ watches }) => watches.titles.destroy(), LOST]) {
		const page = await silent(remove('2'));
		const { requests } = page.cost();
		end(page, page.streams.at(-1));
		await flush();
		right(page, 'states');
		assert.equal(page.cost().requests, requests);
	}
});

test('also if that said the same rows once more before it ended', async () => {
	const page = sharedLists(QUERIES, { latency: (which) => (which === 'frame' ? 200 : 10) });
	page.rows = rows('1', '2');
	page.show('titles');
	page.show('states', false);
	await page.scheduler.advance(SECOND);
	page.commit(edit('1', { title: 'new' }));
	await page.scheduler.advance(50);
	page.commit(remove('2'));
	void page.watches.states.refresh();
	await page.scheduler.advance(165);
	assert.deepEqual(page.shown('titles').rows, [{ id: '1', title: 'new' }, { id: '2', title: 'title of 2' }]);
	page.watches.titles.destroy();
	await flush();
	right(page, 'states');
});

test('but not what a stream said that ended before', async () => {
	const page = sharedLists(QUERIES, {
		latency: (which, name) => (which === 'frame' && name === 'states' ? 200 : 10)
	});
	page.rows = rows('1', '2');
	page.show('titles');
	page.show('states');
	page.show('dates', false);
	await page.scheduler.advance(SECOND);
	page.commit(remove('2'));
	await page.scheduler.advance(50);
	page.watches.states.destroy();
	await flush();
	page.watches.titles.destroy();
	await flush();
	right(page, 'dates');
});

test('and the answer is still the one, if another stream ended meanwhile', async () => {
	const page = sharedLists(QUERIES);
	page.rows = rows('1', '2');
	page.show('titles');
	page.show('dates');
	const other = page.show('states', false);
	await page.scheduler.advance(SECOND);
	page.stream = (name) => (name === 'titles' ? 'silent' : 'whole');
	page.commit(add('3'));
	await page.scheduler.advance(100);
	page.stream = () => 'silent';
	page.commit(remove('1'));
	void other.refresh();
	await page.scheduler.advance(100);
	page.watches.dates.destroy();
	await flush();
	page.watches.titles.destroy();
	await flush();
	right(page, 'states');
});

test('unless the list was written since, of which positions say that it is later', async () => {
	const reads = () => ['todos'];
	const page = sharedLists(
		{
			titles: { ...QUERIES.titles, reads },
			states: { ...QUERIES.states, reads },
			dates: QUERIES.dates
		},
		{ comparable: true }
	);
	page.rows = rows('1', '2');
	page.show('titles');
	page.show('dates', false);
	page.show('states', false);
	await page.scheduler.advance(SECOND);
	page.stream = () => 'silent';
	page.commit(add('3'));
	void page.watches.dates.refresh();
	await page.scheduler.advance(100);
	page.commit(remove('1'));
	void page.watches.states.refresh();
	await page.scheduler.advance(100);
	page.watches.titles.destroy();
	await flush();
	right(page, 'states');
});

test('nor is a list given back to a stream of which positions say that it is behind', async () => {
	const reads = () => ['todos'];
	const page = sharedLists(
		{ titles: { ...QUERIES.titles, reads }, states: { ...QUERIES.states, reads } },
		{
			comparable: true,
			latency: (which, name) => (which === 'frame' && name === 'titles' ? 200 : 10)
		}
	);
	page.rows = rows('1', '2');
	page.show('titles');
	page.show('states');
	await page.scheduler.advance(SECOND);
	page.commit(remove('2'));
	await page.scheduler.advance(50);
	assert.equal(page.ids('titles'), '1');
	page.watches.states.destroy();
	await flush();
	assert.equal(page.ids('titles'), '1');
});

test('nor with a row that is gone for good, and the list knows how many it has', async () => {
	const page = sharedLists(
		{ titles: { ...QUERIES.titles, limit: 9 }, states: { ...QUERIES.states, limit: 9 } },
		{ latency: (which, name) => (which === 'frame' && name === 'titles' ? 200 : 10) }
	);
	page.rows = rows('1', '2');
	page.show('titles');
	page.show('states');
	await page.scheduler.advance(SECOND);
	page.gone = [{ id: '2', revision: 2 }];
	page.commit(remove('2'));
	await page.scheduler.advance(50);
	page.watches.states.destroy();
	await flush();
	right(page, 'titles');
	const [{ records, metadata }] = page.replica.dehydrate().payload.cache.indexes;
	assert.equal(records.length, 1);
	assert.equal(metadata.coverage.returned, 1);
});

test('what was asked for before a stream ended is shown, whenever the answer comes', async () => {
	for (const reads of [undefined, () => ['todos']]) {
		for (const asked of [25, 12, 0]) {
			const page = sharedLists(
				{ titles: { ...QUERIES.titles, reads }, states: { ...QUERIES.states, reads } },
				{ latency: (which, name) => (which === 'frame' && name === 'states' ? 200 : 15) }
			);
			page.rows = rows('1', '2');
			page.show('titles', false);
			page.show('states');
			await page.scheduler.advance(SECOND);
			page.commit(add('3'));
			void page.watches.titles.refresh();
			await page.scheduler.advance(50);
			page.commit(remove('1'));
			await page.scheduler.advance(50);
			void page.watches.titles.refresh();
			await page.scheduler.advance(asked);
			page.watches.states.destroy();
			await flush();
			assert.equal(page.ids('titles'), '1,2,3');
			await page.scheduler.advance(50);
			right(page, 'titles');
		}
	}
});

test('also if two end, one before the answer and one after it', async () => {
	const { titles } = QUERIES;
	const page = sharedLists(
		{ titles, states: titles, dates: titles },
		{
			latency: (which, name) =>
				({ 'frame states': 60, 'back dates': 60, 'wake states': 25 })[`${which} ${name}`] ?? 10
		}
	);
	page.rows = rows('1', '2');
	page.show('titles');
	page.show('states');
	page.show('dates', false);
	await page.scheduler.advance(SECOND);
	page.stream = (name) => (name === 'titles' ? 'silent' : 'whole');
	page.commit(add('3'));
	await page.scheduler.advance(40);
	page.commit(remove('1'));
	void page.watches.dates.refresh();
	await page.scheduler.advance(50);
	// A frame from before the answer, which has come after the request.
	assert.equal(page.ids('dates'), '1,2,3');
	page.watches.states.destroy();
	await flush();
	assert.equal(page.ids('dates'), '1,2');
	await page.scheduler.advance(50);
	page.watches.titles.destroy();
	await flush();
	right(page, 'dates');
});

test('but not an answer that was asked for before the one that was left to it', async () => {
	const page = sharedLists(QUERIES, {
		latency: (which, name) => (which === 'back' && name === 'dates' ? 200 : 10)
	});
	page.rows = rows('1', '2');
	page.show('titles');
	page.show('states', false);
	page.show('dates', false);
	await page.scheduler.advance(SECOND);
	page.stream = () => 'silent';
	void page.watches.dates.refresh();
	await page.scheduler.advance(50);
	page.commit(remove('2'));
	void page.watches.states.refresh();
	await page.scheduler.advance(50);
	page.watches.titles.destroy();
	await flush();
	right(page, 'states');
	await page.scheduler.advance(SECOND);
	right(page, 'states', 'dates');
});

test('a list that is stale stays so when a stream of it ends', async () => {
	const page = sharedLists(QUERIES);
	page.rows = rows('1', '2');
	page.show('titles');
	page.show('states');
	await page.scheduler.advance(SECOND);
	page.replica.markIndexStale({ field: 'todos', arguments: { list: 'all' } }, 'by hand');
	page.watches.states.destroy();
	await flush();
	assert.equal(page.watches.titles.get().status, 'stale');
	await page.scheduler.advance(MINUTE);
	right(page, 'titles');
});

test('a stream that says what an ended one said goes on', async () => {
	const page = sharedLists(QUERIES);
	page.rows = rows('1', '2');
	page.show('titles');
	page.show('states');
	await page.scheduler.advance(SECOND);
	page.watches.states.destroy();
	await page.scheduler.advance(MINUTE);
	assert.equal(page.cost().streams, 2);
});

test('and if none was left, the next answer writes it', async () => {
	const page = sharedLists(QUERIES);
	page.rows = rows('1', '2');
	page.show('titles');
	const other = page.show('states', false);
	await page.scheduler.advance(SECOND);
	page.stream = () => 'silent';
	page.commit(remove('2'));
	page.watches.titles.destroy();
	await flush();
	assert.equal(page.ids('states'), '1,2');
	void other.refresh();
	await page.scheduler.advance(SECOND);
	right(page, 'states');
});

test('but not for the next user', async () => {
	for (const page of [await silent(remove('2')), await behind()]) {
		const shown = [];
		for (const watch of Object.values(page.watches)) {
			watch.subscribe(({ data }) => shown.push(data));
		}
		page.http = () => 'failed';
		page.stream = () => 'silent';
		shown.length = 0;
		page.replica.invalidateAuthorization();
		await flush();
		for (const watch of Object.values(page.watches)) shown.push(watch.get().data);
		assert.deepEqual(shown, shown.map(() => ({})));
		await page.scheduler.advance(SECOND);
		assert.ok(!JSON.stringify(page.replica.dehydrate()).includes('TodoView:['));
	}
});

test('also if the page of that one is there at once, with lists of the same revisions', async () => {
	const page = await silent(remove('2'));
	const next = structuredClone(page.replica.dehydrate());
	next.scope = { ...next.scope, authorizationGeneration: 'auth-2', cacheScope: 'cache:b' };
	page.replica.invalidateAuthorization();
	assert.equal(page.replica.hydrate(next, next.scope), true);
	await flush();
	assert.equal(page.ids('titles'), '1,2');
});

test('streams that are lost together put no rows back of each other', async () => {
	const page = sharedLists(QUERIES, {
		latency: (which, name) => (which === 'frame' && name === 'titles' ? 200 : 10)
	});
	page.rows = rows('1', '2');
	page.show('titles');
	page.show('states');
	await page.scheduler.advance(SECOND);
	page.commit(remove('2'));
	await page.scheduler.advance(50);
	right(page, 'titles', 'states');
	const shown = [];
	page.watches.titles.subscribe(() => shown.push(page.ids('titles')));
	// The one that says what there is first, as the socket of both closes.
	for (const stream of [...page.streams].reverse()) LOST(page, stream);
	await page.scheduler.advance(TEN_MINUTES);
	right(page, 'titles', 'states');
	assert.deepEqual([...new Set(shown)], ['1']);
	assert.equal(page.cost().streams, 4);
});

test('nor what an ended stream said last, if the page is authorized again', async () => {
	// The frames of `states` are slow: that it has row 4 too it says too late.
	const page = sharedLists(
		{ titles: { ...QUERIES.titles, reads: () => ['todos'] }, states: QUERIES.states },
		{
			latency: (which, name) =>
				which === 'frame' && name === 'states' ? 200 : which === 'wake' ? 25 : 10
		}
	);
	page.rows = rows('1', '2');
	page.show('titles');
	await page.scheduler.advance(SECOND);
	page.show('states');
	await page.scheduler.advance(SECOND);
	const state = page.replica.dehydrate();
	page.commit(add('3'));
	await page.scheduler.advance(80);
	page.commit(add('4'));
	await page.scheduler.advance(180);
	page.watches.states.destroy();
	await page.scheduler.advance(30);
	assert.equal(page.replica.reauthorize(state, state.scope), true);
	await page.scheduler.advance(TEN_MINUTES);
	right(page, 'titles');
});

test('nor if the other one is closed soon after it, and a query that is not live is left', async () => {
	const page = sharedLists(QUERIES, {
		latency: (which, name) =>
			which === 'frame' && name === 'states' ? 200 : which === 'wake' ? 25 : 10
	});
	page.rows = rows('1', '2');
	page.show('titles');
	await page.scheduler.advance(SECOND);
	page.show('states');
	page.show('dates', false);
	await page.scheduler.advance(SECOND);
	page.commit(add('3'));
	await page.scheduler.advance(80);
	page.commit(add('4'));
	await page.scheduler.advance(180);
	page.watches.states.destroy();
	await page.scheduler.advance(30);
	page.watches.titles.destroy();
	await flush();
	right(page, 'dates');
	await page.scheduler.advance(TEN_MINUTES);
	right(page, 'dates');
});

test('two streams that agree again go on, also if positions order them', async () => {
	// The first frame of `second` is from before what `first` says then.
	const same = { ...QUERIES.titles, sql: 'titles' };
	const page = sharedLists(
		{ first: same, second: same },
		{
			mode: 'resumable',
			latency: (which, name) => (which === 'frame' && name === 'second' ? 150 : 10)
		}
	);
	page.rows = rows('1', '2');
	page.show('first');
	await page.scheduler.advance(SECOND);
	page.show('second');
	await page.scheduler.advance(50);
	page.commit(add('3'));
	await page.scheduler.advance(MINUTE);
	right(page, 'first', 'second');
	assert.deepEqual(page.cost(), { requests: 1, streams: 2 });
});

test('an older frame of the same SQL stays older, whoever has written the list since', async () => {
	const same = { ...QUERIES.titles, sql: 'titles' };
	const page = sharedLists(
		{ slow: same, quick: same, dates: QUERIES.dates },
		{
			mode: 'resumable',
			latency: (which, name) =>
				which === 'frame' && name === 'slow' ? 200 : which === 'wake' ? 25 : 10
		}
	);
	page.rows = rows('1', '2');
	page.show('quick');
	await page.scheduler.advance(SECOND);
	page.show('dates', false);
	page.show('slow');
	await page.scheduler.advance(SECOND);
	page.commit(add('3'));
	await page.scheduler.advance(80);
	page.commit(add('4'));
	// What `slow` says of the first arrives after `dates` has been answered, and is its last.
	await page.scheduler.advance(150);
	right(page, 'quick', 'dates');
	page.streams.find(({ name }) => name === 'slow').open = false;
	await page.scheduler.advance(TEN_MINUTES);
	right(page, 'quick', 'slow', 'dates');
});

test('and an older answer of the same SQL begins no stream anew', async () => {
	const same = { ...QUERIES.titles, sql: 'titles' };
	const page = sharedLists({ titles: same, others: same }, { mode: 'resumable' });
	page.rows = rows('1', '2');
	page.show('titles');
	await page.scheduler.advance(SECOND);
	page.commit(add('3'));
	await page.scheduler.advance(SECOND);
	page.http = () => 'behind';
	void page.show('others', false).refresh();
	await page.scheduler.advance(MINUTE);
	right(page, 'titles', 'others');
	assert.deepEqual(page.cost(), { requests: 2, streams: 1 });
});

test('an answer of the same SQL at the position of a stream is written at once', async () => {
	// No position tells whether a row is in the list.
	const same = { ...QUERIES.titles, list: 'open', sql: 'titles', reads: () => ['notes'] };
	const page = sharedLists(
		{ titles: same, others: same },
		{ ...OPEN, latency: (which) => (which === 'frame' ? 200 : 10) }
	);
	page.rows = rows('1', '2');
	page.show('titles');
	page.show('others', false);
	await page.scheduler.advance(SECOND);
	page.commit(edit('1', { done: 'yes' }));
	void page.watches.others.refresh();
	await page.scheduler.advance(50);
	right(page, 'titles', 'others');
});

test('but one at the same position may be older, and is taken back once its stream ends', async () => {
	// No position tells whether a row is in the list.
	const same = { ...QUERIES.titles, list: 'open', sql: 'titles', reads: () => ['notes'] };
	const page = sharedLists(
		{ slow: same, quick: same },
		{
			...OPEN,
			latency: (which, name) =>
				which === 'frame' && name === 'slow' ? 200 : which === 'wake' ? 25 : 10
		}
	);
	page.rows = rows('1', '2', '3');
	page.show('quick');
	page.show('slow');
	await page.scheduler.advance(SECOND);
	page.commit(edit('1', { done: 'yes' }));
	await page.scheduler.advance(80);
	page.commit(edit('2', { done: 'yes' }));
	await page.scheduler.advance(150);
	assert.equal(page.ids('quick'), '2,3');
	page.watches.slow.destroy();
	await flush();
	right(page, 'quick');
});

test('and an older frame of the same SQL begins no other stream anew', async () => {
	const same = { ...QUERIES.titles, sql: 'titles' };
	const page = sharedLists(
		{ slow: same, quick: same },
		{
			mode: 'resumable',
			latency: (which, name) => (which === 'frame' && name === 'slow' ? 200 : 10)
		}
	);
	page.rows = rows('1', '2');
	page.show('quick');
	page.show('slow');
	await page.scheduler.advance(SECOND);
	page.commit(add('3'));
	await page.scheduler.advance(80);
	page.stream = (name) => (name === 'slow' ? 'silent' : 'whole');
	page.commit(add('4'));
	await page.scheduler.advance(SECOND);
	page.stream = () => 'whole';
	await page.scheduler.advance(TEN_MINUTES);
	right(page, 'slow', 'quick');
	assert.equal(page.cost().streams, 2);
});

/** Two live queries of a list that end soon after a change, beside one that is not live. */
async function lastTwo(changes, [first, then, gap]) {
	const { titles } = QUERIES;
	const latency = { begin: 10, wake: 25, there: 10, back: 10 };
	const page = sharedLists(
		{ other: titles, quick: titles, slow: titles },
		{ latency: (which, name) => latency[which] ?? (name === 'slow' ? 200 : 10) }
	);
	page.rows = rows('1', '2');
	for (const name of ['other', 'quick', 'slow']) {
		page.show(name, name !== 'other');
		await page.scheduler.advance(SECOND);
	}
	for (const change of changes) {
		page.commit(change);
		await page.scheduler.advance(40);
	}
	await page.scheduler.advance(gap);
	first(page);
	await page.scheduler.advance(5);
	then(page);
	await flush();
	return page;
}

test('what the quicker of two streams said first stays if both end before the other one says it', async () => {
	const page = await lastTwo(
		[add('3')],
		[({ watches }) => watches.quick.destroy(), ({ watches }) => watches.slow.destroy(), 20]
	);
	right(page, 'other');
	await page.scheduler.advance(TEN_MINUTES);
	right(page, 'other');
});

test('and if the slower one said what has passed, the query that is left is asked for', async () => {
	const page = await lastTwo(
		[add('3'), remove('3')],
		[
			({ streams }) => streams.find(({ name }) => name === 'slow').observer.complete(),
			({ watches }) => watches.quick.destroy(),
			150
		]
	);
	assert.equal(page.ids('other'), '1,2,3');
	await page.scheduler.advance(TEN_MINUTES);
	right(page, 'other');
});

test('but not one that positions say is later', async () => {
	const same = { ...QUERIES.titles, sql: 'titles' };
	const page = sharedLists(
		{ slow: same, quick: same },
		{
			mode: 'resumable',
			latency: (which, name) => (which === 'frame' && name === 'slow' ? 200 : 10)
		}
	);
	page.rows = rows('1', '2');
	page.show('quick');
	page.show('slow');
	await page.scheduler.advance(SECOND);
	page.commit(add('3'));
	await page.scheduler.advance(50);
	page.watches.quick.destroy();
	await flush();
	right(page, 'slow');
});

test('but it says nothing of a list with other arguments', async () => {
	// As `todos` and `todos(where: {})`.
	const same = { ...QUERIES.titles, sql: 'titles' };
	const page = sharedLists(
		{ titles: same, open: { ...same, list: 'open' } },
		{ mode: 'resumable' }
	);
	page.rows = rows('1', '2');
	page.show('titles');
	await page.scheduler.advance(SECOND);
	page.commit(add('3'));
	await page.scheduler.advance(SECOND);
	page.http = () => 'behind';
	page.show('open', false);
	await page.scheduler.advance(SECOND);
	assert.equal(page.ids('open'), '1,2');
	assert.equal(page.shown('open').status, 'ready');
	right(page, 'titles');
});

/* An answer that says that the user is another one now. */

test('an answer for another user is read also if only the offline store asked, and it failed', async () => {
	const world = new World();
	const server = world.open({ offline: false });
	server.render('all');
	await world.settle();
	const state = server.replica.dehydrate();
	const answer = world.service.answer.bind(world.service);
	// Another tab signed in as bob, for whom the list fails.
	world.service.answer = (_, query) => {
		const { extensions } = answer('bob', query);
		extensions.distributed.snapshot.records = [];
		return { data: {}, errors: [{ message: 'the list failed', path: ['todos'] }], extensions };
	};
	const page = world.open();
	page.replica.hydrate(state, state.scope);
	page.render('all');
	assert.ok(page.shown('all').data.todos.length > 0);
	await world.advance(15 * MINUTE);
	assert.ok(page.requests.length > 0);
	assert.equal(page.shown('all').data.todos, undefined);
});

test('but not one that was asked for before the page knew of any user', async () => {
	const { replica, fetches, subscriptions } = scripted();
	const says = (user, live) =>
		wireFrame({
			rows: [{ id: `of ${user}`, title: 'title' }],
			indexesComparable: false,
			cacheScope: user,
			...(live && { operation: 'live:todos', live: { mode: 'snapshot', reset: true } })
		});
	const watch = replica.watch(Todos, {}, { live: true });
	const shown = [];
	watch.subscribe(({ data }) => shown.push(JSON.stringify(data)));
	await flush();
	// Both were sent at once, so nothing tells which of them knows better. The stream goes on.
	subscriptions[0].observer.next(says('bob', true));
	fetches[0].resolve(says('ada', false));
	await flush();
	assert.ok(JSON.stringify(watch.get().data).includes('of bob'));
	assert.ok(!shown.join().includes('of ada'));
	assert.equal(subscriptions.length, 1);
});

test('what a command was answered stays when a stream ends before its frame', async () => {
	const page = sharedLists(QUERIES, { latency: { frame: 200 } });
	page.rows = rows('1', '2');
	page.show('titles');
	page.show('states');
	await page.scheduler.advance(SECOND);
	page.commit(remove('2'));
	page.replica.revalidate(COMMAND).catch(() => undefined);
	await page.scheduler.advance(50);
	right(page, 'titles');
	page.watches.states.destroy();
	await flush();
	right(page, 'titles');
});

test('a stream that dies after a frame from before another one is found out', async () => {
	const page = await behind();
	page.streams.at(-1).open = false;
	await page.scheduler.advance(6 * SECOND);
	right(page, 'titles', 'states');
	assert.ok(page.cost().streams <= 4);
});

test('and so is one of which two frames come from before that, also with positions', async () => {
	for (const reads of [undefined, () => ['todos']]) {
		const page = sharedLists(
			// The same fields, so that neither is asked for what the other one lacks.
			{ titles: { ...QUERIES.titles, reads }, states: { ...QUERIES.titles, reads } },
			{ latency: (which, name) => (which === 'frame' && name === 'states' ? 200 : 10) }
		);
		page.rows = rows('1', '2');
		page.show('titles');
		await page.scheduler.advance(SECOND);
		page.show('states');
		await page.scheduler.advance(20);
		page.commit(add('3'));
		await page.scheduler.advance(30);
		page.commit(remove('3'));
		await page.scheduler.advance(190);
		// A frame with positions says that the row was deleted, so it does not come back.
		assert.equal(page.ids('titles'), reads ? '1,2' : '1,2,3');
		page.streams.at(-1).open = false;
		await page.scheduler.advance(6 * SECOND);
		right(page, 'titles', 'states');
		assert.ok(page.cost().streams <= 4);
	}
});

test('and if that one is closed before it could ask', async () => {
	const page = sharedLists(QUERIES, {
		latency: (which, name) =>
			which === 'frame' && name === 'titles' ? 200 : which === 'wake' ? 25 : 10
	});
	page.rows = rows('1', '2');
	page.show('titles');
	page.show('states');
	await page.scheduler.advance(SECOND);
	page.commit(add('3'));
	await page.scheduler.advance(30);
	page.stream = (name) => (name === 'titles' ? 'silent' : 'whole');
	page.commit(remove('3'));
	await page.scheduler.advance(200);
	assert.equal(page.ids('titles'), '1,2,3');
	page.watches.states.destroy();
	page.stream = () => 'whole';
	await page.scheduler.advance(6 * SECOND);
	right(page, 'titles');
	assert.equal(page.cost().streams, 3);
});

test('the silent stream that a list is given back to is asked whether it is alive', async () => {
	const page = sharedLists(QUERIES);
	page.rows = rows('1', '2');
	page.show('titles');
	page.show('states');
	await page.scheduler.advance(SECOND);
	page.streams[0].open = false;
	page.commit(add('3'));
	await page.scheduler.advance(SECOND);
	page.watches.states.destroy();
	await page.scheduler.advance(6 * SECOND);
	right(page, 'titles');
});

test('a command that asks for a list shows what it was answered, whatever the stream says', async () => {
	const page = sharedLists(QUERIES);
	page.rows = rows('1', '2');
	page.show('titles');
	page.show('states', false);
	await page.scheduler.advance(MINUTE);
	page.stream = () => 'silent';
	page.commit(remove('1'));
	const before = page.cost();
	await Promise.all([page.replica.revalidate(COMMAND), page.scheduler.advance(SECOND / 10)]);
	right(page, 'titles', 'states');
	// Of each query one request, and a stream that says nothing of it begins anew once.
	assert.deepEqual(page.cost(), { requests: before.requests + 2, streams: before.streams });
	await page.scheduler.advance(TEN_MINUTES);
	right(page, 'titles', 'states');
	assert.deepEqual(page.cost(), { requests: before.requests + 2, streams: before.streams + 1 });
});

test('a row that a command was answered with, and that is gone, does not stay', async () => {
	for (const ask of [true, false]) {
		const page = sharedLists(QUERIES);
		page.rows = rows('1', '2');
		page.show('titles');
		await page.scheduler.advance(SECOND);
		page.commit(add('3'));
		page.replica.revalidate(COMMAND).catch(() => undefined);
		await page.scheduler.advance(15);
		// Before the stream reads: to it nothing has changed.
		page.commit(remove('3'));
		await page.scheduler.advance(SECOND);
		assert.equal(page.ids('titles'), '1,2,3');
		const { streams } = page.cost();
		if (ask) void page.watches.titles.refresh();
		await page.scheduler.advance(ask ? SECOND : 6 * SECOND);
		right(page, 'titles');
		assert.equal(page.cost().streams, ask ? streams : streams + 1);
	}
});

test('nor if another live query has brought the lists in its rows meanwhile', async () => {
	const page = sharedLists(
		{ all: { fields: ['notes'] }, open: { fields: ['notes'], list: 'open' } },
		{ ...OPEN, latency: (which, name) => (which === 'back' && name === 'open' ? 100 : 10) }
	);
	page.rows = rows('1', '2');
	page.show('all');
	page.show('open');
	await page.scheduler.advance(MINUTE);
	// The stream of `open` reads when the row is gone again, so it has nothing to say.
	page.stream = (name) => (name === 'open' ? 'silent' : 'whole');
	page.commit(add('3'));
	page.replica.revalidate(COMMAND).catch(() => undefined);
	await page.scheduler.advance(15);
	page.commit(edit('3', { done: 'yes' }));
	await page.scheduler.advance(150);
	assert.equal(page.ids('open'), '1,2,3');
	page.stream = () => 'whole';
	await page.scheduler.advance(6 * SECOND);
	right(page, 'all', 'open');
});

test('commands begin no stream anew that says what they did', async () => {
	const page = sharedLists(QUERIES, { latency: { frame: 200 } });
	page.rows = rows('1', '2');
	page.show('titles');
	page.show('states');
	await page.scheduler.advance(MINUTE);
	const before = page.cost();
	for (let command = 0; command < 100; command += 1) {
		page.commit(add(`new ${command}`));
		page.replica.revalidate(COMMAND).catch(() => undefined);
		await page.scheduler.advance(command % 10 === 0 ? MINUTE : SECOND / 10);
	}
	await page.scheduler.advance(MINUTE);
	right(page, 'titles', 'states');
	const { requests, streams } = page.cost();
	assert.ok(requests - before.requests <= 200, `${requests - before.requests} requests`);
	assert.equal(streams, before.streams);
});

/** A page whose stream says nothing of a change that `states` was answered. */
async function silent(change = add('3')) {
	const page = sharedLists(QUERIES);
	page.rows = rows('1', '2');
	page.show('titles');
	const other = page.show('states', false);
	await page.scheduler.advance(SECOND);
	page.stream = () => 'silent';
	page.commit(change);
	void other.refresh();
	await page.scheduler.advance(4 * SECOND);
	assert.equal(page.ids('titles'), '1,2');
	assert.deepEqual(page.cost(), { requests: 3, streams: 1 });
	return page;
}

test('a stream that says nothing for five seconds of what an answer says is taken for lost', async () => {
	const page = await silent();
	await page.scheduler.advance(1_100);
	right(page, 'titles', 'states');
	assert.deepEqual(page.cost(), { requests: 4, streams: 2 });
	await page.scheduler.advance(TEN_MINUTES);
	assert.deepEqual(page.cost(), { requests: 4, streams: 2 });
});

test('and so is one with positions, if the answer is not older', async () => {
	// Whether a row is in the list moves `todos`, and nothing of `notes`.
	for (const reads of [['todos'], ['notes']]) {
		for (const asked of ['titles', 'others']) {
			const same = { ...QUERIES.titles, list: 'open', sql: 'titles', reads: () => reads };
			const page = sharedLists({ titles: same, others: same }, OPEN);
			page.rows = rows('1', '2', '3');
			page.show('titles');
			page.show('others', false);
			await page.scheduler.advance(SECOND);
			page.streams[0].open = false;
			page.commit(edit('1', { done: 'yes' }));
			void page.watches[asked].refresh();
			await page.scheduler.advance(MINUTE);
			page.commit(edit('2', { done: 'yes' }));
			await page.scheduler.advance(TEN_MINUTES);
			right(page, 'titles', 'others');
			assert.equal(page.cost().streams, 2);
		}
	}
});

test('also if the query that was answered had a stream before', async () => {
	const same = { ...QUERIES.titles, sql: 'titles' };
	const page = sharedLists({ titles: same, others: same }, { mode: 'resumable' });
	page.rows = rows('1', '2');
	page.show('titles');
	const live = page.show('others');
	await page.scheduler.advance(SECOND);
	page.show('others', false);
	live.destroy();
	page.commit(add('3'));
	await page.scheduler.advance(SECOND);
	page.streams.find(({ name }) => name === 'titles').open = false;
	page.commit(add('4'));
	void page.watches.others.refresh();
	await page.scheduler.advance(MINUTE);
	page.commit(add('5'));
	await page.scheduler.advance(TEN_MINUTES);
	right(page, 'titles', 'others');
	assert.equal(page.cost().streams, 3);
});

test('but not if it has said so meanwhile', async () => {
	const page = await silent();
	page.stream = () => 'whole';
	page.commit(edit('1', { title: 'new' }));
	await page.scheduler.advance(TEN_MINUTES);
	right(page, 'titles', 'states');
	assert.deepEqual(page.cost(), { requests: 3, streams: 1 });
});

test('nor while it says something, and once if it says the same as before after that', async () => {
	const page = sharedLists(NEVER);
	page.rows = rows('1', '2', '3');
	page.show('titles');
	page.show('states', false);
	for (let at = 1; at <= 10; at += 1) {
		await page.scheduler.advance(3 * SECOND);
		page.commit(edit('3', { title: `title ${at}` }));
	}
	assert.equal(page.streams.length, 1);
	await page.scheduler.advance(6 * SECOND);
	assert.equal(page.streams.length, 2);
	void page.watches.states.refresh();
	await page.scheduler.advance(MINUTE);
	assert.equal(page.streams.length, 2);
});

test('nor if the page no longer shows its query', async () => {
	const page = await silent();
	page.watches.titles.destroy();
	await page.scheduler.advance(MINUTE);
	assert.deepEqual(page.cost(), { requests: 3, streams: 1 });
});

test('nor if the service has ended it for good', async () => {
	for (const end of [
		(observer) => observer.error(new GraphqlWsError('FORBIDDEN', false)),
		(observer) => observer.complete()
	]) {
		// A row that is new it would ask for, and then begin the stream anew as well.
		const page = await silent(remove('2'));
		end(page.streams.at(-1).observer);
		await page.scheduler.advance(MINUTE);
		right(page, 'states');
		assert.equal(page.ids('titles'), '1');
		assert.equal(page.streams.length, 1);
	}
});

test('nor a second time if it is lost meanwhile', async () => {
	const page = await silent();
	page.stream = () => 'whole';
	page.streams.at(-1).observer.error(new GraphqlWsError('the socket is lost', true));
	await page.scheduler.advance(MINUTE);
	right(page, 'titles', 'states');
	assert.equal(page.streams.length, 2);
});

test('nor if an answer after that says what it has', async () => {
	const page = sharedLists(QUERIES);
	page.rows = rows('1', '2');
	page.show('titles');
	const other = page.show('states', false);
	await page.scheduler.advance(SECOND);
	void other.refresh();
	page.commit(add('3'));
	await page.scheduler.advance(15);
	// Before the stream reads: to it nothing has changed.
	page.commit(remove('3'));
	await page.scheduler.advance(SECOND);
	void other.refresh();
	await page.scheduler.advance(MINUTE);
	right(page, 'titles', 'states');
	assert.deepEqual(page.cost(), { requests: 4, streams: 1 });
});

test('nor for an answer from before what it says', async () => {
	const page = sharedLists(QUERIES, { latency: { back: 100 } });
	page.rows = rows('1', '2');
	page.show('titles');
	const other = page.show('states', false);
	await page.scheduler.advance(SECOND);
	void other.refresh();
	await page.scheduler.advance(20);
	page.commit(remove('2'));
	await page.scheduler.advance(MINUTE);
	right(page, 'titles', 'states');
	assert.deepEqual(page.cost(), { requests: 3, streams: 1 });
});

test('but again for other rows', async () => {
	const page = await silent();
	page.stream = () => 'whole';
	await page.scheduler.advance(2 * SECOND);
	page.stream = () => 'silent';
	page.commit(add('4'));
	void page.watches.states.refresh();
	await page.scheduler.advance(6 * SECOND);
	right(page, 'titles', 'states');
	assert.equal(page.streams.length, 3);
});

test('and again for the same rows, if the two agreed in the meantime', async () => {
	const page = await silent();
	page.stream = () => 'whole';
	await page.scheduler.advance(MINUTE);
	right(page, 'titles', 'states');
	page.commit(remove('3'));
	await page.scheduler.advance(MINUTE);
	const { streams } = page.cost();
	page.streams.at(-1).open = false;
	page.commit(add('3'));
	void page.watches.states.refresh();
	await page.scheduler.advance(MINUTE);
	right(page, 'titles', 'states');
	assert.equal(page.cost().streams, streams + 1);
});

test('and for what the stream says since, of the same answer', async () => {
	const page = sharedLists(NEVER);
	page.rows = rows('1', '3');
	page.show('titles');
	await page.scheduler.advance(SECOND);
	page.show('states', false);
	await page.scheduler.advance(MINUTE);
	assert.equal(page.streams.length, 2);
	// `states` is answered as before, and the stream says something else.
	page.commit(add('2'));
	await page.scheduler.advance(SECOND);
	void page.watches.states.refresh();
	await page.scheduler.advance(MINUTE);
	assert.equal(page.streams.length, 3);
	void page.watches.states.refresh();
	await page.scheduler.advance(MINUTE);
	assert.equal(page.streams.length, 3);
});

test('a page may end while it waits for that', async () => {
	const page = sharedLists(QUERIES);
	page.rows = rows('1', '2');
	page.show('titles');
	const other = page.show('states', false);
	await page.scheduler.advance(SECOND);
	page.stream = () => 'silent';
	page.commit(add('3'));
	const waits = [];
	const start = page.scheduler.setTimeout.bind(page.scheduler);
	page.scheduler.setTimeout = (run, wait) => {
		const timer = Object.assign(Object(start(run, wait)), { unref: () => (timer.free = true) });
		if (wait === 5 * SECOND) waits.push(timer);
		return timer;
	};
	void other.refresh();
	await page.scheduler.advance(SECOND);
	assert.deepEqual(waits.map(({ free }) => free), [true]);
});

test('and it waits with one timer, if it has to', async () => {
	const page = await silent();
	const timers = page.scheduler.waiting;
	void page.watches.states.refresh();
	await page.scheduler.advance(100);
	assert.equal(page.scheduler.waiting, timers);
	await page.scheduler.advance(2 * SECOND);
	void page.watches.states.refresh();
	await page.scheduler.advance(100);
	assert.equal(page.scheduler.waiting, timers - 1, 'the new stream has said nothing yet');
});

test('and no longer if the two agree', async () => {
	const page = await silent();
	const timers = page.scheduler.waiting;
	page.stream = () => 'whole';
	for (let change = 0; change < 10; change += 1) {
		page.commit(edit('1', { title: `new ${change}` }));
		await page.scheduler.advance(SECOND);
	}
	right(page, 'titles', 'states');
	assert.equal(page.scheduler.waiting, timers - 1);
});

test('and for another answer, if the two did not agree before', async () => {
	const page = sharedLists({
		titles: { ...QUERIES.titles, members: ({ id }) => id !== '3' },
		states: QUERIES.states
	});
	page.rows = rows('1', '2', '3');
	page.show('titles');
	await page.scheduler.advance(SECOND);
	page.show('states', false);
	await page.scheduler.advance(MINUTE);
	assert.equal(page.streams.length, 2);
	page.streams.at(-1).open = false;
	page.commit(remove('2'));
	void page.watches.states.refresh();
	await page.scheduler.advance(MINUTE);
	assert.equal(page.ids('titles'), '1');
	// Once for the answer, and once for what the new stream says of it.
	assert.equal(page.streams.length, 4);
});

test('and for the same one, if its query was closed before it could be asked again', async () => {
	const page = await silent();
	page.watches.states.destroy();
	page.stream = () => 'whole';
	page.commit(remove('3'));
	page.streams.at(-1).open = false;
	await page.scheduler.advance(MINUTE);
	assert.equal(page.streams.length, 2);
	page.streams.at(-1).open = false;
	page.commit(add('3'));
	void page.show('states', false).refresh();
	await page.scheduler.advance(MINUTE);
	right(page, 'titles', 'states');
	assert.equal(page.streams.length, 3);
});

test('a command begins no stream anew that waits to begin again, and one with positions once', async () => {
	// With positions it is the later answer that has the stream begin after it.
	for (const [mode, streams] of Object.entries({ resumable: 2, snapshot: 1 })) {
		// The answer comes first: a stream that began with the request would begin twice.
		const page = sharedLists(QUERIES, { mode, latency: { frame: 30 } });
		page.rows = rows('1', '2');
		page.show('titles');
		await page.scheduler.advance(SECOND);
		if (mode === 'snapshot') {
			page.streams[0].open = false;
			page.streams[0].observer.error(new GraphqlWsError('the socket is lost', true));
		}
		page.commit(edit('1', { title: 'new' }));
		await Promise.all([page.replica.revalidate(COMMAND), page.scheduler.advance(80)]);
		right(page, 'titles');
		assert.equal(page.streams.length, streams, mode);
	}
});

test('a live query is asked for again if a frame that failed in part came before its answer', async () => {
	const page = sharedLists(QUERIES, { latency: { back: 100 } });
	page.rows = rows('1', '2');
	page.stream = () => 'partly';
	page.show('titles');
	await page.scheduler.advance(MINUTE);
	right(page, 'titles');
	assert.deepEqual(page.cost(), { requests: 2, streams: 1 });
});

test('an answer that fails leaves the live query beside it as it is', async () => {
	for (const how of ['partly', 'failed']) {
		const page = sharedLists(QUERIES);
		page.rows = rows('1', '2');
		const live = page.show('titles');
		const other = page.show('states', false);
		await page.scheduler.advance(SECOND);
		const shown = [];
		live.subscribe(({ status, stale, complete }) => shown.push({ status, stale, complete }));
		shown.length = 0;
		page.http = () => how;
		void other.refresh();
		await page.scheduler.advance(MINUTE);
		right(page, 'titles');
		assert.deepEqual(shown, [], how);
		assert.equal(page.requests.filter((name) => name === 'titles').length, 1, how);
		assert.equal(page.cost().streams, 1);
		assert.deepEqual(other.get().errors.map(({ message }) => message), ['it failed']);
	}
});

test('a live query shows what changed after a frame that failed in part, once another writes the list', async () => {
	const page = sharedLists(QUERIES);
	page.rows = rows('1', '2');
	page.show('titles');
	await page.scheduler.advance(SECOND);
	const other = page.show('states', false);
	await page.scheduler.advance(SECOND);
	// It has the rows of the list, and no title of row 1.
	page.stream = () => 'partly';
	page.commit(edit('1', { title: 'new' }));
	await page.scheduler.advance(SECOND);
	page.stream = () => 'whole';
	void other.refresh();
	await page.scheduler.advance(SECOND);
	right(page, 'titles', 'states');
});

test('a live query shows a new row after another one that brought the list was closed', async () => {
	const page = sharedLists(QUERIES);
	page.rows = rows('1', '2');
	page.show('titles');
	page.show('states');
	await page.scheduler.advance(SECOND);
	page.commit(add('3'));
	await page.scheduler.advance(SECOND);
	page.watches.titles.destroy();
	page.commit(add('4'));
	// Long before what `titles` left is collected.
	await page.scheduler.advance(SECOND);
	right(page, 'states');
});

/* A query that is asked for because of what others wrote. */

test('a query gets the lists in the rows that a live one brings', async () => {
	const page = sharedLists({ titles: QUERIES.titles, notes: { fields: ['notes'] } });
	page.rows = rows('1', '2');
	page.show('titles');
	page.show('notes', false);
	await page.scheduler.advance(SECOND);
	for (const id of ['3', '4']) {
		page.commit(add(id));
		await page.scheduler.advance(SECOND);
		right(page, 'titles', 'notes');
	}
});

test('a live query with more than one list is right again, whatever becomes of one of them', async () => {
	const shapes = { ...QUERIES, notes: { fields: ['notes'] } };
	const beside = Object.keys(shapes).flatMap((one) => [
		[one],
		...Object.keys(shapes).map((two) => [one, two])
	]);
	for (const live of [{ fields: ['notes', 'title'] }, { fields: ['title'], and: 'open' }]) {
		for (const names of [[], ...beside]) {
			const others = names.map((name, at) => [`${name} ${at}`, shapes[name]]);
			const each = (what) => others.map(([name]) => [what, name]);
			for (const [what, whose] of [
				['partly'], ['failed'], ['stale'], ...each('closed'), ...each('silent')
			]) {
				const page = sharedLists({ ...Object.fromEntries(others), live }, OPEN);
				page.rows = rows('1', '2');
				for (const [name] of others) {
					page.show(name, false);
					await page.scheduler.advance(SECOND);
				}
				page.show('live');
				await page.scheduler.advance(SECOND);
				page.requests.length = 0;
				if (what === 'stale') {
					page.replica.markIndexStale({ field: 'todos', arguments: { list: 'all' } }, 'by hand');
				} else {
					if (what !== 'closed') page.stream = () => what;
					page.commit(add('3'));
					if (what === 'silent') void page.watches[whose].refresh();
					await page.scheduler.advance(SECOND / 10);
				}
				if (what === 'closed') page.watches[whose].destroy();
				else if (what !== 'silent') page.stream = () => 'whole';
				await page.scheduler.advance(MINUTE);
				const [shown, fresh] = [page.shown('live'), page.fresh('live')];
				// Nobody has told it of its other list, if it lacked nothing to ask for.
				if (what === 'silent' && !page.requests.includes('live')) fresh.others = shown.others;
				assert.deepEqual(
					shown,
					fresh,
					`${live.fields} ${live.and ?? ''} beside ${names}: ${what} ${whose ?? ''}`
				);
			}
		}
	}
});

test('a live query that a frame without one of its lists ended does not ask without end', async () => {
	const page = sharedLists({ notes: { fields: ['notes'] } });
	page.rows = rows('1', '2');
	page.show('notes');
	await page.scheduler.advance(SECOND);
	page.stream = () => 'partly';
	page.commit(add('3'));
	await page.scheduler.advance(TEN_MINUTES);
	assert.deepEqual(page.cost(), { requests: 2, streams: 1 });
});

test('a list that is gone is not left to the stream that had it', async () => {
	const page = sharedLists(QUERIES);
	page.rows = rows('1', '2');
	page.show('titles');
	for (const name of ['dates', 'states']) {
		await page.scheduler.advance(SECOND);
		page.show(name, false);
	}
	await page.scheduler.advance(SECOND);
	page.stream = () => 'silent';
	page.http = (name) => (name === 'titles' ? 'failed' : 'whole');
	// The list goes with the query that wrote it last, 30 seconds after that one.
	page.watches.states.destroy();
	await page.scheduler.advance(MINUTE);
	right(page, 'dates');
});

test('an answer that fails takes no rows away that a stream brings, and is asked for once', async () => {
	const page = sharedLists(
		{ titles: { ...QUERIES.titles, and: 'open' }, states: QUERIES.states },
		// The answer comes before the next frame.
		{ ...OPEN, latency: { frame: 200 } }
	);
	page.rows = rows('1', '2');
	const live = page.show('titles');
	page.show('states', false);
	await page.scheduler.advance(SECOND);
	const shown = new Set();
	live.subscribe(({ data }) => shown.add(data.todos?.length));
	page.http = (name) => (name === 'titles' ? 'failed' : 'whole');
	page.commit(add('3'));
	void live.refresh();
	await page.scheduler.advance(MINUTE);
	assert.deepEqual([...shown], [2, 3]);
	right(page, 'titles', 'states');
	assert.equal(page.cost().requests, 4, 'two first ones, the refresh, and `done` of row 3');
});

test('a query that always fails in part does not ask without end for another one of its list', async () => {
	// Until a stream says something, and for queries that have none.
	for (const live of [true, false]) {
		const page = sharedLists(QUERIES);
		page.rows = rows('1', '2');
		page.stream = () => 'silent';
		page.http = (name) => (name === 'states' ? 'partly' : 'whole');
		page.show('titles', live);
		page.show('states', live);
		await page.scheduler.advance(MINUTE);
		right(page, 'titles');
		assert.equal(page.requests.length, 2);
		// A new row in its answer is shown in both.
		page.commit(add('3'));
		void page.watches.states.refresh();
		await page.scheduler.advance(TEN_MINUTES);
		right(page, 'titles');
		assert.equal(page.ids('states'), '2,3', 'of row 1 it has no `done`');
		// The refresh, and for the new row each query once.
		assert.equal(page.requests.length, 5);
	}
});

for (const [mode, reads] of Object.entries({ snapshot: undefined, resumable: () => ['todos'] })) {
	test(`a live query does not ask without end if each frame fails, in ${mode} mode`, async () => {
		for (const how of ['partly', 'failed', 'invalid']) {
			for (const beside of [undefined, false, true]) {
				const page = sharedLists({
					titles: { ...QUERIES.titles, reads },
					states: { ...QUERIES.states, reads }
				});
				page.rows = rows('1', '2');
				if (beside !== undefined) page.show('states', beside);
				page.stream = (name) => (name === 'titles' ? how : 'whole');
				page.show('titles');
				await page.scheduler.advance(SECOND);
				page.commit(remove('2'));
				await page.scheduler.advance(TEN_MINUTES);
				const what = `${how}, ${beside}`;
				const { requests, streams } = page.cost();
				assert.ok(requests <= 7 && streams <= 3, `${what}: ${requests} and ${streams}`);
				// A frame that says the same as the last one is not sent, and of an invalid
				// one the page has the error and the rows from before.
				if (mode === 'snapshot' && how !== 'partly') {
					void page.watches.titles.refresh();
					await page.scheduler.advance(SECOND);
				}
				assert.deepEqual(page.shown('titles').rows, page.fresh('titles').rows, what);
				assert.notEqual(page.shown('titles').status, 'loading', what);
				if (beside) right(page, 'states');
			}
		}
	});
}

/* An answer that failed, of a live query whose stream is healthy. */

const ASKS = {
	refresh: (page) => void page.watches.titles.refresh(),
	command: (page) => void page.replica.revalidate(COMMAND).catch(() => undefined)
};

// With positions an answer takes the list over, so that the other query may ask for it too.
for (const [mode, most] of Object.entries({ snapshot: 60, resumable: 120 })) {
	test(`a live query is ready again after an answer that failed, in ${mode} mode`, async () => {
		for (const how of ['partly', 'failed', 'unread']) {
			for (const [when, ask] of Object.entries(ASKS)) {
				for (const beside of [undefined, false, true]) {
					const page = sharedLists(QUERIES, { mode });
					page.rows = rows('1', '2');
					page.show('titles');
					await page.scheduler.advance(SECOND);
					if (beside !== undefined) page.show('states', beside);
					await page.scheduler.advance(SECOND);
					const { streams } = page.cost();
					page.http = (name) => (name === 'titles' ? how : 'whole');
					ask(page);
					await page.scheduler.advance(SECOND);
					const what = `${how} after a ${when}, ${beside}`;
					assert.deepEqual(page.shown('titles'), page.fresh('titles'), what);
					assert.ok(page.cost().streams <= streams + 1, what);
				}
			}
		}
	});

	test(`and a stream begins anew only for each of them, in ${mode} mode`, async () => {
		for (const how of ['partly', 'failed', 'unread']) {
			for (const says of ['whole', 'partly', 'failed']) {
				const page = sharedLists(QUERIES, { mode });
				page.rows = rows('1', '2');
				page.http = () => how;
				page.stream = () => says;
				page.show('titles');
				page.show('states');
				await page.scheduler.advance(TEN_MINUTES);
				const before = page.cost();
				for (let times = 0; times < 60; times += 1) {
					void page.watches.titles.refresh();
					await page.scheduler.advance(SECOND);
				}
				await page.scheduler.advance(TEN_MINUTES);
				const { requests, streams } = page.cost();
				const what = `${how}, ${says}: ${requests - before.requests} and ${streams - before.streams}`;
				assert.ok(requests - before.requests <= most, what);
				// One that fails too has nothing to say that is better.
				assert.ok(streams - before.streams <= (says === 'whole' ? most : 0), what);
				if (says === 'whole') right(page, 'titles', 'states');
			}
		}
	});
}

test('nor for one that fails as the last frame of the stream did', async () => {
	for (const how of ['partly', 'failed']) {
		const page = sharedLists(QUERIES);
		page.rows = rows('1', '2');
		page.show('titles');
		await page.scheduler.advance(SECOND);
		page.http = () => how;
		page.stream = () => how;
		page.commit(add('3'));
		await page.scheduler.advance(TEN_MINUTES);
		assert.deepEqual(page.cost(), { requests: 2, streams: 1 }, how);
	}
});

test('but none that the service has ended, and none that waits to begin again before its time', async () => {
	for (const mode of ['snapshot', 'resumable']) {
		for (const how of ['partly', 'failed', 'unread']) {
			for (const end of ['the service completes it', 'it is lost']) {
				const page = sharedLists(QUERIES, { mode, most: 500 });
				page.rows = rows('1', '2');
				page.show('titles');
				await page.scheduler.advance(SECOND);
				page.http = () => how;
				ENDS[end](page, page.streams[0]);
				void page.watches.titles.refresh();
				await page.scheduler.advance(30);
				assert.deepEqual(page.cost(), { requests: 2, streams: 1 }, `${mode}, ${how}: ${end}`);
			}
		}
	}
});

test('an answer with positions leaves the list to its own stream, if that has none', async () => {
	const page = sharedLists({
		titles: { ...QUERIES.titles, reads: (live) => (live ? undefined : ['todos']) }
	});
	page.rows = rows('1', '2');
	page.show('titles');
	await page.scheduler.advance(SECOND);
	page.commit(add('3'));
	void page.watches.titles.refresh();
	// It is gone again when the stream reads.
	await page.scheduler.advance(15);
	page.commit(remove('3'));
	await page.scheduler.advance(SECOND);
	assert.equal(page.ids('titles'), '1,2');
});

test('an answer at the position of a stream does not begin it anew', async () => {
	const page = sharedLists(QUERIES, { mode: 'resumable' });
	page.rows = rows('1', '2');
	const live = page.show('titles');
	await page.scheduler.advance(SECOND);
	void live.refresh();
	await page.scheduler.advance(SECOND);
	assert.deepEqual(page.cost(), { requests: 2, streams: 1 });
	page.commit(add('3'));
	await page.scheduler.advance(SECOND);
	right(page, 'titles');
	assert.deepEqual(page.cost(), { requests: 2, streams: 1 });
});

test('such an answer may have other rows, of a table that no position tells of', async () => {
	const page = sharedLists({ titles: { ...QUERIES.titles, reads: () => ['todos'] } });
	page.rows = rows('1', '2');
	page.show('titles');
	await page.scheduler.advance(SECOND);
	for (const ids of [['1', '2'], ['1', '2', '3']]) {
		page.rows = rows(...ids);
		void page.watches.titles.refresh();
		await page.scheduler.advance(SECOND);
		right(page, 'titles');
	}
});

test('and so may one at the position of the last, with what another query has written since', async () => {
	const reads = () => ['todos'];
	const page = sharedLists({
		titles: { ...QUERIES.titles, reads },
		states: { ...QUERIES.states, reads }
	});
	page.rows = rows('1', '2');
	page.show('titles', false);
	page.show('states', false);
	await page.scheduler.advance(SECOND);
	for (const [name, ...ids] of [['states', '1', '2', '3'], ['titles', '1', '2']]) {
		page.rows = rows(...ids);
		void page.watches[name].refresh();
		await page.scheduler.advance(SECOND);
		right(page, 'titles', 'states');
	}
});

test('and a row with a list may have changed since, which moves no position either', async () => {
	const page = sharedLists({ notes: { fields: ['date', 'notes'], reads: () => ['notes'] } });
	page.rows = rows('1', '2');
	page.show('notes', false);
	await page.scheduler.advance(SECOND);
	page.commit(edit('1'));
	void page.watches.notes.refresh();
	await page.scheduler.advance(SECOND);
	right(page, 'notes');
});

test('a row that a command made stays, if it is in an answer that is left to a stream', async () => {
	const { replica, subscriptions } = scripted();
	const live = replica.watch(Ascending, {}, { live: true });
	live.subscribe(() => undefined);
	await flush();
	const [{ observer }] = subscriptions;
	observer.next(listFrame(Ascending, { position: '1', ids: ['todo-1'], live: true }));
	const { run, runtime } = commandRuntime(replica, commandArtifact({ model: Todo }), (request) =>
		eventualResponse(request, SCOPE, { model: Todo })
	);
	const receipt = await run({ id: 'todo-2', title: 'posted' });
	const observations = [projectionObservation(receipt.metadata, Todo)];
	writeTodo(replica, { position: '2', observations });
	await receipt.projected;
	assert.deepEqual(listed(replica, Ascending), ['todo-1', 'todo-2']);
	const all = { position: '2', ids: ['todo-1', 'todo-2'], observations };
	const answer = listFrame(Ascending, all);
	const { distributed } = answer.extensions;
	distributed.operation = 'query:other';
	distributed.snapshot.scopeToken = 'snapshot:other';
	distributed.snapshot.indexes[0].scopeToken = 'index:other';
	const other = {
		...Ascending,
		id: 'query:other',
		protocol: { ...Ascending.protocol, operation: 'query:other' }
	};
	replica.writeResult(other, {}, answer, 'network');
	assert.deepEqual(listed(replica, Ascending), ['todo-1', 'todo-2']);
	observer.next(listFrame(Ascending, { ...all, live: true }));
	assert.deepEqual(listed(replica, Ascending), ['todo-1', 'todo-2']);
	live.destroy();
	runtime.dispose();
});

test('a stream with positions is heard after a frame that was none', async () => {
	const page = sharedLists(QUERIES, { mode: 'resumable' });
	page.rows = rows('1', '2');
	page.show('titles');
	await page.scheduler.advance(SECOND);
	page.stream = () => 'invalid';
	page.commit(add('3'));
	await page.scheduler.advance(SECOND);
	right(page, 'titles');
	page.stream = () => 'whole';
	page.commit(add('4'));
	await page.scheduler.advance(SECOND);
	right(page, 'titles');
	assert.deepEqual(page.cost(), { requests: 2, streams: 1 });
});

test('a query that always fails does not ask without end for another one of its list', async () => {
	for (const reads of [undefined, () => ['todos']]) {
		const page = sharedLists({
			titles: { ...QUERIES.titles, reads },
			states: { ...QUERIES.states, reads }
		});
		page.rows = rows('1', '2');
		page.show('titles', false);
		page.http = (name) => (name === 'states' ? 'failed' : 'whole');
		page.show('states', false);
		await page.scheduler.advance(SECOND);
		page.commit(add('3'));
		void page.watches.states.refresh();
		await page.scheduler.advance(TEN_MINUTES);
		assert.equal(page.ids('titles'), '1,2');
		assert.ok(page.cost().requests <= 4, `${page.cost().requests} requests`);
	}
});

test('nor at all if a stream brings the list with the same SQL, which stays ready', async () => {
	for (const shape of ['failed', 'partly']) {
		const same = { ...QUERIES.titles, sql: 'titles' };
		const page = sharedLists({ titles: same, others: same }, { mode: 'resumable' });
		page.rows = rows('1', '2');
		page.show('titles');
		await page.scheduler.advance(SECOND);
		page.show('others', false);
		page.http = () => shape;
		page.commit(add('3'));
		for (const requests of [1, 2, 3]) {
			await page.scheduler.advance(MINUTE);
			void page.watches.others.refresh();
			await page.scheduler.advance(MINUTE);
			right(page, 'titles');
			assert.deepEqual(page.watches.others.get().errors.map(({ message }) => message), ['it failed']);
			assert.deepEqual(page.cost(), { requests: 1 + requests, streams: 1 });
		}
	}
});

test('a stored copy is not dated by an answer of which it does not have the rows', async () => {
	const world = new World();
	const { service } = world;
	const answer = service.answer.bind(service);
	service.answer = (...asked) => {
		const said = answer(...asked);
		Object.assign(said.extensions.distributed.snapshot, { indexesComparable: false, indexes: [] });
		return said;
	};
	const copy = () => {
		const { confirmedAt, cache } = world.stored.find(({ key }) => key.includes('query:states'));
		return { confirmedAt, rows: cache.indexes[0].records.length };
	};
	const page = world.open();
	let number = 0;
	const frame = () => page.live.next(liveFrame(service.answer('ada', 'all'), (number += 1)));
	page.render('all', { live: true });
	await world.advance(SECOND);
	frame();
	page.render('states');
	await world.advance(SECOND);
	const before = copy();
	assert.equal(before.rows, 2);
	service.write('ada', 'todos', '3');
	frame();
	// The stream has not said so when `states` is asked for, for what it lacks of row 3.
	service.write('ada', 'todos', '4');
	await world.advance(SECOND);
	assert.deepEqual(page.requests.map(({ artifact }) => artifact.id.slice(6)), ['all', 'all', 'states', 'states']);
	assert.deepEqual(copy(), { rows: 3, confirmedAt: before.confirmedAt });
	frame();
	await world.advance(SECOND);
	assert.equal(copy().rows, 4);
});

for (const [what, mode, live] of [
	['without a stream beside it', 'snapshot', false],
	['where answers have an order', 'resumable', true]
]) {
	test(`${what} the query brings later rows too`, async () => {
		const page = sharedLists(
			{ ...QUERIES, again: QUERIES.titles },
			{ latency: (which, name) => (which === 'there' && name === 'states' ? 200 : 10), mode }
		);
		page.rows = rows('1', '2');
		page.show('titles', live);
		page.show('states', false);
		await page.scheduler.advance(SECOND);
		page.stream = () => 'silent';
		page.commit(add('3'));
		// It brings the row without what `states` has of it.
		void page.show('again', false).refresh();
		await page.scheduler.advance(100);
		page.commit(add('4'));
		await page.scheduler.advance(MINUTE);
		assert.equal(page.ids('states'), '1,2,3,4');
	});
}

test('a query has its rows while the live one beside it fails', async () => {
	const page = sharedLists(QUERIES);
	page.rows = rows('1', '2');
	const live = page.show('titles');
	page.show('states', false);
	await page.scheduler.advance(SECOND);
	page.http = (name) => (name === 'titles' ? 'failed' : 'whole');
	page.stream = () => 'silent';
	void live.refresh();
	await page.scheduler.advance(MINUTE);
	right(page, 'states');
});

test('a live query has its own rows again after one that the service gives others', async () => {
	const page = sharedLists({
		titles: { ...QUERIES.titles, members: only('1', '2') },
		states: { ...QUERIES.states, members: only('2', '3') }
	});
	page.rows = rows('1', '2', '3');
	page.show('titles');
	await page.scheduler.advance(SECOND);
	page.show('states', false);
	await page.scheduler.advance(MINUTE);
	right(page, 'titles');
});

test('a query is not asked for without end while its answers are behind the stream', async () => {
	// Without an order the stream begins anew for the difference, and the answer is asked for again.
	for (const [comparable, most] of [[true, 1], [false, 2]]) {
		const page = sharedLists(QUERIES, { mode: 'resumable', comparable, most: 500 });
		page.rows = rows('1', '2');
		page.show('titles');
		page.show('states', false);
		await page.scheduler.advance(SECOND);
		page.http = () => 'behind';
		page.commit(add('3'));
		const before = page.cost();
		await page.scheduler.advance(MINUTE);
		assert.ok(page.cost().requests <= before.requests + most, `${page.cost().requests} requests`);
	}
});

test('a query is asked for again if a row came while it was being asked for', async () => {
	const page = sharedLists(QUERIES, {
		latency: (which, name) => (which === 'back' && name === 'states' ? 200 : 10)
	});
	page.rows = rows('1', '2');
	page.show('titles');
	page.show('states', false);
	await page.scheduler.advance(SECOND);
	page.commit(add('3'));
	await page.scheduler.advance(100);
	page.commit(add('4'));
	await page.scheduler.advance(MINUTE);
	right(page, 'titles', 'states');
});

test('refresh() shows what it was answered, also if no frame came with that', async () => {
	const page = sharedLists(QUERIES);
	page.rows = rows('1', '2');
	page.show('titles');
	const other = page.show('states', false);
	await page.scheduler.advance(SECOND);
	page.stream = () => 'silent';
	page.commit(add('3'));
	void other.refresh();
	await page.scheduler.advance(MINUTE);
	assert.equal(page.ids('states'), '1,2,3');
	assert.equal(page.ids('titles'), '1,2,3');
});

test('a list of two live queries that was marked stale is asked for, and is ready', async () => {
	const page = sharedLists(QUERIES);
	page.rows = rows('1', '2');
	page.show('titles');
	page.show('states');
	await page.scheduler.advance(SECOND);
	page.replica.markIndexStale({ field: 'todos', arguments: { list: 'all' } }, 'by hand');
	assert.equal(page.watches.titles.get().status, 'stale');
	await page.scheduler.advance(MINUTE);
	right(page, 'titles', 'states');
});

/* What it costs. */

/**
 * Commits every `every` ms for ten minutes, each half of that after `ask`. The list has the
 * last ten rows.
 */
async function tenMinutes(page, every, ask = () => undefined) {
	const before = page.cost();
	let commits = 0;
	for (let time = 0; time < TEN_MINUTES; time += every) {
		commits += 1;
		ask();
		await page.scheduler.advance(every / 2);
		page.commit((all) => add(`new ${commits}`)(all).slice(-10));
		await page.scheduler.advance(every / 2);
	}
	await page.scheduler.advance(MINUTE);
	const { requests, streams } = page.cost();
	return { commits, requests: requests - before.requests, streams: streams - before.streams };
}

test('beside another query each change costs one request, and no stream', async () => {
	const page = sharedLists(QUERIES);
	page.rows = rows('1', '2');
	page.show('titles');
	await page.scheduler.advance(SECOND);
	page.show('states', false);
	await page.scheduler.advance(SECOND);
	const { commits, requests, streams } = await tenMinutes(page, 500);
	right(page, 'titles', 'states');
	assert.ok(requests <= commits, `${requests} requests for ${commits} changes`);
	assert.equal(streams, 0);
});

for (const [what, queries, latency] of [
	['', QUERIES, {}],
	[', nor if its frames are slow', QUERIES, { frame: 400 }],
	[', nor if it never agrees with the other query', NEVER, {}]
]) {
	test(`beside a query that is asked for all the time no stream begins anew while it says something${what}`, async () => {
		const page = sharedLists(queries, { latency });
		page.rows = rows('1', '2');
		page.show('titles');
		const other = page.show('states', false);
		await page.scheduler.advance(SECOND);
		const { commits, requests, streams } = await tenMinutes(page, 500, () => void other.refresh());
		if (queries === QUERIES) right(page, 'titles', 'states');
		// The page asks each time, and for a row that came without a field the query may once.
		assert.ok(requests <= 2 * commits, `${requests} requests for ${commits} changes`);
		// Once it says nothing more, one that never agrees is taken for lost.
		assert.equal(streams, queries === QUERIES ? 0 : 1);
	});
}

test('nor do two live queries cost more that never agree', async () => {
	const page = sharedLists(NEVER);
	page.rows = rows('1', '2', '3');
	page.show('titles');
	page.show('states');
	await page.scheduler.advance(SECOND);
	const { commits, requests, streams } = await tenMinutes(page, 250);
	assert.ok(requests <= 2 * commits, `${requests} requests for ${commits} changes`);
	assert.ok(streams <= 2, `${streams} streams in ten minutes`);
	const before = page.cost();
	await page.scheduler.advance(TEN_MINUTES);
	assert.deepEqual(page.cost(), before, 'and nothing once nothing changes');
});

/* At random. */

const FIELDS = ['title', 'done', 'date', 'notes'];
const below = (random, limit) => Math.floor(random() * limit);
const pick = (random, all) => all[below(random, all.length)];

/** Two to four queries of a list, or some of them of another one, of which `lives` are live. */
function someQueries(random, lives, more = () => ({})) {
	const names = ['a', 'b', 'c', 'd'].slice(0, 2 + below(random, 3));
	const queries = {};
	for (const [at, name] of names.entries()) {
		const fields = FIELDS.filter(() => random() < 0.5);
		queries[name] = {
			fields: fields.length === 0 ? [pick(random, FIELDS)] : fields,
			...more(at)
		};
	}
	return { names, queries, live: new Set(names.filter((_, at) => lives(at))) };
}

test('at random: each live query ends as a fresh answer, and so does one beside it', async () => {
	for (let seed = 1; seed <= 100; seed += 1) {
		const random = randomFrom(seed);
		const slow = pick(random, [20, 200, 2_000]);
		const { names, queries, live } = someQueries(
			random,
			(at) => at === 0 || random() < 0.4,
			(at) => ({ list: at < 2 || random() < 0.7 ? 'all' : 'open' })
		);
		const page = sharedLists(queries, {
			lists: { open: ({ done }) => done !== 'yes' },
			latency: () => below(random, slow),
			most: 2_000
		});
		page.rows = ['1', '2'].map((id) => ({ id, done: 'no', revision: 1 }));
		const hidden = [...names];
		let asked = 0;
		let commits = 0;
		const show = () => {
			const name = hidden.shift();
			page.show(name, live.has(name));
			asked += 1;
		};
		let next = 3;
		const change = () => {
			const row = pick(random, page.rows);
			const how = row === undefined ? 0 : below(random, 10);
			if (how < 5) return add(String(next++), { done: pick(random, ['yes', 'no']) });
			if (how < 8) return edit(row.id, { done: row.done === 'yes' ? 'no' : 'yes' });
			return remove(row.id);
		};
		show();
		for (let step = 0; step < 30; step += 1) {
			const what = below(random, 100);
			if (what < 15 && hidden.length > 0) {
				show();
			} else if (what < 22) {
				void page.watches[pick(random, Object.keys(page.watches))].refresh();
				asked += 1;
			} else if (what < 75) {
				page.commit(change());
				commits += 1;
			}
			await page.scheduler.advance(below(random, slow) * below(random, 3));
		}
		while (hidden.length > 0) show();
		await page.scheduler.advance(2 * MINUTE);

		const which = `seed ${seed}`;
		const streamed = new Set([...live].map((name) => queries[name].list));
		for (const name of names) {
			const beside = streamed.has(queries[name].list);
			const { rows: shown, ...state } = page.shown(name);
			const { rows: fresh, ...ready } = page.fresh(name);
			if (beside) assert.deepEqual(state, ready, `${which}: ${name}`);
			if (live.has(name)) assert.deepEqual(shown, fresh, `${which}: ${name}`);
			// One that is not live has the rows, with what it asked for when it got them.
			else if (beside) assert.equal(page.ids(name), fresh.map(({ id }) => id).join(), `${which}: ${name}`);
		}
		const { requests, streams } = page.cost();
		const events = commits + asked;
		assert.ok(requests <= names.length * events, `${which}: ${requests} requests, ${events} events`);
		assert.ok(streams <= live.size + events, `${which}: ${streams} streams, ${events} events`);
	}
});

test('at random: queries that never agree come to rest, if one of them at most is not live', async () => {
	for (let seed = 1; seed <= 100; seed += 1) {
		const random = randomFrom(seed);
		const other = below(random, 5);
		const { names, queries, live } = someQueries(
			random,
			(at) => at !== other,
			(at) => ({ members: ({ id }) => (Number(id) + at) % 4 !== 0 })
		);
		const usual = new Map();
		const jitter = pick(random, [1, 20]);
		const page = sharedLists(queries, {
			latency: (which, name) => {
				const key = `${which} ${name}`;
				if (!usual.has(key)) usual.set(key, below(random, pick(random, [5, 50, 500])));
				return usual.get(key) + below(random, jitter);
			},
			most: 500
		});
		page.rows = rows('1', '2', '3', '4', '5', '6');
		for (const name of names) {
			page.show(name, live.has(name));
			await page.scheduler.advance(below(random, 1_500));
		}
		await page.scheduler.advance(MINUTE);
		const before = page.cost();
		// Each stream is taken for lost once at most for what each other query is answered.
		assert.ok(before.streams <= live.size * names.length, `seed ${seed}: ${before.streams} streams`);
		assert.ok(before.requests <= 30, `seed ${seed}: ${before.requests} requests`);
		await page.scheduler.advance(TEN_MINUTES);
		assert.deepEqual(page.cost(), before, `seed ${seed}`);
	}
});
