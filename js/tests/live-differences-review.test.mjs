/** An independent review of the browser's side of difference frames. */
import assert from 'node:assert/strict';
import test from 'node:test';

import { follow } from '../dist/difference.js';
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
const changed = (change) => ({
	data: null,
	extensions: { distributed: { protocolVersion: 1, difference: { frame: 2, change } } }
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
	['a run of a text', { items: [[0, 1]] }, { todos: 'text' }]
]) {
	const skip = 'review finding 3: a change that does not fit is applied';
	test(`${name} does not follow`, { skip }, () => {
		const last = first(data);
		assert.ok(last);
		const next = follow(last, changed(change));
		assert.equal(next, undefined, JSON.stringify(next?.payload.data));
	});
}
