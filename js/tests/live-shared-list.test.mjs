/**
 * Queries of one list, each asked for by itself. In snapshot mode nothing says which of
 * two results is the later one, except that a stream which begins after an answer does.
 */
import assert from 'node:assert/strict';
import test from 'node:test';

import { TEN_MINUTES, served, whole } from './fixtures/shared-list.mjs';

const ids = (watch) => watch.get().data.todos.map(({ id }) => id);
const row = (at) => ({ id: `todo-${at}`, title: `title ${at}` });
const rows = (to) => Array.from({ length: to }, (_, at) => row(at + 1));

for (const mode of ['snapshot', 'resumable']) {
	for (const live of [false, true]) {
		for (const late of [[0, 0], [100, 10], [10, 3_000]]) {
			test(`a live query shows each new row beside ${live ? 'a live' : 'another'} query of the list that was shown later, ${mode}, ${late} ms late`, async () => {
				const page = served(
					{ a: { http: whole, stream: whole, late }, b: { http: whole, stream: whole, late, field: 'done' } },
					mode
				);
				const first = page.show('a');
				await page.scheduler.advance(10_000);
				const second = page.show('b', live);
				await page.scheduler.advance(10_000);
				const [requests, streams] = page.cost();
				for (const to of [3, 4, 5]) {
					void page.commit(rows(to));
					await page.scheduler.advance(10_000);
					for (const watch of [first, second]) {
						assert.deepEqual(ids(watch), rows(to).map(({ id }) => id));
						assert.equal(watch.get().status, 'ready');
					}
				}
				await page.scheduler.advance(TEN_MINUTES);
				// For each row, the query that lacks a field of it asks for that. Its answer may
				// have the other one's stream begin anew, when that has its next row.
				const cost = page.cost();
				assert.ok(cost[0] - requests <= 3 && cost[1] - streams <= 3, `${requests} ${streams} ${cost}`);
			});
		}
	}
}

for (const live of [false, true]) {
	test(`${live ? 'live queries' : 'a live query and another'} that do not agree on the list begin one stream for each frame`, async () => {
		const without = ({ rows, ...options }) => whole({ rows: rows.slice(0, -1), ...options });
		const page = served({ a: { http: whole, stream: whole }, b: { http: without, stream: without, field: 'done' } });
		page.show('a');
		page.show('b', live);
		await page.scheduler.advance(TEN_MINUTES);
		for (const to of [3, 4, 5]) {
			const [requests, streams] = page.cost();
			await page.commit(rows(to));
			await page.scheduler.advance(TEN_MINUTES);
			const cost = page.cost();
			assert.ok(cost[0] - requests <= 1 && cost[1] - streams <= 1, `${requests} ${streams} ${cost}`);
		}
	});
}
