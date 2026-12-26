// The firearms walkthrough (ARMS-REQ-025, walkthrough.ts) and the one table of
// bindings it, the HUD's key row and the Firearms panel read (bindings.ts).
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';

import { STEPS, STORAGE_KEY, TRAVEL, TURN, Walkthrough, readFlag } from '../src/mobpit/arms/walkthrough.ts';
import { BINDINGS, ROW, glyph, keyRow } from '../src/mobpit/arms/bindings.ts';
import { STORAGE_KEY as SETTINGS_KEY } from '../src/mobpit/arms/arms-settings.ts';

const memory = (seed = {}) => {
	const m = new Map(Object.entries(seed));
	return {
		getItem: (k) => (m.has(k) ? m.get(k) : null),
		setItem: (k, v) => m.set(k, String(v)),
		removeItem: (k) => m.delete(k),
		map: m
	};
};
/** Where the traveller stands: on the range, a rifle drawn, grenades allowed, a magazine to seat. */
const range = (o = {}) => ({
	match: false,
	blocked: false,
	armed: true,
	gun: true,
	grenades: true,
	reloadable: true,
	...o
});
const still = (o = {}) => ({
	turned: 0,
	moved: 0,
	ads: false,
	shots: 0,
	reloading: false,
	weapon: 'rifle',
	throws: 0,
	lean: 0,
	...o
});

/** What doing each step looks like, as the frame after it is seen. */
function doing(step, seen) {
	switch (step) {
		case 'look':
			return { ...seen, turned: TURN + 0.01 };
		case 'move':
			return { ...seen, moved: TRAVEL + 0.01 };
		case 'aim':
			return { ...seen, ads: true };
		case 'fire':
			return { ...seen, shots: seen.shots + 1 };
		case 'reload':
			return { ...seen, reloading: true };
		case 'swap':
			return { ...seen, weapon: seen.weapon === 'rifle' ? 'assault' : 'rifle' };
		case 'throw':
			return { ...seen, throws: seen.throws + 1 };
		case 'lean':
			return { ...seen, lean: 1 };
	}
}

test('each_step_completes_by_doing_it', () => {
	const store = memory(),
		w = new Walkthrough(store),
		where = range();
	assert.deepEqual([...STEPS], ['look', 'move', 'aim', 'fire', 'reload', 'swap', 'throw', 'lean']);
	assert.equal(w.start(), true);
	let seen = still();
	w.observe(seen, where);
	for (const [i, step] of STEPS.entries()) {
		assert.equal(w.current(where), step, `the card asks for ${step}`);
		assert.equal(w.card(where, 'keyboard').index, i + 1);
		// Standing still, or doing the other steps, does not complete it.
		for (let f = 0; f < 30; f++) w.observe(seen, where);
		for (const other of STEPS.filter((s) => s !== step && !['look', 'move'].includes(s) && !w.done.has(s))) {
			const back = { ...seen };
			w.observe(doing(other, seen), where);
			w.observe(back, where);
		}
		assert.equal(w.done.has(step), false, `${step} is not done by anything else`);
		seen = doing(step, seen);
		w.observe(seen, where);
		assert.equal(w.done.has(step), true, `${step} is done by doing it`);
		// Back to rest for the next.
		seen = { ...seen, ads: false, reloading: false, lean: 0, turned: 0, moved: 0 };
		w.observe(seen, where);
	}
	assert.equal(w.running, false);
	assert.equal(w.finished, true);
	assert.equal(w.card(where, 'keyboard'), undefined);
	assert.deepEqual(JSON.parse(store.getItem(STORAGE_KEY)), { v: 1, state: 'done' });
	// Kept beside the settings.
	assert.equal(STORAGE_KEY.replace('walkthrough', 'settings'), SETTINGS_KEY);
	// Finished, it never starts again on this device.
	const again = new Walkthrough(store);
	assert.equal(again.start(), false);
	assert.equal(again.card(where, 'keyboard'), undefined);
});

test('it_never_returns_after_a_skip', () => {
	const store = memory(),
		w = new Walkthrough(store);
	w.start();
	w.observe(still(), range());
	w.observe(doing('look', still()), range());
	w.skip();
	assert.equal(w.running, false);
	assert.equal(w.card(range(), 'keyboard'), undefined);
	assert.equal(w.start(), false, 'not this page');
	assert.equal(new Walkthrough(store).start(), false, 'nor the next');
	assert.deepEqual(JSON.parse(store.getItem(STORAGE_KEY)), { v: 1, state: 'skipped' });
	// A skip after finishing changes nothing, and a second skip writes nothing new.
	store.setItem(STORAGE_KEY, JSON.stringify({ v: 1, state: 'done' }));
	const done = new Walkthrough(store);
	done.skip();
	assert.equal(readFlag(store), 'done');
});

