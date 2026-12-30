import assert from 'node:assert/strict';
import test from 'node:test';
import { apronDoors, arrivals, guestAirfield, course, approachHint, coastSeconds, nextDestination, hoverCue, stations, waypoints } from '../src/mobpit/flight/navigation.ts';
import { needsDoorConfirmation, stands, instrumentState, unpackPilot, words } from '../src/mobpit/flight/state.ts';
import { BUTTON, KIND } from '#mobpit';
import { flightAxes, flightControls } from '../src/mobpit/flight/controls.ts';
import { canEngage, cruiseSwitch } from '../src/mobpit/flight/cruise.ts';
import { attitudeCue, bindings, guidance, maneuverTips } from '../src/mobpit/flight/prompts.ts';
import { impulse } from '../src/mobpit/flight/feedback.ts';

test('a seated pilot has independent pitch, roll and throttle on either aircraft', () => {
	const axes = (slot, ...keys) => flightAxes(slot, new Set(keys));
	for (const [pull, roll] of [['Numpad5', 'Numpad4'], ['ArrowDown', 'ArrowLeft']]) {
		assert.deepEqual(axes(2, 'KeyW', 'KeyD', pull, roll), { mx: -127, my: 127, pitch: 1, power: 1 });
		assert.deepEqual(axes(1, 'KeyW', 'KeyD', pull, roll), { mx: -127, my: -127, pitch: 1, power: 1 });
	}
	for (const [push, roll] of [['Numpad8', 'Numpad6'], ['ArrowUp', 'ArrowRight']]) {
		assert.deepEqual(axes(4, 'KeyS', push, roll), { mx: 127, my: -127, pitch: -1, power: -1 });
		assert.deepEqual(axes(3, 'KeyS', push, roll), { mx: 127, my: 127, pitch: -1, power: -1 });
	}
	const pad = { axes: [.6, -.8], buttons: Array.from({length: 8}, (_, i) => ({ value: i === 7 ? .5 : .02 })) };
	assert.deepEqual(flightAxes(2, new Set(), pad), { mx: 76, my: 64, pitch: -.8, power: .5 });
	assert.deepEqual(flightAxes(1, new Set(), pad), { mx: 76, my: 102, pitch: .5, power: .5 });
	pad.axes = [.04, .06];
	assert.deepEqual(flightAxes(2, new Set(), pad), { mx: 0, my: 64, pitch: 0, power: .5 });
	assert.deepEqual(flightAxes(2, new Set(), pad, { x: -.4, y: .2 }), { mx: -51, my: 64, pitch: .2, power: .5 });
});

test('a trigger, bumper, rear view and diagonal stick can be held together without affecting the walk to the door', t => {
	const controller = new AbortController();
	const buttons = Array.from({ length: 17 }, () => ({ pressed: false, value: 0 }));
	const pad = { connected: true, mapping: 'standard', buttons, axes: [.6, .8, 0, 0] };
	Object.defineProperty(navigator, 'getGamepads', { configurable: true, value: () => [pad] });
	globalThis.window = new EventTarget();
	t.after(() => { controller.abort(); delete globalThis.window; delete navigator.getGamepads; });
	const controls = flightControls(controller.signal, () => false, assert.fail);
	const sample = motor => controls.command({ kept: new Set() }, { x: 1, y: 0 }, motor, []);
	for (const i of [5, 7, 11]) buttons[i] = { pressed: true, value: 1 };
	const walk = sample(0);
	assert.deepEqual([walk.mx, walk.my, walk.pitch, walk.yaw, walk.buttons], [127, 0, 0, 0, 0]);
	for (const [slot, y, pull] of [[1, -102, 1], [2, 127, .8]]) {
		assert.equal(sample(0x20 | slot).buttons, BUTTON.attack);
		const s = sample(0x30 | slot);
		assert.ok(controls.rear());
		assert.deepEqual([s.mx, s.my, s.pitch, s.yaw, s.buttons], [76, y, pull, -1, 0]);
	}
	buttons[4] = buttons[5];
	buttons[5] = { pressed: false, value: 0 };
	assert.equal(sample(0x32).yaw, 1);
	window.dispatchEvent(new Event('blur'));
	assert.ok(!controls.rear());
	const paused = sample(0x32);
	assert.deepEqual([paused.mx, paused.my, paused.pitch, paused.yaw, paused.buttons], [0, 0, 0, 0, 0]);
});

