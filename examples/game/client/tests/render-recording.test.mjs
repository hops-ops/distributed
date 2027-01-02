import test from 'node:test';
import assert from 'node:assert/strict';
import { comparisonWindow, captureView, presentationDelay, recordingFromJson, playFrame, viewSoil, needsRecordedTransport } from '../src/mobpit/render-recording.ts';
import { referenceRecording, scenes } from '../src/mobpit/replay-scenes.ts';

test('compact replay prepares only the transport required by recorded quality transitions', () => {
	const cases = [
		[[], false],
		[[['setQuality', 0]], false],
		[[['setFrameBudgets', 2, 2, 2, 0]], false],
		[[['setQuality', 2]], true],
		[[['setFrameBudgets', 3, 2, 2, 1]], true]
	];
	for (const [commands, expected] of cases) {
		const recording = { habitats: true, compact: true, frames: [{ commands: [] }, { commands }] };
		assert.equal(needsRecordedTransport(recording, false), expected);
		assert.equal(needsRecordedTransport(recording, true), false);
		assert.equal(needsRecordedTransport({ ...recording, habitats: false }, false), false);
	}
});

test('presentation delays use the next pose interval independently of its animation step', () => {
	const take = [16, 125, 12, 5000].map(elapsed => ({
		ms: Math.min(50, elapsed), commands: [['sync', '[]', elapsed], ['effects', '[]']]
	}));
	assert.deepEqual(take.map((_, i) => presentationDelay(take[i + 1])), [125, 12, 1000, 0]);
	assert.deepEqual(take.map(frame => frame.ms), [16, 50, 12, 50]);
	assert.equal(presentationDelay({ ms: 23, commands: [] }), 23);
});

test('a local comparison keeps the full prefix and scores equal blocks ending at the chosen frame', () => {
	assert.deepEqual(comparisonWindow(240), { warmup: 60, scored: 180, middle: 150, end: 240 });
	assert.deepEqual(comparisonWindow(1280, 751), { warmup: 571, scored: 180, middle: 661, end: 751 });
	assert.deepEqual(comparisonWindow(16), { warmup: 1, scored: 15, middle: undefined, end: 16 });
	for (let n = 16; n <= 3600; n++) {
		const { warmup, scored, middle } = comparisonWindow(n);
		assert.ok(warmup > 0 && warmup + scored === n);
		assert.ok(scored <= 180 && scored % 15 === 0);
		if (middle) assert.ok(warmup < middle && middle < n && (middle - warmup) % 15 === 0);
	}
	for (const end of [0, 15, 42.2, NaN, Infinity, 181]) assert.throws(() => comparisonWindow(180, end));
});

