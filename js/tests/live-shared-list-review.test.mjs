/**
 * What a review of "live queries beside other queries of their list" found
 * (docs/live-query-delivery.md, js/tests/live-shared-list.test.mjs). Each test fails on
 * the version that was reviewed (63e18a834) and is skipped with its finding named; run
 * them with REVIEW=1. "New" is what 05464d5f4, which that version is made from, does
 * right, and "before" what it does wrong too.
 */
import assert from 'node:assert/strict';
import test from 'node:test';

import { createDistributedReplica } from '../dist/replica/index.js';
import { FakeScheduler } from './fixtures/game-harness.mjs';
import { add, remove, sharedLists } from './fixtures/shared-lists.mjs';
import { Todos, wireFrame } from './fixtures/replica-todos.mjs';

const finding = (name) => ({ skip: process.env.REVIEW ? false : name });

const SECOND = 1_000;
const MINUTE = 60 * SECOND;

const rows = (...ids) => ids.map((id) => ({ id, revision: 1 }));
const right = (page, ...names) => {
	for (const name of names) assert.deepEqual(page.shown(name), page.fresh(name), name);
};

/* 1 (new, repaired since). An answer that completes a live query with more than one list was not taken in. */

/** `titles` has a list in each row, and its last field is the one that fails in part. */
const NESTED = {
	titles: { fields: ['notes', 'title'] },
	states: { fields: ['done'] },
	dates: { fields: ['date'] }
};

for (const [how, what] of [
	['partly', 'in part'],
	['failed', 'whole']
]) {
	test(`a live query with a list in each row is right again after one frame failed ${what}`, async () => {
		const page = sharedLists(NESTED);
		page.rows = rows('1', '2');
		page.show('titles');
		await page.scheduler.advance(SECOND);
		page.stream = () => how;
		page.commit(add('3'));
		await page.scheduler.advance(SECOND / 10);
		page.stream = () => 'whole';
		await page.scheduler.advance(10 * MINUTE);
		right(page, 'titles');
	});
}

test('a live query with a list in each row is right again after its list was marked stale', async () => {
	const page = sharedLists(NESTED);
	page.rows = rows('1', '2');
	page.show('titles');
	await page.scheduler.advance(SECOND);
	page.replica.markIndexStale({ field: 'todos', arguments: { list: 'all' } }, 'by hand');
	await page.scheduler.advance(10 * MINUTE);
	right(page, 'titles');
});

test('a live query with a list in each row keeps its rows after another query of the list was closed', async () => {
	const page = sharedLists({ ...NESTED, again: NESTED.states });
	page.rows = rows('1', '2');
	// `again` has all that it needs when it is shown, so row 3 is why it is first asked for.
	for (const [name, live] of [['states', false], ['again', false], ['titles', true]]) {
		page.show(name, live);
		await page.scheduler.advance(SECOND);
	}
	page.commit(add('3'));
	await page.scheduler.advance(SECOND);
	right(page, 'titles', 'states', 'again');
	// Nothing fails and nothing changes. What it leaves is collected after 30 seconds.
	page.watches.again.destroy();
	await page.scheduler.advance(10 * MINUTE);
	right(page, 'titles', 'states');
});

test('and so after another live one was closed', async () => {
	const page = sharedLists({ ...NESTED, notes: { fields: ['notes'] } });
	page.rows = rows('1', '2');
	page.show('dates');
	await page.scheduler.advance(SECOND);
	page.show('notes');
	await page.scheduler.advance(SECOND);
	page.show('titles');
	await page.scheduler.advance(SECOND);
	page.commit(add('3'));
	await page.scheduler.advance(SECOND);
	right(page, 'titles', 'notes', 'dates');
	page.watches.notes.destroy();
	await page.scheduler.advance(10 * MINUTE);
	right(page, 'titles', 'dates');
});

test('a live query with a list in each row shows a row that another brought while its stream is silent', async () => {
	const page = sharedLists(NESTED);
	page.rows = rows('1', '2');
	page.show('titles');
	const other = page.show('states', false);
	await page.scheduler.advance(SECOND);
	page.stream = () => 'silent';
	page.commit(add('3'));
	void other.refresh();
	await page.scheduler.advance(10 * MINUTE);
	right(page, 'titles');
});