test('the cold seat offers power and a takeoff pull can be released before a loop', () => {
	for (const pad of [false, true]) {
		const control = pad ? 'RT' : 'W';
		for (const slot of [1, 2]) {
			const s = { slot, phase: 2, speed: 0, door: 0 };
			assert.equal(guidance(s, pad)[0], control);
			assert.equal(guidance({ ...s, door: -slot }, pad)[0], pad ? 'X' : 'R');
		}
		const climbing = { slot: 2, phase: 3, air: true, airspeed: 24, pitch: .29, rpm: 1, power: 1, climb: 6, height: 12 };
		assert.match(guidance(climbing, pad)[1], /level off/);
		for (const change of [{ slot: 1 }, { rotating: true }, { pitch: 0 }, { airspeed: 39 }])
			assert.doesNotMatch(guidance({ ...climbing, ...change }, pad)[1], /level off/);
	}
});

test('the airborne timer carries stick travel through a loop without arming the door meter', () => {
	const instruments = new Uint8Array(12);
	const data = new DataView(instruments.buffer);
	data.setInt16(0, Math.round(1.56 * 16384), true);
	data.setInt16(2, -31416, true);
	const running = (code, air = 1) => instrumentState({
		motor: (240 << 24) | (240 << 16) | (code << 8) | 0x32, air, instruments
	}, new Float64Array(9));
	for (const code of [16, 128, 240]) {
		const s = running(code);
		assert.equal(s.ticks, 0);
		assert.equal(s.rotating, true);
		assert.equal(attitudeCue(s), 'Nose up');
		assert.equal(attitudeCue({ ...s, pitch: -1.56 }), 'Nose down');
	}
	assert.equal(running(12, 0).ticks, 12);
	assert.equal(running(12).rotating, false);
	assert.equal(running(241).rotating, false);
	assert.equal(running(16, 0).rotating, false);
});

test('a short maneuver hint waits for safe clearance, power and a quiet display', () => {
	const hint = maneuverTips();
	const cruise = { slot: 2, air: true, phase: 3, height: 47, power: 1, rpm: 1,
		airspeed: 53, vx: 51, vy: 0, pitch: 0, climb: 0, yaw: 0, windNorth: 0, windEast: -2, stall: 0 };
	for (const change of [{ power: .3 }, { height: 5 }, { cut: true }, { stall: .15 }, { airspeed: 37 }]) {
		assert.equal(hint({ ...cruise, ...change }, false, 0, true), undefined);
	}
	assert.equal(hint(cruise, false, 0, false), undefined);
	assert.match(hint(cruise, false, 40, true)[1], /loop.*roll/);
	assert.equal(hint(cruise, true, 160, true)[0], 'L ↓');
	assert.equal(hint(cruise, true, 5100, true), undefined);
	const rotor = { ...cruise, slot: 3, height: 90, airspeed: 23, vx: 21 };
	assert.equal(hint({ ...rotor, yaw: Math.PI }, true, 6200, true), undefined);
	assert.equal(hint(rotor, true, 7400, true)[0], 'RT + L ↓');
	assert.equal(hint(cruise, false, 8800, true), undefined);
});

