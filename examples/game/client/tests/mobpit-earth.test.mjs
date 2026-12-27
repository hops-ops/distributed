import assert from 'node:assert/strict';
import test from 'node:test';
import { earthUpdates } from '../src/mobpit/earth.ts';

test('a soil report waits for both Wasm consumers and survives a doorway or renderer replacement', () => {
	const observations = [], delivered = [];
	let resident = false, loaded = false;
	const view = {
		observeEarth(seed, x, y, cuts) {
			observations.push({ seed, x, y, cuts });
			return resident;
		}
	};
	const send = earthUpdates(report => {
		if (loaded) delivered.push(report);
		return loaded;
	});
	const room = 'pit.-2.3';
	const report = { seed: 21, x: -2, y: 3, cuts: Uint8Array.of(120, 15, 1, 9) };
	const row = { kind: 4, zoneId: room, fields: { earth: report.cuts } };
	send(view, 21, room, [{ ...row, stale: true }, { ...row, kind: 2 }, { ...row, zoneId: 'unknown' }]);
	assert.deepEqual(observations, []);
	send(view, 21, room, [row]);
	resident = true;
	send(view, 21, room, [row]);
	assert.deepEqual(delivered, []);
	loaded = true;
	send(view, 21, room, [row]);
	send(view, 21, room, [{ ...row, fields: { earth: report.cuts.slice() } }]);
	assert.equal(observations.length, 3);
	assert.deepEqual(delivered, [report]);
	const next = 'pit.-1.3';
	send(view, 21, next, [row]);
	const replacement = { ...view };
	send(replacement, 21, next, [row]);
	send(replacement, 21, next, []);
	send(replacement, 21, next, [row]);
	assert.deepEqual(delivered, [report, report, report, report]);
	send(replacement, 21, next, [{ ...row, fields: { earth: new Uint8Array() } }]);
	assert.deepEqual(delivered.at(-1), { ...report, cuts: new Uint8Array() });
});
