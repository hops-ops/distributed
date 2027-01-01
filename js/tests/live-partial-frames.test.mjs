/**
 * A live query of which a part fails: its frames have `data` and `errors`. The server
 * says the same to whoever asks it again, so the page asks nobody and waits for the
 * next frame. Ten minutes at a server where nothing changes cost one request and one
 * stream, and each `refresh()` one more of both.
 */
import assert from 'node:assert/strict';
import test from 'node:test';

import { createDistributedReplica } from '../dist/replica/index.js';
import { FakeScheduler } from './fixtures/game-harness.mjs';
import { Todos, wireFrame } from './fixtures/replica-todos.mjs';

const TEN_MINUTES = 600_000;
const WHOLE = [{ id: 'todo-1', title: 'one' }, { id: 'todo-2', title: 'two' }];
const PARTLY = [{ id: 'todo-1', title: null }, { id: 'todo-2', title: 'two' }];
const FAILED = [{ message: 'the title failed', path: ['todos', 0, 'title'] }];

const operation = (name) => ({
	...Todos,
	id: `query:${name}`,
	protocol: { ...Todos.protocol, operation: `query:${name}` },
	live: { ...Todos.live, id: `live:${name}` }
});

const whole = (options) => wireFrame({ rows: WHOLE, ...options });
const partly = (options) => ({ ...wireFrame({ rows: PARTLY, ...options }), errors: FAILED });
/** It lists rows that it says failed altogether. */
const invalid = (options) => ({ ...whole(options), errors: [{ message: 'something failed' }] });

/**
 * A page at a server that answers requests for a query with `http`, and its streams with
 * `stream`, each so many milliseconds `late`.
 */
function served(queries, mode = 'snapshot') {
	const scheduler = new FakeScheduler();
	const page = { scheduler, requests: [], streams: [], position: 1 };
	const comparable = mode === 'resumable';
	const after = (ms) =>
		new Promise((resolve) => (ms > 0 ? scheduler.setTimeout(resolve, ms) : setImmediate(resolve)));
	const options = (id) => ({
		operation: id,
		position: String(page.position),
		snapshotScope: `snapshot:${id.split(':')[1]}`,
		indexesComparable: comparable
	});
	page.replica = createDistributedReplica({
		scheduler,
		random: () => 0,
		transport: {
			async fetch({ artifact: { id } }) {
				page.requests.push(id);
				// A page that never comes to rest is stopped here.
				if (page.requests.length > 500) return new Promise(() => undefined);
				const { http, late: [ms] = [0, 0] } = queries[id.slice('query:'.length)];
				await after(ms);
				return http(options(id));
			},
			subscribe({ operationId: id }, observer) {
				const stream = { id, observer, open: true };
				page.streams.push(stream);
				const query = queries[id.slice('live:'.length)];
				const { late: [, ms] = [0, 0] } = query;
				stream.push = async () => {
					await after(ms);
					const frame = query.stream({ ...options(id), live: { mode, reset: true } });
					if (stream.open) observer.next(frame);
				};
				void stream.push();
				return () => (stream.open = false);
			}
		}
	});
	page.show = (name, live = true) => {
		const watch = page.replica.watch(operation(name), {}, { live });
		watch.subscribe(() => undefined);
		return watch;
	};
	page.cost = () => [page.requests.length, page.streams.length];
	return page;
}

for (const mode of ['snapshot', 'resumable']) {
	for (const [what, http] of [['alike', partly], ['in full', whole]]) {
		// The second has a stream begin every three seconds, if the page asks again.
		for (const late of [[0, 0], [0, 3_000], [100, 200], [3_000, 0]]) {
			test(`a ${mode} stream that partly fails is one stream, requests answered ${what}, ${late} ms late`, async () => {
				const page = served({ a: { http, stream: partly, late } }, mode);
				const watch = page.show('a');
				await page.scheduler.advance(TEN_MINUTES);
				assert.deepEqual(page.cost(), [1, 1]);
				const { data, errors, status, live, fetching } = watch.get();
				assert.deepEqual([status, live, fetching], ['error', 'active', false]);
				assert.deepEqual(errors, FAILED);
				assert.deepEqual(data.todos.at(-1), WHOLE[1], 'the row that came');
			});
		}
	}
}

test('its next frame is shown, and ends the errors', async () => {
	const query = { http: partly, stream: partly };
	const page = served({ a: query });
	const watch = page.show('a');
	await page.scheduler.advance(1_000);
	query.stream = whole;
	page.position = 2;
	await page.streams[0].push();
	assert.deepEqual(watch.get().data.todos, WHOLE);
	assert.deepEqual([watch.get().status, watch.get().errors], ['ready', []]);
	query.stream = partly;
	page.position = 3;
	await page.streams[0].push();
	await page.scheduler.advance(TEN_MINUTES);
	assert.deepEqual(watch.get().errors, FAILED);
	assert.deepEqual(page.cost(), [1, 1]);
});

