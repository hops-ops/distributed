import assert from 'node:assert/strict';
import test from 'node:test';

import { charge, facing, HANDS, isCharge, rack, turn } from '../src/mobpit/arms/rack.ts';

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