/* 2. Live queries whose frames have an order, but not with the other query's answer. */

const ORDERED = '2 (before): a resumable live query never shows new rows beside some queries';

/**
 * `titles` and `states`, two queries of one list. `index(name)` has the projectors that a
 * query reads with their positions, or is undefined in snapshot mode.
 */
function service({ index }) {
	const arrive = async () => {
		for (let turn = 0; turn < 3; turn += 1) await new Promise((resolve) => setImmediate(resolve));
	};
	const scheduler = new FakeScheduler(arrive);
	const fields = { titles: 'title', states: 'done' };
	const page = { scheduler, rows: rows('1', '2'), position: 1, streams: [], watches: {} };
	const read = (name, live) => {
		const indexes = index(name)?.map((projection) => ({
			projection,
			scopeToken: `index:${projection}`,
			position: String(page.position),
			resume: { projection, position: String(page.position), token: `resume:${page.position}` }
		}));
		const mode = indexes === undefined ? 'snapshot' : 'resumable';
		return wireFrame({
			rows: page.rows.map(({ id }) => ({ id, [fields[name]]: `${fields[name]} of ${id}` })),
			revision: '1',
			operation: `${live ? 'live' : 'query'}:${name}`,
			snapshotScope: `snapshot:${name}`,
			indexesComparable: indexes !== undefined,
			indexes: indexes ?? [],
			...(live && {
				live: {
					mode,
					reset: mode === 'snapshot',
					cursors: indexes?.map(({ resume }) => resume) ?? []
				}
			})
		});
	};
	page.replica = createDistributedReplica({
		scheduler,
		random: () => 0,
		transport: {
			fetch: async ({ artifact: { id } }) => read(id.slice('query:'.length), false),
			subscribe({ operationId }, observer) {
				const stream = { name: operationId.slice('live:'.length), observer, open: true };
				page.streams.push(stream);
				scheduler.setTimeout(() => stream.open && observer.next(read(stream.name, true)), 10);
				return () => (stream.open = false);
			}
		}
	});
	page.show = (name, live) => {
		const field = {
			...Todos.roots[0].selection.members[1],
			responseKey: fields[name],
			field: fields[name]
		};
		const roots = Todos.roots.map((root) => ({
			...root,
			selection: { ...root.selection, members: [root.selection.members[0], field] }
		}));
		const artifact = {
			...Todos,
			id: `query:${name}`,
			protocol: { ...Todos.protocol, operation: `query:${name}` },
			live: { ...Todos.live, id: `live:${name}` },
			roots
		};
		page.watches[name] = page.replica.watch(artifact, {}, { live });
		page.watches[name].subscribe(() => undefined);
		return page.watches[name];
	};
	page.commit = async (change) => {
		page.rows = change(page.rows);
		page.position += 1;
		for (const { name, observer, open } of [...page.streams]) if (open) observer.next(read(name, true));
		await scheduler.advance(MINUTE);
	};
	page.ids = (name) => page.watches[name].get().data.todos?.map(({ id }) => id).join();
	return page;
}

for (const [what, index] of [
	// As `index_plan` in src/graphql/query_protocol.rs: one for each table that a query reads.
	[
		'that reads what another projector writes too',
		(name) => (name === 'titles' ? ['todos'] : ['notes', 'todos'])
	],
	[
		'that reads what one projector of two writes',
		(name) => (name === 'titles' ? ['notes', 'todos'] : ['todos'])
	],
	['whose answers are in snapshot mode', (name) => (name === 'titles' ? ['todos'] : undefined)]
]) {
	test(`a resumable live query shows a new row beside a query ${what}`, finding(ORDERED), async () => {
		const page = service({ index });
		page.show('titles', true);
		await page.scheduler.advance(SECOND);
		page.show('states', false);
		await page.scheduler.advance(SECOND);
		await page.commit(add('3'));
		await page.commit(add('4'));
		assert.equal(page.ids('titles'), '1,2,3,4');
	});
}