test('a low inverted pass offers roll recovery instead of a landing flare', () => {
	const high = { phase: 3, slot: 2, air: true, rotating: true, pitch: 0, bank: Math.PI,
		height: 140, airspeed: 48, speed: 43, climb: -14, stall: 0, rpm: 1 };
	const low = { ...high, height: 7 };
	assert.deepEqual(guidance(high, false), ['', '']);
	assert.match(attitudeCue(high), /Inverted/);
	for (const slot of [1, 2]) {
		assert.deepEqual(guidance({ ...low, slot }, true), ['L ↔', 'Roll upright']);
	}
	assert.deepEqual(guidance({ ...low, bank: 0 }, false), ['↓', 'Pull up']);
	assert.ok(impulse({ ...high, rotating: false }, high));
	assert.equal(impulse(high, high), undefined);
	assert.ok(impulse(high, { ...high, bank: 0, pitch: .18, climb: 1 }));
});

test('controller contact pulses fire once per step and respond to touchdown speed', () => {
	const standing = { slot: 0, phase: 0, air: false };
	const crossing = ticks => ({ slot: 1, phase: 1, ticks, air: false });
	const skids = { slot: 1, phase: 3, air: false };
	const sink = climb => ({ ...skids, air: true, climb });
	assert.equal(impulse(standing, standing), undefined);
	assert.ok(impulse(standing, crossing(1)));
	assert.ok(impulse(crossing(31), crossing(34)));
	assert.equal(impulse(crossing(34), crossing(34)), undefined);
	assert.ok(impulse(crossing(70), crossing(73)));
	assert.ok(impulse(sink(-4), skids)[1] > impulse(sink(-1), skids)[1]);
	assert.equal(impulse(skids, skids), undefined);
	assert.equal(impulse(sink(-2), sink(-2)), undefined);
});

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
		...unpackPilot(new Float64Array([0xf0c00032, 0xf63c0800, 0xffff, 0])), vx: 3, vy: 4, z: 106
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

test('a parked plane away from the threshold leaves a bearing to the spare', () => {
	const x = .5, y = -10;
	const heli = [1, -8, -1.5, 0, 0];
	const plane = [2, 8.7, -1.5, 0, 0];
	const spare = [4, -20.6, -15.46, 0, 0];
	const north = [2, 604, 603, 18, 0];
	const slots = (closest, ...reports) => apronDoors({
		x, y, closest, anchors: new Float64Array(reports.flat())
	}).map(v => v.slot);
	assert.deepEqual(slots(2, spare, heli, plane), [2, 1]);
	assert.deepEqual(slots(1, north, heli, spare), [1, 4]);
	assert.deepEqual(slots(1, heli, north), [1]);
	assert.deepEqual(slots(1, [2, 8.7, -1.5, 0, 1], spare, heli), [1, 4]);
	assert.deepEqual(slots(2, north), [2]);
	assert.deepEqual(slots(0, [2, 8.7, -1.5, 0, 1]), []);
	assert.match(guidance({ slot: 0, door: 4 }, true)[1], /NX 43/);
});

test('the plane cycles only strips and the helicopter can navigate to all pads', () => {
	for (const [slot, expected] of [[1, [1, 2, 3, 4, 5, 6, 7, 0]], [2, [1, 3, 5, 6, 0]]]) {
		let index = 0;
		for (const stop of expected) {
			index = nextDestination(index, slot);
			assert.equal(index, stop);
		}
	}
	assert.deepEqual(waypoints.map(p => p[3]), [216, -174, 0, 270, 0, 216, 360, 0]);
});

