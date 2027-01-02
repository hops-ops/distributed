import assert from 'node:assert/strict';
import test from 'node:test';
import { padCharge } from '../src/mobpit/charges.ts';
import { FieldPad } from '../src/mobpit/field-pad.ts';

const pad = (...keys) => ({
	id: 'standard pad', index: 0, connected: true, mapping: 'standard',
	buttons: Array.from({ length: 17 }, (_, button) => ({ pressed: keys.includes(button) }))
});

test('each field control has one action per press, including after a slide or diagonal', () => {
	const input = new FieldPad();
	const mappings = [[12, 'ability'], [13, 'camera'], [14, 'previous'], [15, 'next']];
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

test('the left trigger turns an ability into a demolition charge, and the left stick sets nothing off', () => {
	const trigger = (value) => ({ buttons: Array.from({ length: 17 }, (_, i) => ({ value: i === 6 ? value : 0 })) });
	for (const [action, value, charge] of [['ability', 0, false], ['ability', 0.4, false], ['ability', 1, 'bomb'],
		['camera', 1, false], [undefined, 1, false]]) {
		assert.equal(padCharge(action, trigger(value)), charge, `${action} at ${value}`);
	}
	const input = new FieldPad();
	input.read(pad(), false);
	assert.equal(input.read(pad(10), false), undefined);
});

test('holstering a weapon with Up and resuming or replacing a pad cannot order the pet', () => {
	const input = new FieldPad();
	assert.equal(input.read(pad(12), false), undefined);
	input.read(pad(), false);
	for (const [sample, blocked] of [[pad(12), true], [undefined, false],
		[{ ...pad(12), connected: false }, false], [{ ...pad(12), mapping: '' }, false],
		[{ ...pad(12), id: 'replacement' }, false], [{ ...pad(12), index: 1 }, false]]) {
		assert.equal(input.read(sample, blocked), undefined);
		assert.equal(input.read(pad(12), false), undefined);
		assert.equal(input.read(pad(), false), undefined);
		assert.equal(input.read(pad(12), false), 'ability');
		input.read(pad(), false);
	}
	input.reset();
	assert.equal(input.read(pad(12), false), undefined);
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
