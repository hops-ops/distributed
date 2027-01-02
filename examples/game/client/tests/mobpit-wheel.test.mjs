import assert from 'node:assert/strict';
import test from 'node:test';

import { charge, facing, HANDS, isCharge, rack, turn, WheelTab } from '../src/mobpit/arms/rack.ts';
import { controls } from '../src/mobpit/arms/controls.ts';
import { defaults } from '../src/mobpit/arms/arms-settings.ts';
import { binding, WHEEL_BUTTON, GRENADE_BUTTON } from '../src/mobpit/arms/bindings.ts';

const all = rack((id) => (id === 'hands' ? HANDS : isCharge(id) ? charge(id) : { id, name: id }));
const sizes = (sectors) => sectors.map((s) => s.items.length);
const rest = { held: true, x: 0, y: 0, step: 0 };
const picked = (sectors, wheel) => sectors[wheel.sector].items[wheel.at[wheel.sector]].id;
/** Every look at the controls in turn, and what the last one leaves. */
const after = (sectors, hand, ...looks) => looks.reduce((w, look) => turn(w, { ...rest, ...look }, sizes(sectors)), facing(sectors, hand));

test('a tap takes what is in hand, whatever that is', () => {
	for (const { items } of all) for (const { id } of items) {
		const tapped = after(all, id, {}, { held: false });
		assert.equal(tapped.open, false);
		assert.equal(picked(all, tapped), id);
	}
});

test('the stick points clockwise from the top, and the sector stays when it goes back to the middle', () => {
	const names = all.map((_, i) => {
		const angle = (i / all.length) * 2 * Math.PI;
		const wheel = after(all, 'hands', { x: Math.sin(angle), y: Math.cos(angle) }, { x: 0.2, y: 0.1 }, { held: false });
		return all[wheel.sector].name;
	});
	assert.deepEqual(names, all.map((s) => s.name));
	// The border between two sectors is half way, also where the ring closes.
	const at = (degrees) => after(all, 'hands', { x: Math.sin((degrees * Math.PI) / 180), y: Math.cos((degrees * Math.PI) / 180) }).sector;
	assert.deepEqual([at(-22), at(22), at(23), at(-23)], [0, 0, 1, 7]);
	// A stick that barely leans does not point.
	assert.equal(after(all, 'hands', { x: 0.3, y: 0.3 }).sector, 4);
});

test('steps go round the items of a sector, and each sector remembers its own', () => {
	const thrown = { x: -1, y: 1 };
	assert.equal(picked(all, after(all, 'hands', thrown)), 'blast');
	assert.equal(picked(all, after(all, 'hands', thrown, { step: 1 }, { step: 1 })), 'bore');
	assert.equal(picked(all, after(all, 'hands', thrown, { step: -1 })), 'smoke');
	assert.equal(picked(all, after(all, 'hands', thrown, { step: 5 })), 'blast');
	assert.equal(picked(all, after(all, 'hands', thrown, { step: 1 }, { x: 0, y: 1, step: 1 }, thrown)), 'bomb');
});

test('a sector with nothing in it is passed over', () => {
	const kit = rack((id) => (['hands', 'pistol', 'assault'].includes(id) ? { id, name: id } : undefined));
	assert.deepEqual(sizes(kit), [1, 0, 0, 0, 1, 1, 0, 0]);
	assert.equal(picked(kit, after(kit, 'pistol', { x: 1, y: 0 }, { step: 1 }, { held: false })), 'pistol');
	assert.equal(picked(kit, after(kit, 'pistol', { x: 0, y: 1 })), 'assault');
	// What it does not offer stays in hand until the stick points at something.
	assert.equal(after(kit, 'launcher', { step: 1 }, { held: false }).sector, -1);
	assert.equal(picked(kit, after(kit, 'launcher', { x: 0, y: 1 })), 'assault');
});