test('once a frame is whole again, the query asks by itself for what it lacks', async () => {
	const query = { http: whole, stream: partly };
	const page = served({ a: query, b: { http: partly } });
	const watch = page.show('a');
	await page.scheduler.advance(1_000);
	query.stream = whole;
	page.position = 2;
	await page.streams[0].push();
	const asked = () => page.requests.filter((id) => id === 'query:a').length;
	assert.equal(asked(), 1);
	// The answer to another query takes the title from the list of both.
	page.position = 3;
	await page.show('b', false).refresh();
	await page.scheduler.advance(TEN_MINUTES);
	assert.equal(asked(), 2);
	assert.deepEqual([watch.get().status, watch.get().data.todos], ['ready', WHOLE]);
});

test('a refresh asks once, and has one stream begin', async () => {
	const query = { http: partly, stream: partly };
	const page = served({ a: query });
	const watch = page.show('a');
	await page.scheduler.advance(1_000);
	for (const turns of [1, 2, 3]) {
		await watch.refresh();
		await page.scheduler.advance(TEN_MINUTES);
		assert.deepEqual(page.cost(), [1 + turns, 1 + turns]);
	}
	// So the page can find out that the failure is over.
	Object.assign(query, { http: whole, stream: whole });
	await watch.refresh();
	await page.scheduler.advance(1_000);
	assert.equal(watch.get().status, 'ready');
});

test('another view of it shows the same, and asks for nothing while the stream is there', async () => {
	const page = served({ a: { http: partly, stream: partly } });
	page.show('a');
	await page.scheduler.advance(1_000);
	const other = page.show('a', false);
	await page.scheduler.advance(1_000);
	assert.deepEqual(other.get().errors, FAILED);
	assert.deepEqual(page.cost(), [1, 1]);
	// The server has ended it: only requests tell of the query from now on.
	page.streams[0].observer.complete();
	await page.scheduler.advance(1_000);
	assert.deepEqual(page.cost(), [2, 1]);
	page.show('a', false);
	await page.scheduler.advance(1_000);
	assert.deepEqual(page.cost(), [3, 1]);
});

test('nor are queries of the same list asked for again and again', async () => {
	for (const mode of ['snapshot', 'resumable']) {
		for (const live of [false, true]) {
			for (const http of [partly, whole]) {
				for (const late of [[0, 0], [0, 3_000], [100, 0], [1_000, 1_000]]) {
					const page = served(
						{
							a: { http: whole, stream: partly, late: [0, 3_000] },
							b: { http, stream: whole, late }
						},
						mode
					);
					page.show('a');
					page.show('b', live);
					await page.scheduler.advance(TEN_MINUTES);
					const [requests, streams] = page.cost();
					const what = `${requests} requests, ${streams} streams: ${mode} ${live} ${http.name} ${late}`;
					assert.ok(requests <= 4 && streams <= 3, what);
				}
			}
		}
	}
});

/* A frame that the page cannot take in is asked about once, if the stream had begun well. */

for (const mode of ['snapshot', 'resumable']) {
	for (const late of [[0, 0], [0, 3_000], [100, 200], [3_000, 0]]) {
		test(`a ${mode} stream whose first frame is invalid is not begun anew with it, ${late} ms late`, async () => {
			const page = served({ a: { http: whole, stream: invalid, late } }, mode);
			const watch = page.show('a');
			await page.scheduler.advance(TEN_MINUTES);
			const [requests, streams] = page.cost();
			// An answer after the frame takes the query over from the stream, once.
			assert.ok(requests === 1 && streams <= 2, `${requests} requests, ${streams} streams`);
			assert.equal(watch.get().live, 'error');
			assert.match(watch.get().errors[0].message, /Invalid Distributed GraphQL protocol envelope/);
		});
	}
}

test('one whose later frame is invalid begins anew, once', async () => {
	const query = { http: whole, stream: whole };
	const page = served({ a: query }, 'resumable');
	const watch = page.show('a');
	await page.scheduler.advance(1_000);
	const [requests, streams] = page.cost();
	query.stream = invalid;
	page.position = 2;
	await page.streams.at(-1).push();
	query.stream = whole;
	await page.scheduler.advance(TEN_MINUTES);
	assert.deepEqual(watch.get().data.todos, WHOLE);
	assert.deepEqual([watch.get().status, watch.get().live], ['ready', 'active']);
	assert.deepEqual(page.cost(), [requests + 1, streams + 1]);
});
