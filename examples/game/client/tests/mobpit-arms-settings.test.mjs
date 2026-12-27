import assert from 'node:assert/strict';
import test from 'node:test';

import {
	ArmsSettings,
	FIELDS,
	KEYS,
	RETICLE_COLOURS,
	STORAGE_KEY,
	VERSION,
	clampOption,
	defaults
} from '../src/mobpit/arms/arms-settings.ts';

import { FOCUS, Focus, focusWanted, nearness, radii } from '../src/mobpit/arms/focus.ts';

/** A localStorage stand-in. */
function memory(initial = {}) {
	const items = new Map(Object.entries(initial));
	return {
		items,
		getItem: (k) => (items.has(k) ? items.get(k) : null),
		setItem: (k, v) => items.set(k, String(v)),
		removeItem: (k) => items.delete(k)
	};
}

/** A value of the field other than its default, at the far end of its range or the last choice. */
function other(key) {
	const f = FIELDS[key];
	if (f.kind === 'range') return f.value === f.max ? f.min : f.max;
	if (f.kind === 'switch') return !f.value;
	return f.choices.find((c) => c !== f.value);
}

test('every option has a default inside its range, and the hold defaults are hold, toggle and hold', () => {
	const d = defaults();
	assert.deepEqual(Object.keys(d).sort(), [...KEYS].sort());
	for (const key of KEYS) {
		const f = FIELDS[key];
		assert.equal(clampOption(key, d[key]), d[key], key + ' default is its own clamp');
		if (f.kind === 'range') assert.ok(f.min < f.max && f.step > 0 && d[key] >= f.min && d[key] <= f.max, key);
	}
	assert.deepEqual([d.aim, d.crouch, d.sprint], ['hold', 'toggle', 'hold']);
	assert.deepEqual([FIELDS.fov.min, FIELDS.fov.max], [70, 110]);
	assert.equal(d.nudge, false);
	assert.equal(d.viewMotion, 'full');
	assert.equal(defaults(true).viewMotion, 'reduced');
	assert.equal(defaults(true).depthOfField, false);
	assert.equal(defaults(true).reduceFlashes, true);
});

test('defaults clamp and survive reload', () => {
	const storage = memory();
	const a = new ArmsSettings({ storage });
	assert.deepEqual({ ...a.values }, defaults());
	// Out of range, off the step, and of the wrong kind.
	assert.equal(a.set('fov', 140), 110);
	assert.equal(a.set('fov', 12), 70);
	assert.equal(a.set('sensitivity', 1.337), 1.35);
	assert.equal(a.set('reticleSize', 7.6), 8);
	assert.equal(a.set('fov', NaN), 70, 'NaN keeps the value in force');
	assert.equal(a.set('aim', 'sometimes'), 'hold');
	assert.equal(a.set('invertY', 1), false);
	// Change every option, each announced at once with its key.
	const heard = [];
	a.subscribe((values, changed) => heard.push(...changed.map((k) => [k, values[k]])));
	const chosen = {};
	for (const key of KEYS) if (key !== 'fov') chosen[key] = a.set(key, other(key));
	chosen.fov = a.set('fov', 95);
	assert.deepEqual(heard.map(([k]) => k).sort(), [...KEYS].sort());
	for (const [k, v] of heard) assert.equal(v, chosen[k], k + ' announced with its new value');
	// A second page on the same storage reads the same values.
	const b = new ArmsSettings({ storage });
	assert.deepEqual({ ...b.values }, { ...a.values });
	for (const key of KEYS) assert.notEqual(b.get(key), defaults()[key], key + ' kept');
	const record = JSON.parse(storage.getItem(STORAGE_KEY));
	assert.equal(record.v, VERSION);
	// A value tampered with in storage is clamped on read, not trusted.
	storage.setItem(
		STORAGE_KEY,
		JSON.stringify({ v: 1, values: { ...record.values, fov: 400, deadZone: -3, reticleThickness: 99 } })
	);
	const c = new ArmsSettings({ storage });
	assert.deepEqual([c.get('fov'), c.get('deadZone'), c.get('reticleThickness')], [110, 0, 4]);
	// Setting the same value again announces nothing.
	const quiet = [];
	c.subscribe((_, changed) => quiet.push(changed));
	c.set('fov', 110);
	assert.deepEqual(quiet, []);
});

test('reset restores defaults', () => {
	const storage = memory();
	const a = new ArmsSettings({ storage });
	for (const key of KEYS) a.set(key, other(key));
	const heard = [];
	a.subscribe((values, changed) => heard.push(changed));
	a.reset();
	assert.deepEqual({ ...a.values }, defaults());
	assert.deepEqual([...heard[0]].sort(), [...KEYS].sort());
	assert.equal(storage.getItem(STORAGE_KEY), null);
	assert.deepEqual({ ...new ArmsSettings({ storage }).values }, defaults());
	for (const key of KEYS) assert.equal(a.chosen(key), false);
});