test('hover drift is heading up and the braking lead follows the measured coast at each airspeed', () => {
	for (const [speed, coast] of [[3, 2.2], [11.78, 13.85], [20.86, 30.76], [29.6, 48.86]]) {
		assert.ok(Math.abs(coastSeconds(speed) * speed - coast) < .6);
	}
	const site = stations[2];
	const sample = { slot: 1, x: site.x - 53, y: site.y, z: 190, vx: 29.6, vy: 0, speed: 29.6, yaw: 0, climb: 0 };
	const route = course(sample, 2);
	const forward = hoverCue(sample, route);
	assert.equal(forward.pad.y, -1);
	assert.ok(forward.stop.y < -.89);
	assert.equal(approachHint(sample, route, true)[0], 'L');
	assert.equal(approachHint({...sample, vx: -29.6}, route, true), undefined);
	const right = hoverCue({...sample, yaw: Math.PI/2}, route);
	assert.equal(right.pad.x, 1);
	assert.ok(right.stop.x > .89);
	for (const [z, hint] of [[140, 'W'], [180, 'S'], [162, undefined]]) {
		const hover = { ...sample, x: site.x + 2, z, vx: 0, speed: 0 };
		assert.equal(approachHint(hover, course(hover, 2), false)?.[0], hint);
	}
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
			assert.equal(approachHint(state, route, false)[0], 'D');
			assert.equal(approachHint(state, route, true)[0], 'RB');
			assert.equal(course({...state, slot: 1}, index).runway, undefined);
		}
	}
});

test('the cross-channel circuit calls for throttle reduction before descent and braking', () => {
	const state = { slot: 2, x: 1875, y: 0, z: 65, yaw: 0, power: 1, air: true, speed: 57, climb: 0 };
	for (const [x, hint] of [[1640, undefined], [1875, 'S'], [2014, 'S + ↑'], [2270, 'W + ↓']]) {
		const sample = {...state, x};
		assert.equal(approachHint(sample, course(sample, 3), false)?.[0], hint);
	}
});

test('the final word reports a cut engine and separates wind-relative airspeed from ground speed only when seated', () => {
	const info = new Float64Array([0, 0, 0, 0, 0, 0, -3, 2, 25, 2, 13, 14, 0, 0]);
	const read = phase => instrumentState({
		...unpackPilot(new Float64Array([phase * 16 + 2, 0, 0, 0xb4783c78])),
		vx: 22, vy: 0, air: 1
	}, info);
	for (const phase of [1, 5]) {
		const p = read(phase);
		assert.equal(p.cut, false);
		assert.equal(p.impact + p.damage + p.drive + p.stall, 0);
	}
	const s = read(3);
	assert.ok(s.cut && s.drive === .5 && s.damage === .25 && s.impact === .5);
	assert.equal(s.stall, 52 / 127);
	assert.equal(s.airspeed, 25);
	assert.equal(s.speed, 22);
	assert.deepEqual([s.windEast, s.windNorth], [-3, 2]);
	assert.deepEqual([...s.anchors], [2, 13, 14, 0, 0]);
	assert.ok(impulse({ ...s, cut: false }, s));
	assert.equal(impulse(s, s), undefined);
});

test('a blocked pilot step offers recovery in the order the aircraft can accept it', () => {
	for (const [slot, pad, restart, move] of [[1, true, 'X', 'RT'], [2, false, 'R', 'W']]) {
		const s = { phase: 3, slot, speed: 0, door: -slot, air: false, cut: true, damage: .62, rpm: 0 };
		const prompt = () => guidance(s, pad, undefined, true);
		assert.deepEqual(prompt(), ['', 'Door blocked   ·   Engine cooling']);
		assert.ok(!bindings(s, pad).some(([, label]) => /Restart|exit/.test(label)));
		s.damage = 0;
		assert.deepEqual(prompt(), [restart, 'Door blocked   ·   Restart to reposition']);
		assert.ok(bindings(s, pad).some(([key, label]) => key === restart && label === 'Restart'));
		s.cut = false;
		assert.equal(prompt()[0], '');
		s.rpm = 1;
		assert.equal(prompt()[0], move);
		s.door = 0;
		assert.equal(prompt()[0], pad ? 'Y' : 'F');
	}
});

