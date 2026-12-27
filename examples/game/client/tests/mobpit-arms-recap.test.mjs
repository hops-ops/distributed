// The card after a fall (ARMS-REQ-008, tasks/arms-1-impact): tallied from the
// room's own gunfire events, with no Babylon and no request of its own.
import assert from 'node:assert/strict';
import test from 'node:test';

import { Recap, bearingOf, recapLines } from '../src/mobpit/arms/recap.ts';
import { SLOT_IDS } from '../src/mobpit/arms/loadouts.ts';

const PLAYER = 5,
	WALKER = 4,
	SOLID = 1;
const ME = 1007,
	ANA = 1009,
	BEA = 1011;
/** A Gunfire event as the room sends it (PitEvent::Gunfire, ArmsHit), with only what the card reads filled in properly. */
const fire = (by, slot, [x, y, z], hits) => ({
	by,
	slot,
	shot: 1,
	x,
	y,
	z,
	mag: 0,
	reserve: 0,
	hits: hits.map(([kind, target, damage, down = false, zone = 0], round) => ({
		round,
		kind,
		target,
		damage,
		down,
		zone,
		material: kind === PLAYER ? 5 : 0,
		x: 0,
		y: 0,
		z: 0,
		nx: 0,
		ny: 0,
		nz: 0
	}))
});

test('recap_matches_the_room_events', () => {
	const recap = new Recap();
	const at = { x: 10, y: 20, z: 1.5 };
	const names = new Map([
		[ANA, 'Ana'],
		[BEA, 'Bea']
	]);
	const name = (e) => names.get(e);
	// A round of the room's events, in order: exchanges with Ana, a stray from Bea, misses and a wall.
	const events = [
		fire(
			ME,
			SLOT_IDS.indexOf('assault'),
			[10, 20, 1.5],
			[
				[PLAYER, ANA, 18],
				[PLAYER, ANA, 18],
				[SOLID, 0, 0]
			]
		),
		fire(ANA, SLOT_IDS.indexOf('rifle'), [40, 60, 1.6], [[PLAYER, ME, 34]]),
		fire(BEA, SLOT_IDS.indexOf('pistol'), [12, 18, 1.5], [[PLAYER, ME, 9]]),
		fire(
			ME,
			SLOT_IDS.indexOf('assault'),
			[10, 20, 1.5],
			[
				[PLAYER, BEA, 18],
				[WALKER, 33, 25]
			]
		),
		fire(ANA, SLOT_IDS.indexOf('rifle'), [40, 60, 1.6], [[SOLID, 0, 0]]),
		fire(ME, SLOT_IDS.indexOf('assault'), [10, 20, 1.5], [[PLAYER, ANA, 12]]),
		// Ana's shot to the head brings the traveller down.
		fire(ANA, SLOT_IDS.indexOf('rifle'), [40, 60, 1.6], [[PLAYER, ME, 57, true, 1]])
	];
	const cards = events.map((e) => recap.heard(e, ME, at, name, 1000));
	assert.deepEqual(
		cards.slice(0, -1),
		[undefined, undefined, undefined, undefined, undefined, undefined],
		'no card before the fall'
	);
	const card = cards.at(-1);
	assert.ok(card);
	// What the room said, tallied by hand from the events above.
	assert.equal(card.by, ANA);
	assert.equal(card.name, 'Ana');
	assert.equal(card.id, 'rifle');
	assert.equal(card.weapon, 'DW Fathom');
	assert.deepEqual(card.from, { x: 40, y: 60, z: 1.6 });
	assert.ok(Math.abs(card.distance - Math.hypot(30, 40, 0.1)) < 1e-9);
	assert.ok(
		Math.abs(card.bearing - (Math.atan2(30, 40) * 180) / Math.PI) < 1e-9,
		'the bearing is from the fallen to the shooter, clockwise from north'
	);
	assert.equal(card.dealt, 18 + 18 + 12, 'the damage dealt to that shooter only, in this life');
	assert.equal(card.taken, 34 + 57, 'the damage taken from that shooter only');
	assert.equal(card.hits, 2);
	assert.equal(card.head, true);
	assert.equal(recap.shown, 1000);
	const lines = recapLines(card);
	assert.equal(lines.who, 'Ana');
	assert.equal(lines.how, 'DW Fathom · to the head');
	assert.equal(lines.where, '50 m NE (37°)');
	assert.equal(lines.damage, 'You dealt 48 · took 91 in 2 hits');
	// Another round from the room after the fall does not change the card.
	recap.heard(fire(BEA, SLOT_IDS.indexOf('pistol'), [12, 18, 1.5], [[PLAYER, ME, 9, true]]), ME, at, name, 1100);
	assert.equal(recap.card.by, ANA);
	// A new round: a new life and no card; the old tallies are gone.
	recap.life();
	assert.equal(recap.card, undefined);
	const next = recap.heard(
		fire(BEA, SLOT_IDS.indexOf('pistol'), [10, 10, 1.5], [[PLAYER, ME, 100, true]]),
		ME,
		at,
		name,
		2000
	);
	assert.deepEqual(
		[next.name, next.dealt, next.taken, Math.round(next.distance), Math.round(next.bearing)],
		['Bea', 0, 100, 10, 180]
	);
});

test('the card ignores what others do to each other and what the traveller does to themselves', () => {
	const recap = new Recap();
	const at = { x: 0, y: 0, z: 0 };
	assert.equal(recap.heard(fire(ANA, 4, [5, 0, 0], [[PLAYER, BEA, 100, true]]), ME, at), undefined);
	assert.equal(recap.heard(fire(ME, 4, [0, 0, 0], [[PLAYER, ME, 100, true]]), ME, at), undefined);
	const card = recap.heard(fire(BEA, 4, [0, -7, 0], [[PLAYER, ME, 100, true]]), ME, at);
	assert.equal(card.name, 'Someone', 'an unknown name still makes a card');
	assert.deepEqual([card.dealt, card.taken, Math.round(card.bearing), card.distance], [0, 100, 180, 7]);
});

test('bearings run clockwise from north', () => {
	assert.deepEqual(
		[
			[0, 1],
			[1, 0],
			[0, -1],
			[-1, 0]
		].map(([e, n]) => Math.round(bearingOf(e, n))),
		[0, 90, 180, 270]
	);
});