test('malformed record yields defaults', () => {
	const records = [
		'{',
		'null',
		'42',
		'"text"',
		'[]',
		'{}',
		JSON.stringify({ v: 2, values: { fov: 100 } }),
		JSON.stringify({ values: { fov: 100 } }),
		JSON.stringify({ v: 1 }),
		JSON.stringify({ v: 1, values: [1, 2] }),
		JSON.stringify({ v: 1, values: 'fov' }),
		JSON.stringify({ v: 1, values: { fov: '100', aim: 3, invertY: 'yes', reticleColour: 'plaid', extra: 1 } }),
		'{"v":1,"values":{"__proto__":{"fov":80}}}'
	];
	for (const raw of records) {
		const s = new ArmsSettings({ storage: memory({ [STORAGE_KEY]: raw }) });
		assert.deepEqual({ ...s.values }, defaults(), raw);
	}
	// One good field among bad ones is kept.
	const mixed = new ArmsSettings({
		storage: memory({ [STORAGE_KEY]: JSON.stringify({ v: 1, values: { fov: 100, aim: 'often' } }) })
	});
	assert.deepEqual([mixed.get('fov'), mixed.get('aim')], [100, 'hold']);
	// No storage at all, and storage that throws on every call.
	const broken = {
		getItem() {
			throw new Error('denied');
		},
		setItem() {
			throw new Error('quota');
		},
		removeItem() {
			throw new Error('denied');
		}
	};
	for (const storage of [undefined, broken]) {
		const s = new ArmsSettings({
			storage,
			reducedMotion: () => {
				throw new Error('no media');
			}
		});
		assert.deepEqual({ ...s.values }, defaults());
		assert.equal(s.set('fov', 100), 100, 'a choice still holds for the page');
		s.reset();
		assert.equal(s.get('fov'), 90);
	}
});

test('view motion follows the system until chosen', () => {
	let reduced = true;
	const storage = memory();
	const s = new ArmsSettings({ storage, reducedMotion: () => reduced });
	assert.equal(s.get('viewMotion'), 'reduced');
	reduced = false;
	s.reload();
	assert.equal(s.get('viewMotion'), 'full');
	s.set('viewMotion', 'off');
	reduced = true;
	s.reload();
	assert.equal(s.get('viewMotion'), 'off', 'a choice outlasts the system preference');
	assert.equal(s.get('depthOfField'), false, 'an option never chosen still follows it');
});

// ---- the reticle and markers under colour-vision deficiencies ----