test('cruise needs a long airborne leg and always yields to the pilot', () => {
	const site = waypoints[6];
	const plane = { x: 48, y: 0, slot: 2, air: true, phase: 3, height: 28, speed: 27, stall: 0 };
	const route = { site: stations[6] };
	assert.equal(canEngage(plane, route), true);
	assert.equal(canEngage({ ...plane, air: false }, route), false);
	assert.equal(canEngage({ ...plane, x: -15100 }, route), false);
	assert.equal(canEngage({ ...plane, cut: true }, route), false);
	assert.equal(canEngage(plane, {site: stations[7]}), false);
	const rotor = { ...plane, slot: 1, x: -8, speed: 0 };
	assert.equal(canEngage(rotor, { site: stations[4] }), true);
	assert.equal(canEngage(rotor, { site: stations[2] }), false);
	const idle = { buttons: 0, mx: 0, my: 0, yaw: 0, pitch: 0, shot: 0, delayMs: 0 };
	const director = cruiseSwitch();
	const trim = () => new Float64Array([-7, 0, 0, .16]);
	const step = (manual = idle, toggle = false, dest = site, fn = trim) => director.apply(manual, dest, toggle, 1, fn);
	for (const input of [{mx: -1}, {my: 1}, {yaw: 1}, {pitch: -.4}, {buttons: 1}]) {
		assert.equal(step(idle, true).mx, -7);
		assert.equal(step().pitch, .16);
		assert.equal(director.mode(1), 'engaged');
		const manual = { ...idle, ...input };
		assert.equal(step(manual), manual);
		assert.equal(step(), idle);
	}
	step(idle, true);
	assert.equal(step(idle, false, waypoints[5]), idle);
	assert.equal(step(), idle);
	step(idle, true);
	assert.equal(step(idle, false, site, () => new Float64Array()), idle);
	assert.equal(director.mode(2), 'released');
	assert.equal(director.mode(5000), 'off');
	assert.equal(step(), idle);
});
test('the Coppercross gate opens only on foot in front of the terminal', () => {
	const atDoor = { x: -16320, y: 1712, z: 16, slot: 0, phase: 0, air: false, door: 0 };
	assert.equal(arrivals(atDoor).enter, true);
	for (const pad of [false, true]) {
		const use = bindings(atDoor, pad, true).filter(([key]) => key === (pad ? 'Y' : 'F'));
		assert.deepEqual(use, [[pad ? 'Y' : 'F', 'Enter market']]);
	}
	assert.equal(arrivals({ ...atDoor, x: 8, y: 0 }), undefined);
	for (const change of [{ slot: 2 }, { phase: 5 }, { door: 1 }, { y: 1723 }, { x: -16316 }, { air: true }, { z: 20 }]) {
		assert.ok(!arrivals({ ...atDoor, ...change })?.enter);
	}
});

test('returning to the airfield keeps a named guest without carrying city options', () => {
	const params = new URLSearchParams({ player: 'two', name: 'Ada & Sol', zone: 'pit.20.-60', toward: 'north', creator: '1' });
	const url = new URL(guestAirfield(params), 'https://game.test');
	assert.equal(url.pathname, '/mobpit/webgpu/');
	assert.deepEqual(Object.fromEntries(url.searchParams), {
		world: 'habitats', zone: 'pit.428.-106', player: 'two', name: 'Ada & Sol'
	});
});

test('directions lead from a landed plane to arrivals and back after a market visit', () => {
	const runway = { slot: 0, phase: 0, x: -16162, y: 1618, z: 16, closest: 2, distance: .5 };
	const hall = { ...runway, x: -16320, y: 1712, distance: 184 };
	const inbound = arrivals(runway);
	assert.equal(inbound.target, 'market');
	assert.equal(arrivals(hall, inbound.target).target, 'market');
	const outbound = arrivals(hall);
	assert.equal(outbound.target, 'aircraft');
	assert.equal(outbound.enter, true);
	assert.equal(arrivals(runway, outbound.target).target, 'aircraft');
	for (const change of [{ closest: 0 }, { distance: 16400 }]) {
		assert.equal(arrivals({ ...hall, ...change }, outbound.target).target, undefined);
	}
});
