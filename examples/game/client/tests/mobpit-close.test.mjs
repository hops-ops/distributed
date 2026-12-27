import assert from 'node:assert/strict';
import test from 'node:test';
import { CloseStrike } from '../src/mobpit/arms/close.ts';
import { useWorld } from '../src/mobpit/arms/sight.ts';

const eye = { x: 0, y: 1.5, z: 0 };
const target = { x: 2.8, y: 0, z: 0, height: 1.74, radius: 0.3, key: 'foe' };

test('a closing strike steers ordinary sprint inputs, carries at most two metres and strikes once', () => {
	const attack = new CloseStrike();
	attack.begin(0, eye, 0, [target]);
	assert.deepEqual(attack.advance(0.03, eye, 0, [target], false), { strike: false, stick: { mx: 127, my: 0 } });
	assert.equal(attack.advance(0.14, { ...eye, x: 0.4 }, 0, [target], true).strike, false);
	assert.deepEqual(attack.advance(0.37, { ...eye, x: 1.92 }, 0, [target], false), { strike: true });
	assert.deepEqual(attack.advance(0.41, eye, 0, [target], false), { strike: false });
	attack.begin(0.52, eye, 0, [target]);
	assert.deepEqual(attack.advance(0.55, eye, 0, [target], false), { strike: false });
});

test('the nearest visible opponent in front wins, with no pull through a wall or when the target disappears', () => {
	const attack = new CloseStrike();
	const other = { ...target, x: 1.7, z: 0.9, key: 'closer' };
	attack.begin(0, eye, 0, [target, other, { ...target, x: -1 }]);
	assert.ok(attack.advance(0.04, eye, 0, [target, other], false).stick.my > 0);
	assert.deepEqual(attack.advance(0.13, eye, 0, [target], true), { strike: true });
	useWorld(() => 0.5);
	try {
		attack.begin(1, eye, 0, [target]);
		assert.deepEqual(attack.advance(1.04, eye, 0, [target], false), { strike: false });
	} finally {
		useWorld(undefined);
	}
	attack.begin(2, eye, 0, [
		{ ...target, x: 3.01 },
		{ ...target, x: 0, z: 1 }
	]);
	assert.deepEqual(attack.advance(2.04, eye, 0, [target], false), { strike: false });
});