test('presentation capture freezes typed inputs and preserves event order across a handoff', t => {
	Object.defineProperty(globalThis, 'window', { value: { devicePixelRatio: 2 }, configurable: true });
	t.after(() => Reflect.deleteProperty(globalThis, 'window'));
	const observed = [];
	let distance = 14;
	const view = {
		captureCamera: () => new Float64Array([0, 0.2, distance, 0, 0, 0, 0, 0]),
		restoreCamera: x => observed.push(['camera', ...x]),
		render: dt => observed.push(['draw', dt]),
		setFocus: (...args) => observed.push(['room', ...args]),
		observeEarth: (seed, x, y, cuts, pools) => {
			observed.push(['cuts', seed, x, y, ...cuts, pools?.length]);
			return true;
		},
		setCloudProfile: array => observed.push(['clouds', ...array]),
		sync: (json, ms) => observed.push(['snapshot', json, ms]),
		effects: json => observed.push(['fx', json]),
		spareShaders: () => observed.push('software'),
		signIn: () => 'this is never recorded'
	};
	const focus = view.setFocus;
	const canvas = { clientWidth: 900, clientHeight: 500 };
	const trace = captureView(view, { habitats: true, practice: 0, airfield: false, compact: true }, canvas);
	trace.content('v5');
	trace.wardrobe();
	view.signIn();
	view.spareShaders();
	const cuts = new Uint8Array([0, 1, 255]);
	view.setFocus(123, -3, 1);
	assert.ok(view.observeEarth(123, -3, 1, cuts));
	cuts.fill(0);
	view.setCloudProfile(new Float32Array([30, 260, 0.5, 1, 0]));
	view.sync('[]', 14);
	distance = 3;
	trace.submit(14);
	window.devicePixelRatio = 1;
	canvas.clientWidth = 844;
	view.setFocus(123, -2, 1);
	view.effects('[]');
	assert.throws(() => trace.submit(17, () => { throw new Error('lost device'); }), /lost device/);
	assert.equal(trace.stats().frames, 1);
	trace.submit(17);
	trace.stop();
	assert.equal(view.setFocus, focus);
	assert.equal(trace.stats().frames, 2);
	const text = JSON.stringify(trace.snapshot());
	assert.ok(!text.includes('signIn'));
	const recording = recordingFromJson(text);
	assert.deepEqual(recording.size, [900, 500, 2]);
	assert.equal(recording.avatars, 0);
	assert.equal(recording.frames[0].size, undefined);
	assert.deepEqual(recording.frames[1].size, [844, 500, 1]);
	observed.length = 0;
	for (const frame of recording.frames) playFrame(view, frame);
	assert.deepEqual(observed, [
		'software', ['room', 123, -3, 1], ['cuts', 123, -3, 1, 0, 1, 255, 0], ['clouds', 30, 260, 0.5, 1, 0],
		['camera', 0, 0.2, 14, 0, 0, 0, 0, 0], ['snapshot', '[]', 14], ['camera', 0, 0.2, 3, 0, 0, 0, 0, 0], ['draw', 14],
		['room', 123, -2, 1], ['fx', '[]'], ['camera', 0, 0.2, 3, 0, 0, 0, 0, 0], ['draw', 17]
	]);
});

test('recorded flight frames preserve dusk, rear and shutter switches', t => {
	Object.defineProperty(globalThis, 'window', { value: { devicePixelRatio: 1 }, configurable: true });
	t.after(() => Reflect.deleteProperty(globalThis, 'window'));
	const expected = [[false, false, true], [true, false, true], [true, true, false]];
	const observed = [];
	const view = {
		captureCamera: () => new Float64Array(8), restoreCamera() {}, render() {},
		setFlightView: (...values) => observed.push(values)
	};
	const trace = captureView(view, { habitats: false, practice: 0, airfield: true },
		{ clientWidth: 640, clientHeight: 360 });
	for (const values of expected) {
		view.setFlightView(...values);
		trace.submit(16);
	}
	trace.stop();
	const take = recordingFromJson(JSON.stringify(trace.snapshot()));
	observed.length = 0;
	for (const frame of take.frames) playFrame(view, frame);
	assert.deepEqual(observed, expected);
	take.frames[0].commands[0][1] = 'true';
	assert.throws(() => recordingFromJson(JSON.stringify(take)));
});

test('only accepted worker grids reach a handoff and retain their exact float samples', t => {
	Object.defineProperty(globalThis, 'window', { value: { devicePixelRatio: 1 }, configurable: true });
	t.after(() => Reflect.deleteProperty(globalThis, 'window'));
	const samples = new Float32Array([91, -0, 0.125, 9.3, -2.7, 93]).subarray(1, 5);
	const grid = samples.slice();
	const seen = [];
	const target = {
		captureCamera: () => new Float64Array(8), restoreCamera() {}, render() {},
		stageTerrain: (seed, x, y, values) => { seen.push(values); return x > 0; },
		setFocus: () => seen.push('focus')
	};
	const capture = captureView(target, { habitats: true, practice: 0, airfield: false },
		{ clientWidth: 640, clientHeight: 400 });
	target.stageTerrain(13, 0, 1, samples);
	target.stageTerrain(13, 1, 1, samples);
	target.setFocus(13, 1, 1);
	capture.submit(33);
	capture.stop();
	samples.fill(0);
	seen.length = 0;
	const take = recordingFromJson(JSON.stringify(capture.snapshot()));
	const frame = take.frames[0];
	playFrame(target, frame);
	assert.deepEqual(seen, [grid, 'focus']);
	assert.throws(() => playFrame({ ...target, stageTerrain: () => false }, frame), /rejected recorded terrain/);
	frame.commands[0][4] = 'AAAA';
	assert.throws(() => recordingFromJson(JSON.stringify(take)), /terrain dimensions/);
	grid[2] = Infinity;
	frame.commands[0][4] = Buffer.from(grid.buffer).toString('base64');
	assert.throws(() => recordingFromJson(JSON.stringify(take)), /terrain height/);
});

