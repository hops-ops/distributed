import assert from 'node:assert/strict';
import test from 'node:test';
import { ARENA, BUTTON, RUN_PHASES } from '#mobpit';
import { castOf, rarity, readyFrame, runLines, summary } from '../src/mobpit/encounter.ts';
import { choose, fittingFrames, itemIndex, itemName, read, unowned, wardrobeFrame, wearing } from '../src/mobpit/outfit.ts';

// The wardrobe slots as the renderer's catalog lays them out. Only the keys
// and the choice counts matter here.
const slots = ARENA.items.map((item, i) => ({ key: item.slot, shift: i * 2, mask: 3, ranks: [0, 1, 2] }))
	.filter((slot, i, all) => all.findIndex((other) => other.key === slot.key) === i);
const run = (phase, more = {}) => ({ run: RUN_PHASES.indexOf(phase), wave: 2, left: 3, wait: 13, depth: 0, ...more });

test('the banner names every phase of a run and is silent outside an arena', () => {
	assert.equal(runLines(undefined), undefined);
	assert.equal(runLines(run('none')), undefined);
	assert.equal(runLines({ ...run('idle'), run: 99 }), undefined);
	assert.deepEqual(RUN_PHASES.slice(1).map((phase) => runLines(run(phase)).phase), RUN_PHASES.slice(1));
	assert.match(runLines(run('idle')).detail, /rune/);
	assert.equal(runLines(run('active')).title, `Wave 2 of ${ARENA.waves}`);
	assert.equal(runLines(run('active')).detail, '3 left');
	// Quarter seconds round up to whole seconds on the countdown.
	assert.match(runLines(run('breather')).detail, /^Next wave in 4 s/);
	assert.equal(runLines(run('idle', { depth: 2 })).title, 'Arena · depth 3');
	// Ready does something exactly when no wave is announced or in the room.
	assert.deepEqual(
		RUN_PHASES.slice(1).filter((phase) => runLines(run(phase)).ready),
		['idle', 'breather', 'victory', 'wipe']
	);
});

test('a ready frame is its own exclusive command', () => {
	const frame = readyFrame(false);
	assert.equal(frame.buttons, BUTTON.bedOne | BUTTON.bedTwo | BUTTON.noComp);
	assert.equal(readyFrame(true).buttons, frame.buttons | BUTTON.explore);
	assert.deepEqual([frame.mx, frame.my, frame.shot, frame.delayMs], [0, 0, 0, 0]);
	const blank = { look: 0, gear: 0, physique: 0 };
	for (const command of [wardrobeFrame(blank, false), ...fittingFrames(blank, false)]) {
		assert.notEqual(frame.buttons, command.buttons);
	}
});

test('the end-of-run card reports what the room counted', () => {
	const won = summary({ outcome: 1, waves: 3, depth: 1, kills: 12, damage: 480, loot: 2 });
	assert.equal(won.won, true);
	assert.equal(won.title, 'Arena cleared');
	assert.deepEqual(Object.fromEntries(won.rows), {
		Waves: `3 of ${ARENA.waves}`, Kills: '12', Damage: '480', Loot: '2', Depth: '2'
	});
	const lost = summary({ outcome: 2, waves: 1, depth: 0, kills: 4, damage: 90, loot: 0 });
	assert.equal(lost.won, false);
	assert.equal(lost.title, 'Wiped');
});

test('every arena item has a name, a rarity and a place in the wardrobe', () => {
	assert.ok(ARENA.items.length > 0 && ARENA.items.length <= 16, 'the owned mask is sixteen bits');
	for (const [i, item] of ARENA.items.entries()) {
		assert.equal(itemIndex(item.slot, item.choice), i);
		assert.notEqual(itemName(i), 'Unknown item', item.slot);
		assert.ok(rarity(item.rarity).name);
		const slot = slots.find((s) => s.key === item.slot);
		const gear = wearing(slots, 0, i);
		assert.equal(read(gear, slot), item.choice);
		// Worn but not owned is exactly what keeps the wardrobe from saving.
		assert.deepEqual(unowned(slots, gear, 0), [i]);
		assert.deepEqual(unowned(slots, gear, 1 << i), []);
		assert.equal(wearing(slots, gear, i), gear, 'putting it on twice changes nothing');
	}
	assert.equal(itemName(200), 'Unknown item');
	assert.equal(itemIndex('shirt', 1), -1, 'free choices are nobody\'s to own');
	assert.deepEqual(unowned(slots, choose(0, slots[0], 0), 0), []);
	assert.equal(rarity(9).name, 'Epic');
	assert.equal(rarity(-1).name, 'Common');
});

test('a run opens with a pack of monsters and mixes raiders in from the second wave', () => {
	const cast = (wave, size) => Array.from({ length: size }, (_, slot) => castOf(wave, slot));
	assert.deepEqual(cast(1, 3), ['stalker', 'stalker', 'stalker']);
	assert.deepEqual(cast(2, 4), ['raider', 'stalker', 'raider', 'stalker']);
	assert.deepEqual(cast(3, 5), ['mauler', 'raider', 'stalker', 'mauler', 'raider']);
	// Mobs keep their numbers across a zone's life: any run of them is mixed.
	for (let first = 0; first < 6; first++) {
		const seen = new Set(Array.from({ length: 3 }, (_, i) => castOf(3, first + i)));
		assert.deepEqual([...seen].sort(), ['mauler', 'raider', 'stalker']);
		assert.equal(new Set([castOf(2, first), castOf(2, first + 1)]).size, 2);
	}
	// Deeper arenas keep the last wave's cast.
	assert.equal(castOf(7, 0), 'mauler');
});
