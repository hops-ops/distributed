// A match of more than two at Fathom Yard (ARMS-REQ-020, tasks/arms-1-match): what the client makes of the room's
// word, who stands with whom, and what a teammate or an onlooker is spared. No rendering or DOM.
import assert from 'node:assert/strict';
import test from 'node:test';

import {
	DUEL,
	Tally,
	FREE,
	FULL,
	TEAMS,
	UNDER_WAY,
	decides,
	felt,
	fightersOf,
	refusal,
	sideHealth,
	sideNames,
	standings,
	targetable,
	tieOf
} from '../src/mobpit/arms/match.ts';

const ANA = 1002,
	BEN = 1004,
	CAI = 1006,
	DEE = 1008,
	EVE = 1010;
/** A word as the room sends it (PitEvent::Duel): fighters in joining order with their side and health. */
const word = (mode, rows, { names = rows.map((r) => r[3] ?? ''), score = [0, 0], took = 2, phase = 2 } = {}) => ({
	phase,
	round: 1,
	mode,
	took,
	ms: 0,
	limit: 8,
	score: Uint8Array.from(score),
	names,
	fighters: rows.map(([entity, side, health = 100, , gone = false]) => ({ entity, side, health, gone }))
});

test('names come with a changed roster and are remembered for the words that leave them out', () => {
	const known = new Map();
	const first = fightersOf(
		word(TEAMS, [
			[ANA, 0, 100, 'Ana'],
			[BEN, 1, 100, 'Ben'],
			[CAI, 0, 100, 'Cai']
		]),
		known
	);
	assert.deepEqual(
		first.map((f) => f.name),
		['Ana', 'Ben', 'Cai']
	);
	const later = fightersOf(
		word(
			TEAMS,
			[
				[ANA, 0, 40],
				[BEN, 1, 0],
				[CAI, 0, 100]
			],
			{ names: [] }
		),
		known
	);
	assert.deepEqual(
		later.map((f) => [f.name, f.health]),
		[
			['Ana', 40],
			['Ben', 0],
			['Cai', 100]
		]
	);
});

test('sides are named and measured as the room counts them', () => {
	const known = new Map();
	const teams = fightersOf(
		word(TEAMS, [
			[ANA, 0, 80, 'Ana'],
			[BEN, 1, 30, 'Ben'],
			[CAI, 0, 40, 'Cai'],
			[DEE, 1, 0, 'Dee', true]
		]),
		known
	);
	assert.deepEqual(sideNames(TEAMS, teams), ['West · 2', 'East · 1'], 'a fighter who left is not counted');
	assert.deepEqual(sideHealth(TEAMS, teams), [60, 30]);
	const duel = fightersOf(
		word(DUEL, [
			[ANA, 0, 70, 'Ana'],
			[BEN, 1, 100, 'Ben']
		]),
		known
	);
	assert.deepEqual(
		[sideNames(DUEL, duel), sideHealth(DUEL, duel)],
		[
			['Ana', 'Ben'],
			[70, 100]
		]
	);
	const free = fightersOf(
		word(
			FREE,
			[
				[ANA, 0, 70, 'Ana'],
				[BEN, 1, 100, 'Ben'],
				[CAI, 2, 0, 'Cai']
			],
			{ score: [1, 2, 0] }
		),
		known
	);
	assert.deepEqual(sideNames(FREE, free), ['Ana', 'Ben', 'Cai']);
	// The board reads a free-for-all by rounds taken, then health; teams by end, the traveller's own first.
	assert.deepEqual(
		standings(FREE, free, [1, 2, 0], ANA).map((r) => r.name),
		['Ben', 'Ana', 'Cai']
	);
	assert.deepEqual(
		standings(TEAMS, teams, [0, 1], BEN).map((r) => r.name),
		['Ben', 'Ana', 'Cai', 'Dee']
	);
});