// Machado, Oliveira and Fernandes (2009), severity 1, applied to linear RGB.
const CVD = {
	normal: [
		[1, 0, 0],
		[0, 1, 0],
		[0, 0, 1]
	],
	protanopia: [
		[0.152286, 1.052583, -0.204868],
		[0.114503, 0.786281, 0.099216],
		[-0.003882, -0.048116, 1.051998]
	],
	deuteranopia: [
		[0.367322, 0.860646, -0.227968],
		[0.280085, 0.672501, 0.047413],
		[-0.01182, 0.04294, 0.968881]
	],
	tritanopia: [
		[1.255528, -0.076749, -0.178779],
		[-0.078411, 0.930809, 0.147602],
		[0.004733, 0.691367, 0.3039]
	]
};
const linear = (c) => ((c /= 255) <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
/** CIELAB (D65) of a colour as a viewer with the deficiency sees it. */
function seen(hex, m) {
	const n = parseInt(hex.slice(1), 16);
	const c = [n >> 16, (n >> 8) & 255, n & 255].map(linear);
	const [r, g, b] = m.map((row) => Math.min(1, Math.max(0, row[0] * c[0] + row[1] * c[1] + row[2] * c[2])));
	const f = (t) => (t > 0.008856 ? Math.cbrt(t) : 7.787 * t + 16 / 116);
	const X = f((0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.95047),
		Y = f(0.2126 * r + 0.7152 * g + 0.0722 * b),
		Z = f((0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.08883);
	return [116 * Y - 16, 500 * (X - Y), 200 * (Y - Z)];
}
/** The closest pair under each deficiency, by CIE76 colour difference. */
function closest(colours) {
	const out = {};
	for (const [name, m] of Object.entries(CVD)) {
		let worst = { d: Infinity };
		const keys = Object.keys(colours);
		for (let i = 0; i < keys.length; i++)
			for (let j = i + 1; j < keys.length; j++) {
				const a = seen(colours[keys[i]], m),
					b = seen(colours[keys[j]], m);
				const d = Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]);
				if (d < worst.d) worst = { d: +d.toFixed(1), pair: keys[i] + '/' + keys[j] };
			}
		out[name] = worst;
	}
	return out;
}
// A difference of 20 is plainly two colours side by side; 2.3 is the smallest anyone sees.
const APART = 20;

test('reticle presets stay apart under protanopia, deuteranopia and tritanopia', () => {
	assert.deepEqual(Object.keys(RETICLE_COLOURS), [...FIELDS.reticleColour.choices]);
	assert.ok(FIELDS.reticleColour.choices.length >= 4);
	const worst = closest(RETICLE_COLOURS);
	for (const [name, { d, pair }] of Object.entries(worst)) assert.ok(d >= APART, `${name}: ${pair} only ${d} apart`);
});

test('depth of field follows its switch and reduced effects', () => {
	// The decision of whether the pass exists at all, from the option and what is asked to be calmer.
	const calm = { flashes: false, motion: false };
	assert.equal(focusWanted({ depthOfField: true }, calm), true);
	assert.equal(focusWanted({ depthOfField: false }, calm), false);
	assert.equal(
		focusWanted({ depthOfField: true }, { flashes: true, motion: false }),
		false,
		'"Reduce impact flashes" removes it'
	);
	assert.equal(
		focusWanted({ depthOfField: true }, { flashes: false, motion: true }),
		false,
		"the system's reduced motion removes it, even chosen on"
	);
	for (const flashes of [false, true])
		for (const motion of [false, true]) assert.equal(focusWanted({ depthOfField: false }, { flashes, motion }), false);
	// Through the store: on by default, off when switched off or under the system's reduced motion, at once.
	let reduced = false;
	const store = new ArmsSettings({ storage: memory(), reducedMotion: () => reduced });
	const wanted = (flashes = false) => focusWanted(store.values, { flashes, motion: reduced });
	assert.equal(wanted(), true);
	assert.equal(wanted(true), false);
	store.set('depthOfField', false);
	assert.equal(wanted(), false);
	store.set('depthOfField', true);
	reduced = true;
	store.reload();
	assert.equal(store.get('depthOfField'), true, 'chosen on stays chosen');
	assert.equal(wanted(), false, 'but reduced motion still removes the pass');
	const fresh = new ArmsSettings({ storage: memory(), reducedMotion: () => true });
	assert.equal(fresh.get('depthOfField'), false, 'its default is off under reduced motion');
	// Strengths: nothing at the hip, rises with the sights without a jump, a reload's share is slight and eased, never through a scope.
	const f = new Focus();
	f.step({ dt: 1 / 60, aimed: 0, reloading: false, scope: 0 });
	assert.equal(f.needed, false, 'nothing at the hip');
	let last = 0;
	for (let i = 1; i <= 20; i++) {
		const t = i / 20,
			aimed = t * t * (3 - 2 * t);
		f.step({ dt: 1 / 60, aimed, reloading: false, scope: 0 });
		assert.ok(f.sights - last <= 0.16 && f.sights >= last, "the sights' share rises smoothly: " + f.sights);
		last = f.sights;
	}
	assert.equal(f.sights, 1);
	f.step({ dt: 1 / 60, aimed: 1, reloading: false, scope: 1 });
	assert.equal(f.sights, 0, 'through a scope the weapon is hidden and nothing is softened');
	f.reset();
	const reload = [];
	for (let i = 0; i < 30; i++) reload.push(f.step({ dt: 1 / 60, aimed: 0, reloading: true, scope: 0 }).reload);
	assert.ok(
		reload[0] > 0 && reload[0] < 0.1 && reload.at(-1) === 1,
		'the reload eases in over ' + FOCUS.reloadEase + ' s: ' + reload[0]
	);
	assert.ok(
		radii({ sights: 0, reload: 1 }, 1080).reload < radii({ sights: 1, reload: 0 }, 1080).sights / 3,
		'the distance softens only slightly'
	);
	f.step({ dt: 1 / 60, aimed: 0, reloading: true, scope: 1 });
	assert.equal(f.reload, 0, "a scope's picture is never softened");
	// Only parts nearer than the sight soften.
	assert.equal(nearness(0.4, 0.4), 0);
	assert.equal(nearness(2, 0.4), 0);
	assert.equal(nearness(0.1, 0.4), 1);
	assert.equal(nearness(0, 0.4), 0, 'where the weapon is not, nothing');
	assert.ok(nearness(0.25, 0.4) > 0 && nearness(0.25, 0.4) < 1);
});