/* 3. What a live query shows while a part of its frames fails. */

test('a live query beside another one shows what changed if a part of the frame failed', finding('3 (before): a frame that failed in part is refused, and the query not asked for'), async () => {
	const page = sharedLists({ titles: { fields: ['date', 'title'] }, states: { fields: ['done'] } });
	page.rows = rows('1', '2');
	page.show('titles');
	await page.scheduler.advance(SECOND);
	page.show('states', false);
	await page.scheduler.advance(SECOND);
	page.stream = () => 'partly';
	page.commit((all) => add('3')(remove('2')(all)));
	await page.scheduler.advance(SECOND);
	page.stream = () => 'whole';
	await page.scheduler.advance(10 * MINUTE);
	assert.equal(page.ids('titles'), '1,3');
});

/* 4. What a query leaves that the page no longer shows. */

test('a live query shows its rows all the time after another query of the list was closed', finding('4 (before): a list goes with the query that wrote it last, and is asked for again'), async () => {
	const page = sharedLists({ titles: { fields: ['title'] }, states: { fields: ['done'] } });
	page.rows = rows('1', '2');
	const live = page.show('titles');
	await page.scheduler.advance(SECOND);
	page.show('states', false);
	await page.scheduler.advance(SECOND);
	const shown = new Set();
	live.subscribe(({ status, data: { todos } }) => shown.add(`${status} ${todos?.length}`));
	page.watches.states.destroy();
	await page.scheduler.advance(10 * MINUTE);
	assert.deepEqual([...shown], ['ready 2']);
});

/*
 * 5. Two live queries that have two lists in common. If each comes to own one of the two, a
 * frame that changes both is refused for what the other query owns, in both, whatever comes.
 */

const FROZEN =
	'5 (new): two live queries refuse each other\'s lists for good, and show no change any more';

/** Every row is in both lists. */
const TWO = {
	titles: { fields: ['title'], and: 'open' },
	states: { fields: ['done'], and: 'open' }
};

for (const [how, what] of [
	['partly', 'in part'],
	['failed', 'without one of them']
]) {
	test(`two live queries of two lists show later rows after one frame failed ${what}`, finding(FROZEN), async () => {
		const page = sharedLists(TWO);
		page.rows = rows('1', '2');
		page.show('titles');
		await page.scheduler.advance(SECOND);
		page.show('states');
		await page.scheduler.advance(SECOND);
		page.stream = (name) => (name === 'titles' ? how : 'whole');
		page.commit(add('3'));
		await page.scheduler.advance(SECOND / 10);
		page.stream = () => 'whole';
		for (const id of ['4', '5', '6']) {
			await page.scheduler.advance(MINUTE);
			page.commit(add(id));
		}
		await page.scheduler.advance(10 * MINUTE);
		right(page, 'titles', 'states');
	});
}

for (const [what, before, event] of [
	[
		'another query of the list was asked for again',
		[['other', false]],
		(page) => void page.watches.other.refresh()
	],
	[
		'the list was marked stale',
		[],
		(page) => page.replica.markIndexStale({ field: 'todos', arguments: { list: 'all' } }, 'by hand')
	]
]) {
	test(`two live queries with a list in each row show later rows after ${what}`, finding(FROZEN), async () => {
		const page = sharedLists(
			{
				other: { fields: ['title'] },
				titles: { fields: ['notes', 'title'] },
				states: { fields: ['notes', 'done'] }
			},
			// The answers come before the frames. Nothing fails.
			{ latency: { frame: 60 } }
		);
		page.rows = rows('1', '2');
		for (const [name, live] of [...before, ['titles', true], ['states', true]]) {
			page.show(name, live);
			await page.scheduler.advance(SECOND);
		}
		page.commit(add('3'));
		event(page);
		await page.scheduler.advance(MINUTE);
		right(page, 'titles', 'states');
		// One commit adds a row, and a note to another one. What follows are rows only.
		page.commit((all) => add('4')(all.map((row) => (row.id === '1' ? { ...row, noted: ['a'] } : row))));
		for (const id of ['5', '6']) {
			await page.scheduler.advance(MINUTE);
			page.commit(add(id));
		}
		await page.scheduler.advance(10 * MINUTE);
		assert.deepEqual([page.ids('titles'), page.ids('states')], ['1,2,3,4,5,6', '1,2,3,4,5,6']);
	});
}

