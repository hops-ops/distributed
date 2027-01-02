/**
 * What a review of "live queries beside other queries of their list" found
 * (docs/live-query-delivery.md, js/tests/live-shared-list.test.mjs). Each test fails on
 * the version that was reviewed: 1 to 4 on 63e18a834, 5 to 8 on ac1335cc6, 9 to 14 on
 * ca492c8d5, 15 to 19 on dd095ba20, and 20 to 22 on 622f298dd. "New" is
 * what 05464d5f4, which those versions are made from, does right, and "before" what it
 * does wrong too.
 */
import assert from 'node:assert/strict';
import test from 'node:test';

import { createDistributedReplica } from '../dist/replica/index.js';
import { FakeScheduler } from './fixtures/game-harness.mjs';
import { add, remove, sharedLists } from './fixtures/shared-lists.mjs';
import { scripted, Todos, wireFrame } from './fixtures/replica-todos.mjs';

const SECOND = 1_000;
const MINUTE = 60 * SECOND;
/** What a later review found fails, so it is run only with `REVIEW=1`. */
const finding = (name) => ({ skip: process.env.REVIEW ? false : name });

const rows = (...ids) => ids.map((id) => ({ id, revision: 1 }));
const right = (page, ...names) => {
	for (const name of names) assert.deepEqual(page.shown(name), page.fresh(name), name);
};

/* 1 (new). An answer that completes a live query with more than one list was not taken in. */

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

/* 2 (before). Live queries whose frames have an order, but not with the other query's answer. */

/**
 * `titles` and `states`, two queries of one list. `index(name)` has the projectors that a
 * query reads with their positions, or is undefined in snapshot mode. With `late` a frame
 * arrives so long after its commit, and `page.between` is called before that. With `slow`
 * an answer arrives so long after its request.
 */
