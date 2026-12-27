import assert from 'node:assert/strict';
import test from 'node:test';
import { FieldPad } from '../src/mobpit/field-pad.ts';

const pad = (...keys) => ({
	id: 'standard pad', index: 0, connected: true, mapping: 'standard',
	buttons: Array.from({ length: 17 }, (_, button) => ({ pressed: keys.includes(button) }))
});

test('each field control has one action per press, including after a slide or diagonal', () => {
	const input = new FieldPad();
	const mappings = [[12, 'blast'], [13, 'ability'], [14, 'previous'], [15, 'next'], [10, 'camera']];
	for (const [key, action] of mappings) {
		assert.equal(input.read(pad(), false), undefined);
		assert.equal(input.read(pad(key), false), action);
		assert.equal(input.read(pad(key), false), undefined);
		for (const [other] of mappings) {
			if (other === key) continue;
			assert.equal(input.read(pad(key, other), false), undefined);
			assert.equal(input.read(pad(other), false), undefined);
			input.read(pad(), false);
			assert.equal(input.read(pad(key, other), false), undefined);
			assert.equal(input.read(pad(key), false), undefined);
		}
	}
});

test('holstering a weapon with Up and resuming or replacing a pad cannot trigger a charge', () => {
	const input = new FieldPad();
	assert.equal(input.read(pad(12), false), undefined);
	input.read(pad(), false);
	for (const [sample, blocked] of [[pad(12), true], [pad(13), true], [undefined, false],
		[{ ...pad(12), connected: false }, false], [{ ...pad(12), mapping: '' }, false],
		[{ ...pad(12), id: 'replacement' }, false], [{ ...pad(12), index: 1 }, false]]) {
		assert.equal(input.read(sample, blocked), undefined);
		assert.equal(input.read(pad(12), false), undefined);
		assert.equal(input.read(pad(), false), undefined);
		assert.equal(input.read(pad(12), false), 'blast');
		input.read(pad(), false);
	}
	input.reset();
	assert.equal(input.read(pad(12), false), undefined);
});