/*
 * 6. A row that comes and goes before a stream reads again. The stream has nothing to say of
 * it then, as the origin's does not, which waits up to 100 ms for more changes. If an answer
 * brought the row meanwhile, only a stream that begins anew takes it away.
 */

const LEFT = 'a live query shows a row for good that was gone before its stream read again';

/** A row is there for 50 ms, in which `ask` asks for a query. */
async function passing(queries, ask) {
	const page = sharedLists(queries, { latency: { wake: 100 } });
	page.rows = rows('1', '2');
	page.show('live');
	await page.scheduler.advance(SECOND);
	page.commit(add('3'));
	ask(page);
	await page.scheduler.advance(SECOND / 20);
	page.commit(remove('3'));
	await page.scheduler.advance(10 * MINUTE);
	assert.deepEqual([page.ids('live'), page.shown('live').status], ['1,2', 'ready']);
}

for (const [fields, other, origin] of [
	[['notes', 'title'], ['done'], 'new'],
	[['title'], ['done'], 'new'],
	[['title'], ['done', 'title'], 'before']
]) {
	test(`a live query of ${fields} does not keep a row that another one of ${other} found in passing`, finding(`6 (${origin}): ${LEFT}`), () =>
		passing({ live: { fields }, other: { fields: other } }, (page) => page.show('other', false))
	);
}

test('a live query with a list in each row does not keep a row that it found in passing', finding(`6 (new): ${LEFT}`), () =>
	passing({ live: { fields: ['notes', 'title'] } }, (page) =>
		page.replica.markIndexStale({ field: 'todos', arguments: { list: 'all' } }, 'by hand')
	)
);

/* 7. An answer of two lists, one of which a frame wrote while the query was asked for. */

for (const [what, ask] of [
	['that refresh() brought', (page) => void page.watches.states.refresh()],
	['that it was asked for to complete a row', (page) => void page.watches.again.refresh()]
]) {
	test(`a query of two lists shows a row in both of them ${what}`, finding('7 (new): an answer that a frame overtakes in one list is refused in the other too'), async () => {
		const page = sharedLists(
			{
				titles: { fields: ['title'] },
				again: { fields: ['title'] },
				states: { fields: ['done'], and: 'open' }
			},
			// What `states` is told comes after the frame that is read later.
			{ latency: (which, name) => (which === 'back' && name === 'states' ? 100 : { wake: 25 }[which] ?? 10) }
		);
		page.rows = rows('1', '2');
		for (const [name, live] of [['titles', true], ['again', false], ['states', false]]) {
			page.show(name, live);
			await page.scheduler.advance(SECOND);
		}
		page.commit(add('3'));
		ask(page);
		await page.scheduler.advance(10 * MINUTE);
		right(page, 'titles', 'states');
	});
}

/* 8. A live query is not asked for again if an answer to another one overtook its own. */

test('a live query has its rows after one frame of each query failed', finding('8 (new): a live query whose answer came too late is not asked for again'), async () => {
	const page = sharedLists(
		{ titles: { fields: ['title'] }, states: { fields: ['done'] }, notes: { fields: ['notes', 'date'] } },
		{ latency: { frame: 200 } }
	);
	page.rows = rows('1', '2');
	for (const name of ['titles', 'states', 'notes']) {
		page.show(name);
		await page.scheduler.advance(SECOND);
	}
	page.stream = () => 'failed';
	page.commit(add('3'));
	await page.scheduler.advance(SECOND / 10);
	page.stream = () => 'whole';
	await page.scheduler.advance(10 * MINUTE);
	assert.deepEqual([page.ids('notes'), page.shown('notes').complete], ['1,2,3', true]);
});
