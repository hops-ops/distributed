import assert from 'node:assert/strict';
import test from 'node:test';
import { course, approachHint, stations } from '../src/mobpit/flight/navigation.ts';
import { needsDoorConfirmation, stands, instrumentState, unpackPilot, words } from '../src/mobpit/flight/state.ts';
import { KIND } from '#mobpit';

test('an unconfirmed hold cannot transfer a seat or shut down the engine, even during a long replay', () => {
	for (const [previous, next, waits] of [
		[0, 11 << 8, false], [11 << 8, 0x12, true], [0x12, 0x22, false],
		[0x22, 0x32, false], [0x32, 0xf0f00832, false], [0x32, 0x42, true],
		[0x22, 0x42, true], [0x42, 0x52, true], [0x52, 0x352, false],
		[0x52, 0, true], [0x12, 0x11, true], [0x62, 0, true]
	]) assert.equal(needsDoorConfirmation(previous, next), waits);
});

test('a pilot overrides a stale stand report and the controlled aircraft never collides with itself', () => {
	const parked = { kind: KIND.aircraft, fields: {slot: 1, x: 11, y: 22, z: 33, heading: 0} };
	const pilot = { kind: KIND.player, key: 'peer', fields: {
		...unpackPilot(new Float64Array([0x31, 0, -4500 & 65535, 0])), x: 4, y: 5, z: 6
	} };
	const self = { kind: KIND.player, key: 'local', fields: {motor: 0x32, x: 1, y: 2, z: 3} };
	for (const samples of [[parked, pilot], [pilot, parked]]) {
		assert.deepEqual([...stands([...samples, self, {...parked, stale: true}], 'local')], [1,4,5,6,-.45,1]);
	}
});

test('flight words follow the complete vehicle state and share a byte order with the server', () => {
	for (const expected of [[0, 0, 0, 0], [0xff011332, 0x01020304, 0x87654321, 0xffffabcd]]) {
		const packed = unpackPilot(new Float64Array([...Array(15).fill(57), ...expected]));
		assert.deepEqual(words(packed), expected);
		assert.deepEqual([...packed.instruments], expected[0] ? [4, 3, 2, 1, 33, 67, 101, 135, 205, 171, 255, 255] : []);
	}
});

test('the altimeter uses the local surface and decodes signed attitudes and unsigned engine bytes', () => {
	const info = instrumentState({
		...unpackPilot(new Float64Array([0xf0c00032, 0xf0000800, 0xffff, 0])), vx: 3, vy: 4, z: 106
	}, new Float64Array([0,24,0,0,0,0]));
	assert.equal(info.slot, 2);
	assert.equal(info.phase, 3);
	assert.equal(info.rpm, .8);
	assert.equal(info.power, 1);
	assert.equal(info.bank, -.25);
	assert.equal(info.pitch, .125);
	assert.equal(info.yaw, -.0001);
	assert.equal(info.speed, 5);
	assert.equal(info.height, 82);
});

test('both ends of each strip have the correct threshold and localiser sign', () => {
	for (const [index, site] of stations.entries()) {
		if (site.half === undefined) continue;
		for (const sign of [1, -1]) {
			const along = (site.half + 160) * sign;
			const across = 9 * sign;
			const state = {
				slot: 2, air: true, speed: 51, z: site.elevation + 56, power: .84, climb: 0,
				x: site.x - (site.north ? across : along),
				y: site.y + (site.north ? -along : across),
				yaw: (site.north ? Math.PI / 2 : 0) + (sign < 0 ? Math.PI : 0)
			};
			const route = course(state, index);
			assert.equal(route.runway.end, site.strip.split(' / ')[sign > 0 ? 0 : 1]);
			assert.equal(route.runway.remaining, 160);
			assert.equal(route.runway.cross, 9);
			assert.equal(approachHint(state, route, false)[0], 'E');
			assert.equal(approachHint(state, route, true)[0], 'RB');
			assert.equal(course({...state, slot: 1}, index).runway, undefined);
		}
	}
});

test('the cross-channel circuit calls for throttle reduction before descent and braking', () => {
	const state = { slot: 2, x: 1875, y: 0, z: 65, yaw: 0, power: 1, air: true, speed: 57, climb: 0 };
	for (const [x, hint] of [[1640, undefined], [1875, 'S'], [2014, 'S + Shift'], [2270, 'W + Space']]) {
		const sample = {...state, x};
		assert.equal(approachHint(sample, course(sample, 3), false)?.[0], hint);
	}
});