function service({ index, fields = { titles: 'title', states: 'done' }, late = 0, slow = 0 }) {
	const arrive = async () => {
		for (let turn = 0; turn < 3; turn += 1) await new Promise((resolve) => setImmediate(resolve));
	};
	const scheduler = new FakeScheduler(arrive);
	const page = { scheduler, rows: rows('1', '2'), position: 1, streams: [], watches: {} };
	const read = (name, live) => {
		// The service gives a cursor for each of them, or for none if they are more than 64.
		const indexes = index(name, live)?.map((projection, _, { length }) => ({
			projection,
			scopeToken: `index:${projection}`,
			position: String(page.position),
			...(length <= 64 && {
				resume: { projection, position: String(page.position), token: `resume:${page.position}` }
			})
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
			fetch: async ({ artifact: { id } }) => {
				const answer = read(id.slice('query:'.length), false);
				if (slow > 0) await new Promise((resolve) => scheduler.setTimeout(resolve, slow));
				return answer;
			},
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
		for (const stream of page.streams.filter(({ open }) => open)) {
			const frame = read(stream.name, true);
			if (late > 0) scheduler.setTimeout(() => stream.open && stream.observer.next(frame), late);
			else stream.observer.next(frame);
		}
		await scheduler.advance(late / 2);
		page.between?.();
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
	test(`a resumable live query shows a new row beside a query ${what}`, async () => {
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

/* 3 (before). What a live query shows while a part of its frames fails. */

test('a live query beside another one shows what changed if a part of the frame failed', async () => {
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

/* 4 (before). What a query leaves that the page no longer shows. */

test('a live query shows its rows all the time after another query of the list was closed', async () => {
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
 * 5 (new). Two live queries that have two lists in common. If each comes to own one of the
 * two, a frame that changes both is refused for what the other query owns, in both,
 * whatever comes.
 */

/** Every row is in both lists. */
const TWO = {
	titles: { fields: ['title'], and: 'open' },
	states: { fields: ['done'], and: 'open' }
};

for (const [how, what] of [
	['partly', 'in part'],
	['failed', 'without one of them']
]) {
	test(`two live queries of two lists show later rows after one frame failed ${what}`, async () => {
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
	test(`two live queries with a list in each row show later rows after ${what}`, async () => {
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
 * 6 (new, and before if the other query has the same fields). A row that comes and goes
 * before a stream reads again. The stream has nothing to say of it then, as the origin's
 * does not, which waits up to 100 ms for more changes. If an answer brought the row
 * meanwhile, only a stream that begins anew takes it away.
 */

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

for (const [fields, other] of [
	[['notes', 'title'], ['done']],
	[['title'], ['done']],
	[['title'], ['done', 'title']]
]) {
	test(`a live query of ${fields} does not keep a row that another one of ${other} found in passing`, () =>
		passing({ live: { fields }, other: { fields: other } }, (page) => page.show('other', false))
	);
}

test('a live query with a list in each row does not keep a row that it found in passing', () =>
	passing({ live: { fields: ['notes', 'title'] } }, (page) =>
		page.replica.markIndexStale({ field: 'todos', arguments: { list: 'all' } }, 'by hand')
	)
);

/* 7 (new). An answer of two lists, one of which a frame wrote while the query was asked for. */

for (const [what, ask] of [
	['that refresh() brought', (page) => void page.watches.states.refresh()],
	['that it was asked for to complete a row', (page) => void page.watches.again.refresh()]
]) {
	test(`a query of two lists shows a row in both of them ${what}`, async () => {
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

/* 8 (new). A live query is not asked for again if an answer to another one overtook its own. */

test('a live query has its rows after one frame of each query failed', async () => {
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

/* Round five, on ca492c8d5: streams write what they bring, and answers complete it. */

/* 9 (new). The last frame of a live query that is closed then may be the older one. */

/**
 * `titles` is told of `change` before a frame of `states` arrives that was read before it.
 * Then `states` ends, so that it does not say what has changed.
 */
async function endedBehind(change, end, next = () => 'whole') {
	const page = sharedLists(
		{
			titles: { fields: ['title', 'done'] },
			states: { fields: ['done'] },
			dates: { fields: ['date'] }
		},
		{ latency: (which, name) => (which === 'frame' && name === 'states' ? 200 : 10) }
	);
	page.rows = rows('1', '2');
	page.show('titles');
	await page.scheduler.advance(SECOND);
	page.show('states');
	await page.scheduler.advance(50);
	page.stream = next;
	page.commit(change);
	await page.scheduler.advance(170);
	end(page, page.streams.find(({ name }) => name === 'states'));
	return page;
}

for (const [what, end] of [
	['was closed', (page) => page.watches.states.destroy()],
	['was completed by the service', (_, { observer }) => observer.complete()],
	['was refused', (_, { observer }) => observer.error(new Error('not any more'))]
]) {
	test(`a live query shows a new row after another live one of its list ${what}`, async () => {
		const page = await endedBehind(add('3'), end);
		await page.scheduler.advance(10 * MINUTE);
		right(page, 'titles');
	});
}

test('a live query does not show a removed row for good after another live one was closed', async () => {
	const page = await endedBehind(remove('2'), ({ watches }) => watches.states.destroy());
	await page.scheduler.advance(10 * MINUTE);
	right(page, 'titles');
});

test('refresh() shows what there is after another live query was closed', async () => {
	const page = await endedBehind(remove('2'), ({ watches }) => watches.states.destroy());
	await page.scheduler.advance(MINUTE);
	void page.watches.titles.refresh();
	await page.scheduler.advance(MINUTE);
	right(page, 'titles');
});

test('and so does a query that is shown for the first time after that', async () => {
	const page = await endedBehind(remove('2'), ({ watches }) => watches.states.destroy());
	await page.scheduler.advance(MINUTE);
	page.show('dates', false);
	await page.scheduler.advance(MINUTE);
	right(page, 'dates');
});

test('a live query shows what there is beside one of which the list fails from then on', async () => {
	const next = (name) => (name === 'states' ? 'failed' : 'whole');
	const page = await endedBehind(remove('2'), () => undefined, next);
	await page.scheduler.advance(10 * MINUTE);
	right(page, 'titles');
});

/* 10 (new). Rows without a key: the query that selects more loses them. */

/**
 * Two queries of a list of which the rows have no key, or of which the service has no
 * evidence, as it says of every root that is another service's.
 */
function unidentified({ key, fields = { more: ['title', 'done'], fewer: ['title'] } }) {
	const scheduler = new FakeScheduler(async () => {
		for (let turn = 0; turn < 3; turn += 1) await new Promise((resolve) => setImmediate(resolve));
	});
	const page = { scheduler, rows: ['1', '2'], watches: {}, streams: [] };
	const scalar = (field) => ({ ...Todos.roots[0].selection.members[1], responseKey: field, field });
	const selection = (name) => ({
		typename: 'TodoView',
		storage: key
			? { kind: 'normalized', model: 'TodoView', identityFields: ['id'] }
			: { kind: 'embedded' },
		members: [...(key ? [Todos.roots[0].selection.members[0]] : []), ...fields[name].map(scalar)]
	});
	const read = (name, live) => ({
		...wireFrame({
			records: [],
			recordsComplete: false,
			indexesComparable: false,
			operation: `${live ? 'live' : 'query'}:${name}`,
			...(live && { live: { mode: 'snapshot', reset: true } })
		}),
		data: { todos: page.expected(name) }
	});
	page.expected = (name) =>
		page.rows.map((id) => ({
			...(key && { id }),
			...Object.fromEntries(fields[name].map((field) => [field, `${field} of ${id}`]))
		}));
	page.replica = createDistributedReplica({
		scheduler,
		random: () => 0,
		transport: {
			fetch: ({ operationId }) =>
				new Promise((resolve) => {
					scheduler.setTimeout(() => resolve(read(operationId.slice('query:'.length), false)), 20);
				}),
			subscribe({ operationId }, observer) {
				let open = true;
				const say = () => open && observer.next(read(operationId.slice('live:'.length), true));
				page.streams.push(say);
				scheduler.setTimeout(say, 20);
				return () => (open = false);
			}
		}
	});
	const artifact = (name) => ({
		...Todos,
		id: `query:${name}`,
		protocol: { ...Todos.protocol, operation: `query:${name}` },
		live: { ...Todos.live, id: `live:${name}` },
		roots: [{ ...Todos.roots[0], selection: selection(name) }]
	});
	/** What a server renders now for a page of these queries. */
	page.render = (...names) => {
		const server = createDistributedReplica();
		for (const name of names) {
			server.writeResult(artifact(name), {}, read(name, false), 'ssr');
			server.retainOperation(artifact(name), {});
		}
		return server.dehydrate();
	};
	page.show = (name, live) => {
		const watch = page.replica.watch(artifact(name), {}, { live });
		watch.subscribe(() => undefined);
		page.watches[name] = watch;
	};
	page.shows = (name) => {
		const { data, status } = page.watches[name].get();
		return { status, rows: data.todos };
	};
	return page;
}

for (const key of [false, true]) {
	const what = key ? 'without evidence' : 'without a key';
	test(`a live query keeps its rows ${what} when a live one with fewer fields is shown`, async () => {
		const page = unidentified({ key });
		page.show('more', true);
		await page.scheduler.advance(SECOND);
		page.show('fewer', true);
		await page.scheduler.advance(10 * MINUTE);
		for (const name of ['more', 'fewer']) {
			assert.deepEqual(page.shows(name), { status: 'ready', rows: page.expected(name) }, name);
		}
	});
	test(`a query shows its rows ${what} beside a live one with fewer fields`, async () => {
		const page = unidentified({ key });
		page.show('fewer', true);
		await page.scheduler.advance(SECOND);
		page.show('more', false);
		await page.scheduler.advance(MINUTE);
		void page.watches.more.refresh();
		await page.scheduler.advance(10 * MINUTE);
		for (const name of ['more', 'fewer']) {
			assert.deepEqual(page.shows(name), { status: 'ready', rows: page.expected(name) }, name);
		}
	});
}

/* 11 (new). A dead stream is not taken for lost if it was once, for the same two results. */

for (const name of ['titles', 'states']) {
	test(`refresh() of ${name === 'titles' ? 'a live query' : 'the query beside it'} shows a row although its stream is dead, also for the second time`, async () => {
		const page = sharedLists(
			{ titles: { fields: ['title'] }, states: { fields: ['done'] } },
			{ latency: { wake: 100 } }
		);
		page.rows = rows('1', '2');
		page.show('titles');
		await page.scheduler.advance(SECOND);
		page.show('states', false);
		await page.scheduler.advance(SECOND);
		// Row 3 comes and goes before the stream reads again. An answer has it.
		page.commit(add('3'));
		void page.watches[name].refresh();
		await page.scheduler.advance(50);
		page.commit(remove('3'));
		await page.scheduler.advance(MINUTE);
		right(page, 'titles');
		// An hour later it comes back, and the stream is dead. One that begins now is not.
		for (const stream of page.streams) stream.open = false;
		await page.scheduler.advance(60 * MINUTE);
		page.commit(add('3'));
		for (let times = 0; times < 3; times += 1) {
			void page.watches[name].refresh();
			await page.scheduler.advance(MINUTE);
		}
		right(page, 'titles', 'states');
	});
}

/* 12 (new, a matter of cost). Commands that wait for one request begin a stream each. */

test('commands that share a request begin the stream of a live query once', async () => {
	const page = sharedLists(
		{ titles: { fields: ['title'] } },
		{ latency: { there: 100, back: 100, begin: 200 } }
	);
	page.rows = rows('1', '2');
	page.show('titles');
	await page.scheduler.advance(MINUTE);
	const before = page.cost();
	// Someone types: ten commands in the time of one request and its answer.
	for (let key = 0; key < 10; key += 1) {
		page.commit(add(String(key + 3)));
		page.replica
			.revalidate({ dependencies: ['todos'], models: [], relationships: [] })
			.catch(() => undefined); // The next command made the list stale again. So before.
		await page.scheduler.advance(20);
	}
	await page.scheduler.advance(MINUTE);
	right(page, 'titles');
	const asked = page.cost().requests - before.requests;
	const begun = page.cost().streams - before.streams;
	assert.ok(begun <= asked, `${begun} streams for ${asked} requests`);
});

/* 13 (new). An answer that leaves a list to a stream is noted as one that has written it. */

const THREE = { titles: 'title', states: 'done', dates: 'date' };

test('a resumable live query never fails because two others were asked for before its frame', async () => {
	const page = service({
		fields: THREE,
		// `titles` and `dates` read what another projector writes too.
		index: (name) => (name === 'states' ? ['todos'] : ['notes', 'todos']),
		late: 50
	});
	const errors = [];
	for (const [name, live] of [['titles', true], ['dates', false], ['states', false]]) {
		page.show(name, live).subscribe((shown) => errors.push(...shown.errors.map(({ message }) => message)));
		await page.scheduler.advance(SECOND);
	}
	page.between = () => void page.watches.dates.refresh();
	await page.commit(add('3'));
	assert.equal(page.ids('titles'), '1,2,3');
	assert.deepEqual(errors, []);
});

test('a query shows its rows after a resumable live one was closed before its frame', async () => {
	const page = service({
		fields: THREE,
		// `dates` and `states` read what another projector writes too.
		index: (name) => (name === 'titles' ? ['todos'] : ['notes', 'todos']),
		late: 50
	});
	page.show('titles', true);
	await page.scheduler.advance(SECOND);
	page.between = () => {
		page.show('dates', false);
		page.scheduler.setTimeout(() => {
			page.watches.titles.destroy();
			page.show('states', false);
		}, 10);
	};
	await page.commit(add('3'));
	await page.scheduler.advance(10 * MINUTE);
	const { status, errors } = page.watches.states.get();
	assert.deepEqual(errors.map(({ message }) => message), []);
	assert.equal(status, 'ready');
	assert.equal(page.ids('states'), '1,2,3');
});

/*
 * 14 (new). The service answers a query that reads more projections than a stream has
 * cursors for (MAX_LIVE_RESUME_CURSORS, 64) with positions, and its stream without.
 */

test('a live query with too many projections to resume shows a new row after refresh()', async () => {
	const projections = Array.from({ length: 65 }, (_, at) => `projection ${at}`);
	const page = service({ index: (_, live) => (live ? undefined : projections), slow: 50 });
	const live = page.show('titles', true);
	await page.scheduler.advance(SECOND);
	void live.refresh();
	await page.scheduler.advance(SECOND);
	await page.commit(add('3'));
	await page.commit(add('4'));
	await page.scheduler.advance(10 * MINUTE);
	assert.equal(page.ids('titles'), '1,2,3,4');
});

/*
 * Round six: on 5b6877c18 and dd095ba20.
 */

/*
 * 15 (new). What an ended stream said last is written over what a healthy one said since.
 * The open stream of `titles` is begun anew 5 seconds after `states` is closed, and the
 * old one leaves the list to nobody, so the last words of `states` are written. The first
 * frame of the new stream has the position of what it is to repair, so it is not written.
 */

/** Two rows come, `gap` ms apart, and `states`, of which the frames are slow, is closed. */
async function closedBehind({ gap, end, how }) {
	const page = sharedLists(
		{
			titles: { fields: ['title'], reads: () => ['todos'] },
			states: { fields: ['done'], reads: () => ['todos'] }
		},
		{
			latency: (which, name) =>
				which === 'frame' ? { titles: 20, states: 150 }[name] : which === 'wake' ? 5 : 10
		}
	);
	page.rows = rows('1', '2');
	page.show('titles');
	await page.scheduler.advance(SECOND);
	page.show('states');
	await page.scheduler.advance(SECOND);
	page.commit(add('3'));
	await page.scheduler.advance(gap);
	page.commit(add('4'));
	await page.scheduler.advance(end);
	if (how === 'closed') page.watches.states.destroy();
	else page.streams.findLast(({ name }) => name === 'states').observer.complete();
	return page;
}

for (const [how, gap, end] of [
	['closed', 80, 140],
	['completed', 160, 60]
]) {
	test(
		`a resumable live query keeps its rows after another live one of its list was ${how}`,
		async () => {
			const page = await closedBehind({ gap, end, how });
			await page.scheduler.advance(10 * MINUTE);
			right(page, 'titles');
		}
	);
}

/*
 * So too for two queries of the same SQL, of which the positions compare. What the second
 * differs in from the first is forgotten only if no position orders them, so the stream of
 * `first` is begun anew although the two have agreed for seconds.
 */
test(
	'two resumable live queries of the same rows keep them after one of them was closed',
	async () => {
		const query = { fields: ['title'], reads: () => ['todos'] };
		const page = sharedLists(
			{ first: query, second: query },
			{
				comparable: true,
				latency: (which, name) =>
					which === 'frame' ? { first: 20, second: 150 }[name] : which === 'wake' ? 5 : 10
			}
		);
		page.rows = rows('1', '2');
		page.show('first');
		await page.scheduler.advance(SECOND);
		// It has its rows, so it is not asked for: its stream alone says where it is.
		page.show('second');
		await page.scheduler.advance(50);
		page.commit(add('3'));
		await page.scheduler.advance(SECOND);
		right(page, 'first', 'second');
		page.watches.second.destroy();
		await page.scheduler.advance(10 * MINUTE);
		right(page, 'first');
	}
);

/*
 * 16 (new). One answer that failed leaves a live query failed. Its stream is healthy and
 * has said all there is, so nothing comes that makes it right: 05464d5f4 began its stream
 * anew, which is no longer done.
 */

const asks = {
	'after refresh()': ({ watches }) => void watches.titles.refresh(),
	'after a command': ({ replica }) =>
		void replica
			.revalidate({ dependencies: ['todos'], models: [], relationships: [] })
			.catch(() => undefined)
};

for (const [when, ask] of Object.entries(asks)) {
	for (const [how, what] of [
		['partly', 'in part'],
		['failed', 'whole']
	]) {
		test(
			`a live query is ready again after one answer failed ${what} ${when}`,
			async () => {
				const page = sharedLists({ titles: { fields: ['title', 'done'] } });
				page.rows = rows('1', '2');
				page.show('titles');
				await page.scheduler.advance(SECOND);
				page.http = () => how;
				ask(page);
				await page.scheduler.advance(SECOND / 10);
				page.http = () => 'whole';
				await page.scheduler.advance(10 * MINUTE);
				right(page, 'titles');
			}
		);
	}
}

/*
 * 17 (new). Rows without a key, or without evidence, beside a live query whose stream is
 * dead. The silence rule leaves out lists of such rows, and an answer that says what the
 * dead stream does not is left: so refresh() shows what is wrong as `ready`, each time.
 */

for (const key of [false, true]) {
	test(
		`refresh() of a live query shows its rows ${key ? 'without evidence' : 'without a key'} beside one that is dead`,
		async () => {
			const page = unidentified({ key });
			page.show('fewer', true);
			await page.scheduler.advance(SECOND);
			page.show('more', true);
			await page.scheduler.advance(SECOND);
			const [fewer, more] = page.streams;
			// Row 3 comes and goes. What `more` says of the first arrives last, and it is its last.
			page.rows = ['1', '2', '3'];
			fewer();
			page.rows = ['1', '2'];
			fewer();
			page.rows = ['1', '2', '3'];
			more();
			page.rows = ['1', '2'];
			await page.scheduler.advance(MINUTE);
			for (let times = 0; times < 3; times += 1) {
				void page.watches.fewer.refresh();
				await page.scheduler.advance(MINUTE);
			}
			assert.deepEqual(page.shows('fewer'), { status: 'ready', rows: page.expected('fewer') });
		}
	);
}

/*
 * 18 (new where the state has both queries; with this query alone 05464d5f4 does it too).
 * Hydration leaves the lists that a stream brings, but not their rows without a key. So a
 * page that is gone to in the running application takes rows away from a live query.
 */

test(
	'a live query keeps its rows without a key when an older server state is taken in',
	async () => {
		const fields = { titles: ['name', 'title'], states: ['name', 'done'] };
		const page = unidentified({ key: false, fields });
		page.show('titles', true);
		await page.scheduler.advance(SECOND);
		const state = page.render('titles', 'states');
		page.rows = ['2', '3'];
		page.streams[0]();
		await page.scheduler.advance(SECOND);
		assert.equal(page.replica.hydrate(state, { protocolVersion: 1, ...state.scope }), true);
		await page.scheduler.advance(10 * MINUTE);
		assert.deepEqual(page.shows('titles'), { status: 'ready', rows: page.expected('titles') });
	}
);

/*
 * 19 (before, also on 05464d5f4). An answer that says that the user is another one now is
 * dropped unread if a frame came after its request, so the rows of the earlier user stay.
 * It is rarer there beside another live query, whose stream was then begun anew.
 */

test(
	'a live query does not show the rows of a user whom an answer says is gone',
	async () => {
		const { replica, scheduler, fetches, subscriptions } = scripted();
		const turn = () => new Promise((resolve) => setImmediate(resolve));
		const says = (revision, user, live) =>
			wireFrame({
				rows: [{ id: `of ${user}`, title: `title ${revision}` }],
				revision,
				indexesComparable: false,
				cacheScope: user,
				...(live && { operation: 'live:todos', live: { mode: 'snapshot', reset: true } })
			});
		const watch = replica.watch(Todos, {}, { live: true });
		watch.subscribe(() => undefined);
		await turn();
		fetches.shift().resolve(says('1', 'ada', false));
		await turn();
		subscriptions.at(-1).observer.next(says('1', 'ada', true));
		await scheduler.advance(SECOND);
		// Another window signs in as bob. The page asks with the new cookie, and a frame that
		// was on its way for ada arrives before the answer.
		void watch.refresh();
		await turn();
		subscriptions.at(-1).observer.next(says('2', 'ada', true));
		await turn();
		fetches.shift().resolve(says('1', 'bob', false));
		await scheduler.advance(MINUTE);
		assert.ok(!JSON.stringify(watch.get().data).includes('of ada'));
	}
);

/*
 * Round seven, of 622f298dd.
 *
 * 20 (new for this page, though 05464d5f4 does it on others). A query that was closed is
 * kept for half a minute, and with it where its last answer had which row. The live query
 * tells of a row that is gone, so nobody asks for the closed one again, and the state that
 * the page writes names a row that it does not have. `hydrate()` refuses that: a page that
 * loads again for a new version (js/src/sveltekit/lifecycle.ts) asks for everything. It
 * shows nothing wrong. Of 700 random pages 05464d5f4 refuses 44 and 622f298dd 75.
 */

test(
	'a page takes its own state back after a query was closed whose row is gone',
	finding('20: dehydrate() writes a state that hydrate() refuses'),
	async () => {
		const page = sharedLists(
			{ titles: { fields: ['title'] }, states: { fields: ['done'] } },
			{ mode: 'resumable' }
		);
		page.rows = rows('1', '2', '3');
		for (const name of ['titles', 'states']) {
			page.show(name, name === 'titles');
			await page.scheduler.advance(SECOND);
		}
		page.commit(remove('2'));
		await page.scheduler.advance(SECOND);
		page.watches.states.destroy();
		await page.scheduler.advance(SECOND);
		right(page, 'titles');
		const state = JSON.parse(JSON.stringify(page.replica.dehydrate()));
		const loaded = createDistributedReplica();
		assert.equal(loaded.hydrate(state, { protocolVersion: 1, ...state.scope }), true);
	}
);

/*
 * 21 (new: 05464d5f4 keeps the row). An answer that a command asked for is written over what
 * an open stream says. If its query had a stream with positions, and the command's own row
 * has moved them, it gets a revision of its own, later than all that was written since it was
 * asked for. So a row that came meanwhile goes until the next change: the open stream has
 * nothing more to say, and nobody doubts it, because the list counts as overtaken. While
 * the query is shown, its own stream has said the row too and the answer is dropped. Here
 * it was closed, as a dialog is that has sent its command.
 */

for (const [what, reads] of [
	['', () => ['todos']],
	[' without positions', undefined]
]) {
	test(
		`a live query${what} keeps a row that came before the answer to a command of a closed one`,
		finding('21: an answer that was asked for before a frame is written over it'),
		async () => {
			const page = sharedLists(
				{
					titles: { fields: ['title'], reads },
					states: { fields: ['done'], reads: () => ['todos'] }
				},
				{
					latency: (which, name) =>
						which === 'back' && name === 'states' ? 150 : which === 'wake' ? 5 : 10
				}
			);
			page.rows = rows('1', '2');
			for (const name of ['titles', 'states']) {
				page.show(name);
				await page.scheduler.advance(SECOND);
			}
			// The command has added row 3.
			page.commit(add('3'));
			void page.replica
				.revalidate({ dependencies: ['todos'], models: [], relationships: [] })
				.catch(() => undefined);
			await page.scheduler.advance(5);
			page.watches.states.destroy();
			// The service has read `states`. Somebody else adds row 4, and `titles` shows it.
			await page.scheduler.advance(10);
			page.commit(add('4'));
			await page.scheduler.advance(50);
			assert.equal(page.ids('titles'), '1,2,3,4');
			await page.scheduler.advance(10 * MINUTE);
			right(page, 'titles');
		}
	);
}

/*
 * 22 (new: 05464d5f4 shows what is there). A list that was left to an open stream is written
 * again once that stream is closed, in a microtask and with a revision of that moment. So it
 * is later than what was asked for in the same tick as the close, and that answer is not
 * shown: here refresh() shows the deleted row as `ready`, until somebody asks once more. The
 * stream has to be closed before it has told of two changes, which is rare; the same with
 * two streams that the service completes.
 */

for (const [what, reads] of [
	['', undefined],
	[' with positions', () => ['todos']]
]) {
	test(
		`refresh() of a query${what} shows that a row is gone if a live one is closed in the same tick`,
		finding('22: a list from before the request is written over its answer'),
		async () => {
			const page = sharedLists(
				{ titles: { fields: ['title'], reads }, states: { fields: ['done'], reads } },
				{
					latency: (which, name) =>
						which === 'frame' && name === 'states' ? 150 : which === 'wake' ? 5 : 15
				}
			);
			page.rows = rows('1', '2');
			page.show('titles', false);
			await page.scheduler.advance(SECOND);
			page.show('states');
			await page.scheduler.advance(SECOND);
			page.commit(add('3'));
			void page.watches.titles.refresh();
			await page.scheduler.advance(40);
			page.commit(remove('1'));
			await page.scheduler.advance(50);
			page.watches.states.destroy();
			void page.watches.titles.refresh();
			await page.scheduler.advance(10 * MINUTE);
			right(page, 'titles');
		}
	);
}