test('a teammate is never a target nor an assist candidate, and its rounds never suppress', () => {
	const f = fightersOf(
		word(
			TEAMS,
			[
				[ANA, 0],
				[BEN, 1],
				[CAI, 0],
				[DEE, 1]
			],
			{ names: ['Ana', 'Ben', 'Cai', 'Dee'] }
		),
		new Map()
	);
	assert.equal(tieOf(f, ANA, CAI), 'mate');
	assert.equal(tieOf(f, ANA, BEN), 'foe');
	assert.equal(tieOf(f, ANA, ANA), undefined, 'oneself');
	assert.equal(tieOf(f, ANA, EVE), undefined, 'not in the match');
	// The world's bodies as the client would offer them to its rounds and to assist (main.ts): Cai is left out.
	const offered = [ANA, BEN, CAI, DEE, EVE].filter((id) => id !== ANA && targetable(tieOf(f, ANA, id)));
	assert.deepEqual(offered, [BEN, DEE, EVE]);
	assert.deepEqual(felt('mate'), { crack: true, suppress: false });
	assert.deepEqual(felt('foe'), { crack: true, suppress: true });
	assert.deepEqual(felt(undefined), { crack: true, suppress: true }, 'outside a match, as before');
	// A free-for-all has no teammates.
	const free = fightersOf(
		word(
			FREE,
			[
				[ANA, 0],
				[BEN, 1],
				[CAI, 2]
			],
			{ score: [0, 0, 0] }
		),
		new Map()
	);
	assert.ok([BEN, CAI].every((id) => tieOf(free, ANA, id) === 'foe'));
});

test('an onlooker feels nothing of a match it only watches', () => {
	const f = fightersOf(
		word(
			DUEL,
			[
				[ANA, 0],
				[BEN, 1]
			],
			{ names: ['Ana', 'Ben'] }
		),
		new Map()
	);
	assert.equal(tieOf(f, EVE, ANA), 'apart');
	assert.deepEqual(felt('apart'), { crack: false, suppress: false });
	// And a fighter who left the match is a bystander again.
	const left = fightersOf(
		word(
			FREE,
			[
				[ANA, 0],
				[BEN, 1, 0, '', true],
				[CAI, 2]
			],
			{ names: ['Ana', 'Ben', 'Cai'], score: [0, 0, 0] }
		),
		new Map()
	);
	assert.equal(tieOf(left, BEN, ANA), 'apart');
	assert.equal(tieOf(left, ANA, BEN), undefined);
});

test('the winning hit is the down that leaves no other side standing', () => {
	const duel = fightersOf(
		word(
			DUEL,
			[
				[ANA, 0],
				[BEN, 1, 20]
			],
			{ names: ['Ana', 'Ben'] }
		),
		new Map()
	);
	assert.ok(decides(duel, ANA, BEN));
	const teams = fightersOf(
		word(
			TEAMS,
			[
				[ANA, 0],
				[BEN, 1, 20],
				[CAI, 0],
				[DEE, 1, 50]
			],
			{ names: ['a', 'b', 'c', 'd'] }
		),
		new Map()
	);
	assert.ok(!decides(teams, ANA, BEN), 'Dee still stands');
	const last = fightersOf(
		word(
			TEAMS,
			[
				[ANA, 0],
				[BEN, 1, 20],
				[CAI, 0, 0],
				[DEE, 1, 0]
			],
			{ names: ['a', 'b', 'c', 'd'] }
		),
		new Map()
	);
	assert.ok(decides(last, ANA, BEN) && decides(last, CAI, BEN), 'a fallen teammate still wins it for the team');
	assert.ok(!decides(last, EVE, BEN), 'an onlooker decides nothing');
});

test('a refused ask says why', () => {
	assert.match(refusal(FULL, 8), /full: 8 fighters/);
	assert.match(refusal(UNDER_WAY, 8), /under way/);
});

test('the match card counts pellet accuracy once across delayed hits, armour, penetration and serial reuse', () => {
	const t = new Tally();
	const body = { kind: 5, damage: 17, zone: 2 };
	assert.equal(t.accuracy, '—');
	t.fired(1023, 8);
	t.fired(1023, 8);
	t.wound(body, 1023, 4);
	t.wound({ ...body, damage: 0 }, 1023, 5);
	t.wound({ ...body, kind: 1 }, 1023, 6);
	t.wound({ ...body, zone: 1 }, 1023, 7);
	t.fired(1, 1);
	t.wound(body, 1023, 4);
	t.wound(body);
	assert.deepEqual([t.shots, t.hits, t.accuracy, t.heads, t.damage], [9, 2, '22%', 1, 68]);
	for (let i = 2; i <= 32; i++) t.fired(i, 1);
	t.fired(1023, 1);
	t.wound(body, 1023);
	assert.deepEqual([t.shots, t.hits, t.damage], [41, 3, 85]);
});
