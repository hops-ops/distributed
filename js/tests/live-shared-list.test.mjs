/**
 * Live queries beside other queries of their list, in `snapshot` mode
 * (docs/live-query-delivery.md). No change is missed, and what it costs is bounded:
 *
 * 1. Each frame of an open stream writes the lists that it has.
 * 2. An answer leaves a list that an open stream brings, and completes its rows.
 * 3. A stream that says nothing for five seconds of what an answer says is taken for lost,
 *    once.
 */
import assert from 'node:assert/strict';
import test from 'node:test';

import { GraphqlWsError } from '../dist/index.js';
import { random as randomFrom } from './fixtures/cache-engine-random.mjs';
import { flush } from './fixtures/game-harness.mjs';
import { liveFrame } from './fixtures/offline-client.mjs';
import { World } from './fixtures/offline-world.mjs';
import { scripted, Todos, wireFrame } from './fixtures/replica-todos.mjs';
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

test('an answer makes a list good again that was stale, with the rows of the stream', async () => {
	const page = sharedLists(QUERIES, { latency: { frame: 200 } });
	page.rows = rows('1', '2');
	const live = page.show('titles');
	page.show('states', false);
	await page.scheduler.advance(SECOND);
	page.commit(add('3'));
	page.replica.markIndexStale({ field: 'todos', arguments: { list: 'all' } }, 'by hand');
	await page.scheduler.advance(100);
	assert.equal(live.get().status, 'ready');
	assert.equal(page.ids('titles'), '1,2');
	await page.scheduler.advance(MINUTE);
	right(page, 'titles', 'states');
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

test('a command that asks for a list shows what it was answered, whatever the stream says', async () => {
	const page = sharedLists(QUERIES);
	page.rows = rows('1', '2');
	page.show('titles');
	page.show('states', false);
	await page.scheduler.advance(SECOND);
	page.stream = () => 'silent';
	page.commit(remove('1'));
	const before = page.cost();
	await Promise.all([
		page.replica.revalidate({ dependencies: ['todos'], models: [], relationships: [] }),
		page.scheduler.advance(SECOND / 10)
	]);
	right(page, 'titles', 'states');
	// Of each query one request, and the stream, which may be behind, begins anew.
	assert.deepEqual(page.cost(), { requests: before.requests + 2, streams: before.streams + 1 });
});

/** A page whose stream says nothing of row 3, which `states` was answered. */
async function silent() {
	const page = sharedLists(QUERIES);
	page.rows = rows('1', '2');
	page.show('titles');
	const other = page.show('states', false);
	await page.scheduler.advance(SECOND);
	page.stream = () => 'silent';
	page.commit(add('3'));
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
		const page = await silent();
		end(page.streams.at(-1).observer);
		await page.scheduler.advance(MINUTE);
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

test('a command begins no stream anew that waits to begin again, and one with positions once', async () => {
	const command = { dependencies: ['todos'], models: [], relationships: [] };
	// With positions it is the answer that has the stream begin after it.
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
		await Promise.all([page.replica.revalidate(command), page.scheduler.advance(80)]);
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
		await page.scheduler.advance(SECOND);
		right(page, 'titles');
		assert.deepEqual(shown, [], how);
		assert.equal(page.requests.filter((name) => name === 'titles').length, 1, how);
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
	const page = sharedLists(QUERIES, { mode: 'resumable', most: 500 });
	page.rows = rows('1', '2');
	page.show('titles');
	page.show('states', false);
	await page.scheduler.advance(SECOND);
	page.http = () => 'behind';
	page.commit(add('3'));
	const before = page.cost();
	await page.scheduler.advance(MINUTE);
	assert.ok(page.cost().requests <= before.requests + 1, `${page.cost().requests} requests`);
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