test('empty-hand Y belongs to riding or street defense, and wheel buttons need a fresh press', t => {
	const controller = new AbortController();
	const pad = { connected: true, mapping: 'standard', id: 'Xbox', axes: [0, 0, 0, 0],
		buttons: Array.from({ length: 17 }, () => ({ pressed: false, value: 0 })) };
	Object.defineProperty(navigator, 'getGamepads', { configurable: true, value: () => [pad] });
	globalThis.window = new EventTarget();
	globalThis.document = Object.assign(new EventTarget(), { hidden: false });
	t.after(() => {
		controller.abort();
		delete globalThis.window;
		delete globalThis.document;
		delete navigator.getGamepads;
	});
	let hand, choosing = false, defending = false, rideNearby = false, paired = false;
	const equipped = [], training = [];
	let time = 0;
	t.mock.method(performance, 'now', () => time);
	const input = controls({
		canvas: new EventTarget(), signal: controller.signal, options: defaults,
		paused: () => paired, choosing: () => choosing, interactOnY: () => defending || rideNearby,
		modal: () => false, current: () => hand, primary: () => 'assault', paired: () => false,
		equip: id => { equipped.push(id); hand = id; }, stow: () => { hand = undefined; },
		previous: assert.fail, panel: assert.fail, navigate: assert.fail,
		skip: assert.fail, training: (...args) => { training.push(args); return true; }, gesture() {}, press() {}, turn() {},
		aim: () => ({ yaw: 0, pitch: 0, ads: 0, focal: 1 })
	});
	const poll = (...held) => {
		pad.buttons = pad.buttons.map((_, i) => ({ pressed: held.includes(i), value: Number(held.includes(i)) }));
		input.pad(1 / 60, { x: 0, y: 0, z: 0 }, []);
	};
	for (const role of ['ride', 'defense', 'pair']) {
		rideNearby = role === 'ride';
		defending = role === 'defense';
		paired = role === 'pair';
		poll(3);
		poll();
	}
	assert.deepEqual(equipped, []);
	rideNearby = defending = paired = false;
	choosing = true;
	poll(3, WHEEL_BUTTON, 7);
	choosing = false;
	poll(3, 7);
	assert.deepEqual(equipped, [], 'closing the wheel cannot draw or cycle a weapon with held Y');
	poll();
	poll(3);
	assert.deepEqual(equipped, ['assault']);
	poll();
	rideNearby = defending = true;
	poll(3);
	assert.equal(equipped.length, 2, 'armed Y still cycles the weapon');
	rideNearby = defending = false;
	poll();
	poll(7);
	choosing = true;
	poll(WHEEL_BUTTON, 7);
	choosing = false;
	poll(7);
	assert.equal(input.sample().fire, false, 'a queued trigger tap cannot survive a wheel selection between command samples');
	poll();
	poll(7);
	assert.equal(input.sample().fire, true, 'a fresh trigger press fires normally');
	poll();
	input.sample();
	poll(WHEEL_BUTTON);
	time += 200;
	poll(WHEEL_BUTTON);
	poll();
	assert.equal(input.sample().grenade, false, 'LB never throws a grenade');
	assert.equal(input.sample().kind, false);
	poll(GRENADE_BUTTON);
	time += 10;
	poll();
	assert.equal(input.sample().kind, true, 'RB tap switches grenade type');
	poll(GRENADE_BUTTON);
	time += 200;
	poll(GRENADE_BUTTON);
	assert.equal(input.sample().grenade, true, 'RB hold throws');
	poll();
	input.sample();
	poll(GRENADE_BUTTON, 13);
	assert.deepEqual(training.pop(), ['KeyJ', true, true], 'RB + down requests Warden training');
	poll();
	input.sample();
	poll(GRENADE_BUTTON);
	time += 10;
	choosing = true;
	poll(WHEEL_BUTTON, GRENADE_BUTTON, 12, 13, 14);
	choosing = false;
	poll(GRENADE_BUTTON, 12, 13, 14);
	assert.equal(input.sample().kind, false, 'wheel cannot make a synthetic RB tap');
	assert.equal(input.sample().grenade, false);
	assert.ok(hand, 'held D-pad up cannot holster after the wheel closes');
	assert.equal(training.length, 0, 'held D-pad down cannot trigger practice after close');
	poll();
	poll(GRENADE_BUTTON);
	time += 10;
	poll();
	assert.equal(input.sample().kind, true, 'fresh RB works after release');
});


test('shared Tab taps focus and holds select the wheel', () => {
	const input = new WheelTab();
	let focused = 0;
	const focus = () => focused++;
	input.pressTab(0, focus);
	assert.equal(input.heldTab(199), false);
	input.releaseTab(199)?.();
	assert.equal(focused, 1);
	assert.equal(input.tab, false);
	input.pressTab(300, focus);
	input.pressTab(400, focus); // An OS repeat does not reset the threshold.
	assert.equal(input.heldTab(500), true);
	assert.equal(input.releaseTab(510), undefined);
	assert.equal(focused, 1);
	input.pressTab(600, focus);
	input.cancelTab(); // Blur, pause, pad wheel or disposal.
	assert.equal(input.releaseTab(650), undefined);
	assert.equal(input.heldTab(1000), false);
	input.pressTab(1100); // Ordinary Tab (no pedestrian) opens immediately.
	assert.equal(input.heldTab(1100), true);
	assert.equal(input.releaseTab(1101), undefined);

	assert.equal(WHEEL_BUTTON, 4);
	assert.equal(GRENADE_BUTTON, 5);
	assert.deepEqual(binding('wheel').pad, { label: 'LB hold', buttons: ['lb'] });
	assert.deepEqual(binding('throw').pad, { label: 'RB hold', buttons: ['rb'] });
	assert.deepEqual(binding('kind').pad, { label: 'RB tap', buttons: ['rb'] });
});
