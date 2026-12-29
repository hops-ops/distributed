import assert from 'node:assert/strict';
import test from 'node:test';
import { DEFENSE_LIFT, defenseSheet, hitLook, HIT_PLAY, meleeSheet, mobHitLift, swingingMelee } from '../src/mobpit/hits.ts';

test('melee sheets follow the replicated combo and damage, not a local guess', () => {
	assert.equal(meleeSheet(1, 34), 'blade');
	assert.equal(meleeSheet(2, 34), 'blade');
	assert.equal(meleeSheet(3, 34), 'heavy');
	assert.equal(meleeSheet(undefined, 34), 'blade');
});

test('block and parry sheets come from the replicated defense byte', () => {
	assert.equal(defenseSheet(3), 'block');
	assert.equal(defenseSheet(4), 'parry');
	assert.equal(defenseSheet(1), undefined);
	assert.equal(defenseSheet(5), undefined);
});

test('a mob HP drop is melee when a nearby player still has swing or combo', () => {
	const victim = { rx: 1, ry: 0, x: 4, y: 4 };
	const idle = [{ kind: 'player', swing: 0, combo: 0, rx: 1, ry: 0, x: 4.4, y: 4 }];
	const chained = [{ kind: 'player', swing: 0, combo: 1, rx: 1, ry: 0, x: 4.4, y: 4 }];
	const swinging = [{ kind: 'player', swing: 6, combo: 3, rx: 1, ry: 0, x: 4.4, y: 4 }];
	assert.equal(swingingMelee(idle, victim, 40, 3), undefined);
	assert.equal(swingingMelee(chained, victim, 40, 3)?.combo, 1);
	assert.equal(swingingMelee(swinging, victim, 40, 3)?.combo, 3);
	assert.equal(swingingMelee(swinging, { ...victim, x: 20 }, 40, 3), undefined);
});

test('hit cards sit on the struck body, below the health bar', () => {
	assert.equal(mobHitLift(1), 0.9 * 0.55);
	assert.equal(mobHitLift(4), 2.8 * 0.55);
	assert.ok(mobHitLift(1) < 0.9);
	assert.ok(DEFENSE_LIFT > 1.6 && DEFENSE_LIFT < 2.0);
});

test('each combat sheet has a short play window', () => {
	assert.deepEqual(hitLook('parry'), { kind: 'hit', sheet: 1 });
	assert.deepEqual(hitLook('heavy'), { kind: 'hit', sheet: 0 });
	assert.deepEqual(hitLook('block'), { kind: 'hit', sheet: 1 });
	assert.equal(Object.keys(HIT_PLAY).length, 4);
	for (const play of Object.values(HIT_PLAY)) {
		assert.ok(play.ms >= 300 && play.ms <= 700);
		assert.ok(play.size >= 0.7 && play.size <= 1.0);
	}
});
