import assert from 'node:assert/strict';
import test from 'node:test';
import { FieldPad } from '../src/mobpit/field-pad.ts';

const pad = (...keys) => ({
	id: 'standard pad', index: 0, connected: true, mapping: 'standard',
	buttons: Array.from({ length: 17 }, (_, button) => ({ pressed: keys.includes(button) }))
});

test('each field control has one action per press, including after a slide or diagonal', () => {
	const input = new FieldPad();
	const mappings = [[10, 'blast'], [12, 'ability'], [13, 'camera'], [14, 'previous'], [15, 'next']];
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
	assert.equal(input.read(pad(10), false), undefined);
	input.read(pad(), false);
	for (const [sample, blocked] of [[pad(10), true], [pad(12), true], [undefined, false],
		[{ ...pad(10), connected: false }, false], [{ ...pad(10), mapping: '' }, false],
		[{ ...pad(10), id: 'replacement' }, false], [{ ...pad(10), index: 1 }, false]]) {
		assert.equal(input.read(sample, blocked), undefined);
		assert.equal(input.read(pad(10), false), undefined);
		assert.equal(input.read(pad(), false), undefined);
		assert.equal(input.read(pad(10), false), 'blast');
		input.read(pad(), false);
	}
	input.reset();
	assert.equal(input.read(pad(10), false), undefined);
});

test('the left trigger makes a blast a demolition charge, and nothing by itself', () => {
	const input = new FieldPad();
	input.read(pad(), false);
	assert.equal(input.read(pad(6), false), undefined);
	assert.equal(input.read(pad(6, 10), false), 'demolish');
	assert.equal(input.read(pad(6, 10), false), undefined);
	// Letting go of the trigger first is not another press.
	assert.equal(input.read(pad(10), false), undefined);
	input.read(pad(), false);
	assert.equal(input.read(pad(10), false), 'blast');
	input.read(pad(), false);
	assert.equal(input.read(pad(6, 12), false), 'ability');
});

test('a menu press never casts, and confirming a pet does not jump on close', () => {
	const input = new FieldPad();
	input.read(pad(), false);
	assert.equal(input.read(pad(9), false), 'menu');
	assert.equal(input.read(pad(9), false, true), undefined);
	for (const [key, action] of [[12, 'up'], [13, 'down'], [14, 'left'], [15, 'right'], [1, 'back'], [0, 'accept']]) {
		input.read(pad(), false, true);
		assert.equal(input.read(pad(key), false, true), action);
		assert.equal(input.read(pad(key), false, true), undefined);
	}
	assert.equal(input.consumed, true);
	assert.equal(input.read(pad(0), false), undefined);
	assert.equal(input.consumed, true);
	input.read(pad(), false);
	assert.equal(input.consumed, false);
	assert.equal(input.read(pad(12), false), 'ability');
});