test('companion detail follows worker readiness at each pose sync', t => {
	Object.defineProperty(globalThis, 'window', { value: { devicePixelRatio: 1 }, configurable: true });
	t.after(() => Reflect.deleteProperty(globalThis, 'window'));
	let available = 0;
	const view = {
		captureCamera: () => new Float64Array([0, 0, 8, 0, 0, 0, 0, 0]),
		companionReady: () => available,
		sync: () => {},
		render: () => {}
	};
	const capture = captureView(view, { habitats: true, airfield: false, practice: 0 },
		{ clientWidth: 320, clientHeight: 200 });
	view.sync('[]', 16);
	capture.submit(16);
	view.sync('[]', 16);
	available = 4;
	view.sync('[]', 16);
	capture.submit(16);
	const { frames } = recordingFromJson(JSON.stringify(capture.snapshot()));
	assert.deepEqual(frames.flatMap(f => f.commands.map(c => c[0])),
		['setCompanionReady', 'sync', 'sync', 'setCompanionReady', 'sync']);
	const observed = [];
	let mask;
	const replay = {
		setCompanionReady(v) { mask = v; },
		sync() { observed.push(mask); },
		render() {}, restoreCamera() {}
	};
	for (const frame of frames) playFrame(replay, frame, true);
	assert.deepEqual(observed, [0, 0, 4]);
	capture.stop();
});

test('ground samples reach combat before room meshes and are cleared on replay restart', t => {
	Object.defineProperty(globalThis, 'window', { value: { devicePixelRatio: 1 }, configurable: true });
	t.after(() => Reflect.deleteProperty(globalThis, 'window'));
	const events = [];
	const view = {
		captureCamera: () => new Float64Array(8),
		restoreCamera() {}, render() {},
		sync() { events.push('sync'); },
		observeEarth() { events.push('terrain'); }
	};
	const bytes = new Uint8Array([32, 4, 1, 5]);
	const live = viewSoil({ pitStepEarth: () => true });
	const recording = captureView(view, { habitats: true, practice: 0, airfield: false },
		{ clientWidth: 393, clientHeight: 852 });
	// Visiting 25 unedited rooms evicts the old cut. An amendment to
	// room 1 then moves it to the end of the renderer's survey window.
	live.send(55, 0, -1, bytes);
	for (let x = 1; x <= 25; x++) live.send(55, x, -1, new Uint8Array());
	live.send(55, 1, -1, bytes);
	live.seed(recording.earth);
	view.sync('[]', 16);
	recording.submit(16);
	recording.earth(55, 1, -1, new Uint8Array([32, 4, 1, 7]));
	view.observeEarth(55, 1, -1, bytes);
	recording.submit(16);
	recording.stop();
	const take = recordingFromJson(JSON.stringify(recording.snapshot()));
	const module = { pitStepEarth(seed, x, y, cuts) { events.push([seed, x, y, ...cuts]); return true; } };
	const soil = viewSoil(module, take);
	events.length = 0;
	for (const frame of take.frames) playFrame(view, frame, false, soil);
	soil.clear();
	assert.deepEqual(events, [
		...Array.from({ length: 24 }, (_, i) => [55, i + 2, -1]),
		[55, 1, -1, ...bytes], 'sync', [55, 1, -1, 32, 4, 1, 7], 'terrain', [55, 1, -1]
	]);
	// Older recordings lack the separate sample report.
	for (const f of take.frames) f.commands = f.commands.filter(c => c[0] !== 'pitStepEarth');
	events.length = 0;
	playFrame(view, take.frames[1], false, viewSoil(module, take));
	assert.deepEqual(events, [[55, 1, -1, ...bytes], 'terrain']);
});

