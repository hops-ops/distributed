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

/* 1. An answer that completes a live query with more than one list is not taken in. */

const STUCK =
	'1 (new): a live query with a list in each row refuses the whole answer that would complete it';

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
	test(`a live query with a list in each row is right again after one frame failed ${what}`, finding(STUCK), async () => {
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

test('a live query with a list in each row is right again after its list was marked stale', finding(STUCK), async () => {
	const page = sharedLists(NESTED);
	page.rows = rows('1', '2');
	page.show('titles');
	await page.scheduler.advance(SECOND);
	page.replica.markIndexStale({ field: 'todos', arguments: { list: 'all' } }, 'by hand');
	await page.scheduler.advance(10 * MINUTE);
	right(page, 'titles');
});

test('a live query with a list in each row keeps its rows after another query of the list was closed', finding(STUCK), async () => {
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

test('and so after another live one was closed', finding(STUCK), async () => {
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

test('a live query with a list in each row shows a row that another brought while its stream is silent', finding(STUCK), async () => {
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
