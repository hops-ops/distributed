import assert from 'node:assert/strict';
import test from 'node:test';
import { FightAudio, fightSoundEvents, placeFightSound } from '../src/mobpit/sparring/fight-audio.ts';

const state = (changes = {}) => ({
	tick: 10, lead: null, armed: false, action: ['Ready', 'Ready'], age: [3, 3],
	cue: [null, null], active: [null, null], health: [100, 100],
	event: { serial: 0, tick: 0, who: 0, kind: 'None', action: 'Ready', points: 0 }, ...changes
});
const hit = (kind, action, who, points = 0, changes = {}) => state({
	event: { serial: 1, tick: 10, who, kind, action, points }, ...changes
});

test('confirmed face and body strikes use the receiver and a strong hit adds a pain voice', () => {
	assert.deepEqual(fightSoundEvents(state({ tick: 9 }), hit('Landed', 'Jab', 0, 7)), [
		{ name: 'fightFace', side: 1, part: 'face', kind: 0, level: 0.72, tick: 10 }
	]);
	const chain = [['Jab', 7], ['Cross', 9], ['Hook', 13]].map(([move, points]) =>
		fightSoundEvents(undefined, hit('Landed', move, 0, points))[0]);
	assert.deepEqual(chain.map(e => e.kind), [0, 1, 2]);
	assert.ok(chain[0].level < chain[1].level && chain[1].level < chain[2].level);
	const events = fightSoundEvents(undefined, hit('Landed', 'Knee', 1, 13));
	assert.deepEqual(events.map(e => [e.name, e.side, e.part]), [
		['fightBody', 0, 'chest'], ['fightHurt', 0, 'face']
	]);
	const heavy = fightSoundEvents(undefined, hit('Landed', 'Uppercut', 1, 16));
	assert.deepEqual(heavy.map(e => e.kind), [2, 2]);
});

test('blocks and parries reference the defender despite different feedback ownership', () => {
	for (const [kind, who] of [['Blocked', 0], ['Parried', 1]]) {
		const [event] = fightSoundEvents(undefined, hit(kind, 'Cross', who, 2));
		assert.deepEqual([event.name, event.side, event.part], ['fightBlock', 1, 'hands']);
	}
	for (const [kind, who] of [['Missed', 0], ['Evaded', 1]]) {
		const [event] = fightSoundEvents(undefined, hit(kind, 'Hook', who));
		assert.deepEqual([event.name, event.side], ['fightCloth', 0]);
	}
});

test('throws sound on the landing, a reversal on the grip, and a whip on the release', () => {
	const counter = hit('Reversed', 'Shoulder', 1);
	assert.equal(fightSoundEvents(undefined, counter)[0].name, 'fightCloth');
	const landing = hit('Landed', 'Reap', 1, 20, { tick: 35,
		event: { serial: 2, tick: 35, who: 1, action: 'Reap', kind: 'Landed', points: 20 } });
	assert.deepEqual(fightSoundEvents(counter, landing).map(e => [e.name, e.side, e.part]), [
		['fightFloor', 0, 'hips'], ['fightHurt', 0, 'face']
	]);
	assert.equal(fightSoundEvents(undefined, hit('Landed', 'Whip', 0))[0].name, 'fightCloth');
	assert.equal(fightSoundEvents(undefined, hit('Landed', 'Sprawl', 0, 6))[0].name, 'fightFloor');
	assert.equal(fightSoundEvents(undefined, hit('Held', 'Double', 0)).length, 0);
});

test('effort plays once just before contact, and only the lead during a pair', () => {
	const jab = state({ action: ['Jab', 'Ready'], age: [4, 3], cue: [7, null] });
	assert.deepEqual(fightSoundEvents(undefined, jab).map(e => [e.name, e.side]), [['fightEffort', 0]]);
	assert.deepEqual(fightSoundEvents(jab, { ...jab, tick: 11, age: [5, 4] }), []);
	assert.deepEqual(fightSoundEvents(jab, jab), []);
	assert.deepEqual(fightSoundEvents(undefined, { ...jab, age: [7, 4] }), []);
	const lift = state({ action: ['Lift', 'Ready'], age: [8, 3], cue: [12, null] });
	const kick = state({ tick: 15, lead: 0, action: ['Kick', 'Kick'], age: [1, 1], active: [[5, 5], [5, 5]] });
	assert.equal(fightSoundEvents(undefined, lift).length, 1);
	assert.deepEqual(fightSoundEvents(lift, kick), []);
	const throwState = state({ lead: 1, action: ['Reap', 'Reap'], active: [[28, 28], [28, 28]], age: [8, 8] });
	assert.deepEqual(fightSoundEvents(undefined, throwState).map(e => [e.name, e.side]), [['fightEffort', 1]]);
	assert.deepEqual(fightSoundEvents(undefined, { ...throwState, age: [28, 28] }), []);
});