test('pool changes survive remount, playback and reset without reordering the soil survey', t => {
	Object.defineProperty(globalThis, 'window', { value: { devicePixelRatio: 1 }, configurable: true });
	t.after(() => Reflect.deleteProperty(globalThis, 'window'));
	const log = [];
	const view = {
		captureCamera: () => new Float64Array(8), restoreCamera() {}, render() {},
		observeEarth(_s, x, _y, cuts, water) { log.push(['mesh', x, cuts.length, ...water]); return true; },
		observePools(_s, x, _y, water) { log.push(['surface', x, ...water]); return true; }
	};
	const live = viewSoil({ pitStepEarth: () => true, pitStepPools: () => true });
	const dry = new Uint8Array();
	const wet = Uint8Array.of(6, 4);
	const moved = Uint8Array.of(3, 1);
	live.send(7, -1, 0, dry);
	live.send(7, 0, 0, dry);
	assert.ok(live.water(7, -1, 0, wet));
	const trace = captureView(view, { habitats: true, practice: 0, airfield: false },
		{ clientWidth: 640, clientHeight: 360 });
	live.seed(trace.earth, trace.water);
	view.observeEarth(7, -1, 0, dry, wet);
	trace.submit(16);
	trace.water(7, -1, 0, moved);
	view.observePools(7, -1, 0, moved);
	trace.submit(16);
	trace.stop();
	wet.fill(0);
	moved.fill(0);
	const recording = recordingFromJson(JSON.stringify(trace.snapshot()));
	const soil = viewSoil({
		pitStepEarth(_s, x) { log.push(['soil', x]); return true; },
		pitStepPools(_s, x, _y, water) { log.push(['water', x, ...water]); return true; }
	}, recording);
	log.length = 0;
	for (const frame of recording.frames) playFrame(view, frame, false, soil);
	soil.clear();
	assert.deepEqual(log, [
		['soil', -1], ['water', -1, 6, 4], ['soil', 0], ['mesh', -1, 0, 6, 4],
		['water', -1, 3, 1], ['surface', -1, 3, 1], ['water', -1]
	]);
});

test('reference views use fixed clocks and can be round-tripped as recordings', () => {
	for (const name of Object.keys(scenes)) {
		const take = referenceRecording(name, () => new Float32Array([0]));
		assert.deepEqual(recordingFromJson(JSON.stringify(take)), take);
		assert.equal(take.frames[0].ms, 1000 / 60);
		assert.notDeepEqual(take.frames[0].camera, take.frames.at(-1).camera);
	}
});

test('the Guild Hall breach carries a fading volume and clears its effect at expiry', () => {
	const { frames } = referenceRecording('combat', () => new Float32Array([0]));
	const effects = frames.flatMap(f => f.commands.filter(c => c[0] === 'effects').map(c => JSON.parse(c[1])));
	assert.equal(effects.length, Math.ceil(860 * 60 / 1000) + 1);
	assert.deepEqual(effects.pop(), []);
	for (const [i, [blast]] of effects.entries()) {
		assert.equal(blast.normal, undefined, 'a surface normal selects a flat impact');
		assert.equal(blast.look.kind, 'blast');
		assert.equal(blast.look.clearance, blast.points[0][2]);
		assert.equal(blast.look.age, (i * (1000 / 60)) / 860);
		assert.equal(blast.opacity, 1);
	}
});

test('pinning a tier preserves the pixel budget and the camera while skipping recorded changes', () => {
	const events = [];
	const view = {
		setFramePixels: n => events.push(['pixels', n]),
		setFrameBudgets: () => assert.fail('reapplied the recorded quality'),
		setDetailShadows: () => assert.fail('overrode the fixed shadows'),
		restoreCamera: () => events.push('camera'),
		render: ms => events.push(['render', ms])
	};
	playFrame(view, { ms: 17, camera: [0, 0, 6, 0, 0, 0, 1, 0], commands: [
		['setFramePixels', 480000], ['setFrameBudgets', 0, 1, 0, 0], ['setDetailShadows', false]
	]}, true);
	assert.deepEqual(events, [['pixels', 480000], 'camera', ['render', 17]]);
});

