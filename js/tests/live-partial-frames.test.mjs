/**
 * A live query of which a part fails: its frames have `data` and `errors`. Nobody can tell
 * whether the server would say the same again, so the page asks for what it lacks, and
 * waits longer each time. An answer takes the query over from its stream, which begins
 * anew. So ten minutes of this cost 24 requests and streams, or 44 if each delay is as
 * short as chance can have it, whatever the server says and however fast.
 */
import assert from 'node:assert/strict';
import test from 'node:test';

import { FAILED, TEN_MINUTES, WHOLE, incomplete, invalid, partly, served, whole } from './fixtures/shared-list.mjs';

/** With each delay as long as it can be, and as short. */
const DELAYS = [[() => 0, 24], [() => 1 - Number.EPSILON, 44]];

const few = (page, most, what = '') => {
	const [requests, streams] = page.cost();
	assert.ok(requests <= most && streams <= most, `${requests} requests, ${streams} streams ${what}`);
};

for (const mode of ['snapshot', 'resumable']) {
	for (const [what, http] of [['alike', partly], ['in full', whole]]) {
		for (const late of [[0, 0], [0, 3_000], [100, 200], [3_000, 0]]) {
			test(`what a ${mode} stream says failed is asked for after growing delays, answered ${what}, ${late} ms late`, async () => {
				for (const [random, most] of DELAYS) {
					const page = served({ a: { http, stream: partly, late } }, mode, random);
					const watch = page.show('a');
					await page.scheduler.advance(TEN_MINUTES);
					few(page, most);
					const { data, errors, status } = watch.get();
					assert.deepEqual([status, errors], ['error', FAILED]);
					assert.deepEqual(data.todos.at(-1), WHOLE[1], 'the row that came');
				}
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
	await page.scheduler.advance(TEN_MINUTES);
	assert.deepEqual(page.cost(), [1, 1], 'it lacks nothing any more');
});

test('a part that failed for a while comes without another frame', async () => {
	for (const mode of ['snapshot', 'resumable']) {
		for (const [random] of DELAYS) {
			const query = { http: whole, stream: whole, late: [100, 200] };
			const page = served({ a: query }, mode, random);
			const watch = page.show('a');
			await page.scheduler.advance(1_000);
			Object.assign(query, { http: partly, stream: partly });
			void page.commit([{ id: 'todo-1', title: 'edited' }, WHOLE[1]]);
			await page.scheduler.advance(5 * 60_000);
			assert.equal(watch.get().status, 'error');
			// Nothing is committed from now on.
			Object.assign(query, { http: whole, stream: whole });
			await page.scheduler.advance(31_000);
			assert.deepEqual([watch.get().status, watch.get().data.todos[0].title], ['ready', 'edited']);
		}
	}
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

test('a refresh asks at once, and has one stream begin', async () => {
	const query = { http: partly, stream: partly };
	const page = served({ a: query });
	const watch = page.show('a');
	await page.scheduler.advance(1_000);
	for (const turns of [1, 2, 3]) {
		const [requests, streams] = page.cost();
		await watch.refresh();
		assert.deepEqual(page.cost(), [requests + 1, streams + 1]);
		await page.scheduler.advance(TEN_MINUTES);
		few(page, turns * 25);
	}
	// So the page need not wait to find out that the failure is over.
	Object.assign(query, { http: whole, stream: whole });
	await watch.refresh();
	await page.scheduler.advance(0);
	assert.equal(watch.get().status, 'ready');
});

test('another view of it shows the same, and asks once more', async () => {
	const page = served({ a: { http: partly, stream: partly } });
	page.show('a');
	await page.scheduler.advance(1_000);
	const other = page.show('a', false);
	await page.scheduler.advance(0);
	assert.deepEqual(other.get().errors, FAILED);
	assert.deepEqual(page.cost(), [2, 2]);
});

/*
 * An answer to one query of a list may be what another lacks something after, and the
 * other way round. One that does not fail itself is asked for at once each time, which is
 * twice for each request for the one that fails, if that has a stream as well.
 */
test('queries of one list do not have each other asked for without end', async () => {
	const ANSWERS = [whole, partly, invalid];
	for (const mode of ['snapshot', 'resumable']) {
		for (const live of [false, true]) {
			for (const late of [[[0, 3_000], [100, 10]], [[100, 200], [100, 0]], [[10, 0], [0, 10]]]) {
				for (const answers of ANSWERS.flatMap((a) => ANSWERS.flatMap((b) => ANSWERS.flatMap((c) => ANSWERS.map((d) => [a, b, c, d]))))) {
					for (const [random, most] of DELAYS) {
						const [aHttp, aStream, bHttp, bStream] = answers;
						if (!live && bStream !== whole) continue;
						const page = served(
							{
								a: { http: aHttp, stream: aStream, late: late[0] },
								b: { http: bHttp, stream: bStream, late: late[1], field: 'done' }
							},
							mode,
							random
						);
						page.show('a');
						page.show('b', live);
						await page.scheduler.advance(TEN_MINUTES);
						few(page, 3 * most, `${mode} ${live} ${late} ${answers.map(({ name }) => name)}`);
					}
				}
			}
		}
	}
});

test('nor do they if each answer partly fails, and each frame is whole', async () => {
	for (const [random, most] of DELAYS) {
		const answers = { http: partly, stream: whole };
		const page = served(
			{ a: { ...answers, late: [0, 10] }, b: { ...answers, late: [10, 0], field: 'done' } },
			'resumable',
			random
		);
		const watches = [page.show('a'), page.show('b')];
		await page.scheduler.advance(5_000);
		void page.commit([...WHOLE, { id: 'todo-3', title: 'three' }]);
		await page.scheduler.advance(TEN_MINUTES);
		few(page, 2 * most);
		for (const watch of watches) assert.equal(watch.get().data.todos.length, 3);
	}
});

/* A frame that the page cannot take in counts as one of which a part failed. */

for (const mode of ['snapshot', 'resumable']) {
	for (const [what, stream] of [
		['first frame is invalid', invalid],
		['first frame lacks what it must say', incomplete],
		['second frame is invalid', (options) => [whole(options), invalid(options)]],
		['second frame lacks what it must say', (options) => [whole(options), incomplete(options)]],
		['first frame partly fails and second is invalid', (options) => [partly(options), invalid(options)]]
	]) {
		for (const late of [[0, 0], [0, 3_000], [100, 200], [10, 100], [3_000, 0]]) {
			test(`a ${mode} stream whose ${what} begins anew after growing delays, ${late} ms late`, async () => {
				for (const [random, most] of DELAYS) {
					const page = served({ a: { http: whole, stream, late } }, mode, random);
					const watch = page.show('a');
					await page.scheduler.advance(TEN_MINUTES);
					few(page, most);
					assert.equal(watch.get().live, 'error');
				}
			});
		}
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
