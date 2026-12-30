import test from 'node:test';
import assert from 'node:assert/strict';
import { captureView, recordingFromJson, playFrame } from '../src/mobpit/render-recording.ts';
import { referenceRecording, scenes } from '../src/mobpit/replay-scenes.ts';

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
		observeEarth: (seed, x, y, cuts) => { observed.push(['cuts', seed, x, y, ...cuts]); return true; },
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
	view.setCloudProfile(new Float32Array([0.75, 0.5]));
	view.sync('[]', 14);
	distance = 3;
	trace.submit(14);
	window.devicePixelRatio = 1;
	canvas.clientWidth = 844;
	view.setFocus(123, -2, 1);
	view.effects('[]');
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
		'software', ['room', 123, -3, 1], ['cuts', 123, -3, 1, 0, 1, 255], ['clouds', 0.75, 0.5],
		['camera', 0, 0.2, 14, 0, 0, 0, 0, 0], ['snapshot', '[]', 14], ['camera', 0, 0.2, 3, 0, 0, 0, 0, 0], ['draw', 14],
		['room', 123, -2, 1], ['fx', '[]'], ['camera', 0, 0.2, 3, 0, 0, 0, 0, 0], ['draw', 17]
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

test('reject malformed inputs, unbounded frames and commands outside the presentation API', () => {
	for (const command of [['__proto__'], ['constructor'], ['free'], ['setSky', 'wrong'], ['observeEarth', 0, 1, 2, '!'], ['observeEarth', 0, 1, 2, '=Q==']]) {
		const take = referenceRecording('market', () => new Float32Array([0]));
		take.frames[0].commands.push(command);
		assert.throws(() => recordingFromJson(JSON.stringify(take)), /command|arguments/);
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