test('replay retains ray mode changes unless the benchmark pins denoising', () => {
	const modes = [];
	const view = { setDenoising: n => modes.push(n), restoreCamera() {}, render() {} };
	const frame = { ms: 16, camera: [0, 0, 7, 0, 0, 0, 0, 0], commands: [
		['setDenoising', 1], ['setDenoising', 0]
	] };
	playFrame(view, frame, true);
	playFrame(view, frame, false, undefined, true);
	assert.deepEqual(modes, [1, 0]);
});

test('walk framing survives recording, including a portrait that temporarily restores an eight-control orbit', () => {
	const take = referenceRecording('sea', () => new Float32Array([0]));
	const legacy = take.frames[1].camera;
	const oldPreset = [...legacy, 1, 0, 1.32, 0.48, 0.14, -0.05, 0.9];
	const preset = [...legacy, 1, 0, 1.41, 0.38, 0.14, -0.05, 0.9, 1];
	const close = [...preset.slice(0, -1), 4];
	close[2] = 1.95;
	for (const sample of [oldPreset, preset, [...preset.slice(0, -1), 2], [...preset.slice(0, -1), 3], close, [...close, 0.72]]) {
		take.frames[1].camera = sample;
		take.frames[1].syncCameras = [legacy];
		const loaded = recordingFromJson(JSON.stringify(take));
		assert.deepEqual(loaded.frames[1].camera, sample);
		assert.deepEqual(loaded.frames[1].syncCameras, [legacy]);
	}
	for (const [index, value] of [[8, 5], [9, 0.5], [10, 4], [11, 1], [12, 1], [14, -1], [15, 5], [15, 0]]) {
		const invalid = [...preset];
		invalid[index] = value;
		take.frames[1].camera = invalid;
		assert.throws(() => recordingFromJson(JSON.stringify(take)), /Invalid frame/);
	}
	for (const invalid of [[...preset, 0.2], [...close, -0.01], [...close, 0.73], close.with(8, 2)]) {
		take.frames[1].camera = invalid;
		assert.throws(() => recordingFromJson(JSON.stringify(take)), /Invalid frame/);
	}
});

test('reject malformed inputs, unbounded frames and commands outside the presentation API', () => {
	for (const command of [
		['__proto__'], ['constructor'], ['free'], ['setSky', 'wrong'], ['observeEarth', 0, 1, 2, '!'],
		['observeEarth', 0, 1, 2, '=Q=='], ['setFramePixels', -1], ['setFocus', 1, 4294967296, 1],
		['setDenoising', 3], ['setWeather', 256], ['setOcean', 1, 1e100, 0, 0, 0], ['setFrameBudgets', -1, 99, 1.5, 1e99],
		['setCloudProfile', [0.75, 0.5]], ['sync', 'invalid', 0], ['observeLife', '{}'],
		['setFinish', 'stone', 16, ''], ['setConcept', '{}', 16, 'AA==']
	]) {
		const take = referenceRecording('market', () => new Float32Array([0]));
		take.frames[0].commands.push(command);
		assert.throws(() => recordingFromJson(JSON.stringify(take)), /command|arguments|packet|material dimensions/);
	}
	const take = referenceRecording('sea', () => new Float32Array([0]));
	take.compact = 'no';
	assert.throws(() => recordingFromJson(JSON.stringify(take)), /view recording/);
	delete take.compact;
	take.frames[1].size = [0, 500, 1];
	assert.throws(() => recordingFromJson(JSON.stringify(take)), /Invalid frame/);
	delete take.frames[1].size;
	take.frames[1].syncCameras = [];
	assert.throws(() => recordingFromJson(JSON.stringify(take)), /Invalid pose cameras/);
	delete take.frames[1].syncCameras;
	take.frames[2].ms = -1;
	assert.throws(() => recordingFromJson(JSON.stringify(take)), /Invalid frame/);
	take.frames = Array(3601).fill(take.frames[0]);
	assert.throws(() => recordingFromJson(JSON.stringify(take)), /Expected/);
});