test('a malformed flag reads as not done and never throws', () => {
	for (const raw of [
		'',
		'not json',
		'{',
		'null',
		'42',
		'[]',
		'{"v":2,"state":"done"}',
		'{"v":1,"state":"maybe"}',
		'{"state":"done"}'
	]) {
		const store = memory({ [STORAGE_KEY]: raw });
		assert.equal(readFlag(store), undefined, raw);
		assert.equal(new Walkthrough(store).start(), true, raw);
	}
	const blocked = {
		getItem() {
			throw new Error('denied');
		},
		setItem() {
			throw new Error('denied');
		},
		removeItem() {}
	};
	assert.equal(readFlag(blocked), undefined);
	const w = new Walkthrough(blocked);
	assert.equal(w.start(), true);
	assert.doesNotThrow(() => w.skip());
	assert.equal(w.finished, true, 'skipped for this page even when storage refuses');
	assert.equal(new Walkthrough(undefined).start(), true);
});

test('the card names the device in use and switches with it', () => {
	const w = new Walkthrough(memory());
	w.start();
	const where = range();
	w.observe(still(), where);
	w.observe(doing('look', still()), where);
	w.observe(doing('move', still()), where);
	// Aim: the same frame's card for each device, from the one table.
	const keys = w.card(where, 'keyboard'),
		xbox = w.card(where, 'xbox'),
		ps = w.card(where, 'playstation');
	assert.equal(keys.step, 'aim');
	assert.deepEqual([keys.glyphs, xbox.glyphs, ps.glyphs], [['RMB'], ['LT'], ['L2']]);
	assert.match(keys.text, /RMB/);
	assert.match(xbox.text, /\bLT\b/);
	assert.match(ps.text, /L2/);
	assert.equal(keys.skip, 'Backspace skips');
	assert.match(xbox.skip, /Menu › Firearms/);
	for (const step of ['fire', 'reload', 'swap', 'throw', 'lean']) {
		const a = BINDINGS.find((b) => b.action === step);
		assert.equal(glyph(step, 'keyboard'), a.keys.label);
		assert.equal(glyph(step, 'xbox'), a.pad.label);
	}
	assert.equal(glyph('reload', 'playstation'), '□');
	// The HUD's row is the same table: switching the device switches every glyph.
	assert.match(keyRow('keyboard', true), /<kbd>LMB<\/kbd>Fire/);
	assert.match(keyRow('xbox', true), /<kbd>RT<\/kbd>Fire/);
	assert.match(keyRow('playstation', true), /<kbd>R2<\/kbd>Fire/);
	assert.doesNotMatch(keyRow('keyboard', false), /Grenade/);
});

test('it never asks for a step that is impossible where the player stands', () => {
	const w = new Walkthrough(memory());
	w.start();
	let seen = still({ weapon: 'fists' });
	// Unarmed: look and move are asked; the firearm steps never, the card asks to draw one.
	const unarmed = range({ armed: false, gun: false });
	w.observe(seen, unarmed);
	for (const step of ['look', 'move']) {
		assert.equal(w.current(unarmed), step);
		seen = doing(step, seen);
		w.observe(seen, unarmed);
		seen = { ...seen, turned: 0, moved: 0 };
	}
	assert.equal(w.current(unarmed), 'draw');
	assert.equal(w.card(unarmed, 'keyboard').glyphs[0], '`');
	assert.equal(w.card(unarmed, 'xbox').glyphs[0], 'Y');
	// Away from the range and the yard: no throw is asked. The rest come first.
	const away = range({ grenades: false, reloadable: false });
	seen = { ...seen, weapon: 'rifle' };
	w.observe(seen, away);
	const asked = [];
	for (let i = 0; i < 12 && w.current(away) && !['draw', 'elsewhere'].includes(w.current(away)); i++) {
		const step = w.current(away);
		asked.push(step);
		assert.ok(Walkthrough.possible(step, away), step);
		seen = doing(step, seen);
		w.observe(seen, away);
		seen = { ...seen, ads: false, reloading: false, lean: 0 };
		w.observe(seen, away);
	}
	assert.deepEqual(asked, ['aim', 'fire', 'swap', 'lean'], 'no reload with nothing to seat, no throw away from the range');
	// With nothing doable here, it points to where: it never asks to throw.
	assert.equal(w.current(away), 'elsewhere');
	assert.doesNotMatch(w.card(away, 'keyboard').text, /Hold|pull/);
	// With a magazine to seat, the reload; on the range, the throw.
	assert.equal(w.current({ ...away, reloadable: true }), 'reload');
	assert.equal(w.current(range({ reloadable: false })), 'throw');
	// Never in a match, never over busy hands: no card, and doing it there completes nothing.
	for (const busy of [range({ match: true }), range({ blocked: true })]) {
		assert.equal(w.card(busy, 'keyboard'), undefined);
		w.observe(doing('throw', seen), busy);
		assert.equal(w.done.has('throw'), false);
	}
});