test('impact feedback does not replay later or after stale/out-of-order delivery', () => {
	const landed = hit('Landed', 'Double', 0, 16);
	assert.deepEqual(fightSoundEvents(landed, { ...landed, tick: 11 }), []);
	assert.deepEqual(fightSoundEvents(undefined, { ...landed, tick: 16 }), []);
	assert.deepEqual(fightSoundEvents({ ...landed, tick: 11 }, landed), []);
	assert.deepEqual(fightSoundEvents(undefined, { ...landed, armed: true }), []);
});

test('posed position supplies face, chest, hips and hand midpoint in world XYZ', () => {
	const actors = [{ key: 'controlled', look: 11, fallback: [0, 0, 0] }, { key: 'resident', fallback: [2, 3, 4] }];
	const sources = key => key === 'resident' ? Float64Array.from([1, 10, 11, 12, 20, 21, 22, 30, 31, 32, 40, 41, 42, 50, 51, 52]) : new Float64Array();
	for (const [part, point] of [['face', [10, 11, 12]], ['chest', [20, 21, 22]], ['hips', [30, 31, 32]], ['hands', [45, 46, 47]]]) {
		assert.deepEqual(placeFightSound({ name: 'fightBody', side: 1, part, kind: 0, level: 1 }, actors, sources).point, point);
	}
	const voice = { name: 'fightHurt', side: 1, part: 'face', level: 1, kind: 2 };
	assert.equal(placeFightSound(voice, actors, sources).kind & 3, 3);
	const player = { ...voice, side: 0 };
	const remote = [{ ...actors[0], key: 'pit.1.4:17' }, actors[1]];
	assert.equal(placeFightSound(player, actors, sources).kind, placeFightSound(player, remote, sources).kind);
	assert.equal(placeFightSound(player, actors, sources).kind & 3, 3);
	assert.deepEqual(placeFightSound({ name: 'fightFloor', side: 0, part: 'hips', kind: 0, level: 1 }, actors, sources).point, [0, 0, 0.12]);
});

test('a witness hears a nearby landing and voice from the new pose just once', () => {
	const track = new FightAudio();
	const owner = { k: 'pit.20.-60:7', rx: 20, ry: -60, x: 1, y: 1, z: 0 };
	const rival = { ...owner, k: 'street/20/-60/0', x: 3 };
	const heard = [], read = [];
	const view = {
		fightSoundTick: () => 10,
		fightSoundSources(key) {
			read.push(key);
			const pose = new Float64Array(16);
			if (key === 'controlled') pose.set([801, -2399, 1.58], 1);
			if (key === rival.k) {
				pose.set([1, 803.4, -2399.5, 0.28]);
				pose.set([803.2, -2399, 0.19], 7);
			}
			return pose;
		}
	};
	track.observe('block/1', undefined, hit('Landed', 'Slam', 0, 28), owner, rival);
	const emit = (cue, at, _kind, _level, ear) => heard.push([cue, at, ear]);
	track.play(view, emit);
	track.play(view, emit);
	assert.deepEqual(read, ['controlled', rival.k]);
	assert.deepEqual(heard, [
		['fightFloor', [803.2, -2399, 0.19], [801, -2399, 1.58]],
		['fightHurt', [803.4, -2399.5, 0.28], [801, -2399, 1.58]]
	]);
});

test('the displayed motion can exhale between packets, but only a confirmed contact makes a hit', () => {
	const track = new FightAudio();
	const player = { k: 'pit.20.-60:7', mine: true, rx: 20, ry: -60, x: 1, y: 1, z: 0 };
	const rival = { ...player, mine: false, k: 'street/20/-60/1', x: 1.8 };
	const key = 'pit.20.-60/1';
	let tick = 2;
	const view = { fightSoundTick: () => tick, fightSoundSources: () => new Float64Array() };
	const heard = [];
	const play = () => track.play(view, name => heard.push(name));
	const jab = state({ tick, action: ['Jab', 'Ready'], age: [1, 0], cue: [7, null] });
	track.observe(key, undefined, jab, player, rival);
	play();
	assert.deepEqual(heard, []);
	tick = 4;
	play();
	tick = 7.9;
	play();
	assert.deepEqual(heard, ['fightEffort']);
	const landed = hit('Landed', 'Jab', 0, 7);
	track.observe(key, jab, landed, player, rival);
	play();
	assert.deepEqual(heard, ['fightEffort']);
	tick = 10;
	play();
	play();
	assert.deepEqual(heard, ['fightEffort', 'fightFace']);
});

test('cancellation, hiding and losing a pair discard their pending breath', () => {
	for (const how of ['guard', 'hidden', 'gone']) {
		const track = new FightAudio();
		const owner = { k: 'A', rx: 1, ry: 0, x: 2, y: 3, z: 0 };
		const rival = { ...owner, k: 'B', x: 3 };
		const windup = state({ action: ['Uppercut', 'Ready'], cue: [14, null], age: [1, 0] });
		track.observe('pair', undefined, windup, owner, rival);
		if (how === 'guard') track.observe('pair', windup, state({ tick: 11, action: ['Cover', 'Ready'] }), owner, rival);
		else track.clear(how === 'gone' ? 'pair' : undefined);
		track.play({ fightSoundTick: () => 24, fightSoundSources: () => new Float64Array() }, () => assert.fail(how));
	}
});
