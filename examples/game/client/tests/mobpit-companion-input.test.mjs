import assert from 'node:assert/strict';
import test from 'node:test';
import { BUTTON } from '#mobpit';
import { CompanionOrders, greeting, greetingBlocked, petCharm, petCoat, petKind } from '../src/mobpit/companion-input.ts';

test('reconnecting sends the latest choice and stops on confirmation, timeout or death', () => {
	const orders = new CompanionOrders();
	orders.choose(1, 0);
	assert.equal(orders.take(0, true, false).shot, 1);
	orders.choose(3, 100);
	orders.choose(5, 200);
	for (let t = 200; t < 8000; t += 100) assert.equal(orders.take(t, false, false), undefined);
	orders.observe(1, false);
	assert.equal(orders.take(8000, true, true).shot, 6);
	assert.equal(orders.take(8100, true, true), undefined);
	assert.equal(orders.take(8900, true, true).shot, 6);
	orders.observe(5, false);
	assert.equal(orders.take(9800, true, true), undefined);
	orders.choose(4, 10000);
	assert.equal(orders.take(23000, true, false), undefined);
	orders.choose(2, 24000);
	orders.observe(5, true);
	assert.equal(orders.take(24001, true, false), undefined);
});

test('a quick return to the original pet still sends the final order', () => {
	const orders = new CompanionOrders();
	for (const [kind, shot] of [[0, 0], [1, 1], [2, 2], [3, 4], [4, 5], [5, 6]]) {
		orders.choose(kind, 0);
		orders.observe(kind, false);
		assert.deepEqual(orders.take(0, true, true), {
			mx: 0, my: 0, yaw: 0, pitch: 0, shot, delayMs: 0,
			buttons: BUTTON.bedTwo | BUTTON.noComp | BUTTON.dive | BUTTON.explore
		});
		orders.observe(kind, false);
		assert.equal(orders.choice, undefined);
	}
});

test('a cast cannot replay on reconnect, change pets or override a pending selection', () => {
	const orders = new CompanionOrders();
	orders.cast(4);
	assert.equal(orders.take(0, false, false), undefined);
	assert.equal(orders.take(1, true, false), undefined);
	orders.cast(4);
	orders.observe(3, false);
	assert.equal(orders.take(2, true, false), undefined);
	orders.choose(3, 10);
	orders.cast(4);
	assert.equal(orders.take(11, true, false).shot, 4);
	orders.observe(3, false);
	assert.equal(orders.take(12, true, false), undefined);
	orders.cast(3);
	assert.equal(orders.take(13, true, false).shot, 3);
	assert.equal(orders.take(1000, true, false), undefined);
});

test('a coat binds to the current species, gives way to a cast and expires on switch', () => {
	const orders = new CompanionOrders();
	orders.recolor(2, 1, 0);
	orders.recolor(4, 3, 0);
	assert.equal(orders.take(0, true, false), undefined);
	orders.recolor(4, 1, 1);
	orders.recolor(4, 2, 2);
	orders.cast(4);
	assert.equal(orders.take(3, true, false).shot, 3);
	assert.equal(orders.take(4, true, false).shot, 0x114);
	orders.observe(4, false);
	assert.equal(orders.choice, 4);
	assert.equal(orders.coat, 2);
	orders.observe(20, false);
	assert.equal(orders.choice, undefined);
	orders.choose(4, 12);
	orders.recolor(3, 1, 15);
	assert.equal(orders.take(16, true, false).shot, 5);
	orders.observe(12, false);
	assert.equal(orders.choice, undefined);
	orders.recolor(4, 0, 20);
	orders.observe(5, false);
	assert.equal(orders.take(22, true, false), undefined);
});

test('a coat and a charm confirm independently, even with master trim', () => {
	const orders = new CompanionOrders();
	orders.equip(5, 2, 0);
	orders.recolor(5, 1, 20);
	assert.equal(orders.take(21, true, false).shot, 0x215);
	assert.equal(orders.take(22, true, false).shot, 0x10d);
	orders.observe(13, false);
	assert.equal(orders.coat, undefined);
	assert.equal(orders.charm, 2);
	assert.equal(orders.take(821, true, false).shot, 0x215);
	const mastered = 13 | 64 | 128;
	orders.observe(mastered, false);
	assert.equal(orders.choice, undefined);
	assert.equal(orders.take(2000, true, false), undefined);
	assert.deepEqual([petKind(mastered), petCoat(mastered), petCharm(mastered)], [5, 1, 2]);
	orders.recolor(5, 2, 2010);
	assert.equal(orders.take(2011, true, false).shot, 0x115);
	orders.observe(21 | 64 | 128, false);
	assert.equal(orders.coat, undefined);
});

test('a rejected or stale charm cannot be applied after switching, dying or a timeout', () => {
	const orders = new CompanionOrders();
	for (const [kind, charm] of [[0, 1], [6, 2], [1, 3], [1, -1]]) orders.equip(kind, charm, 0);
	assert.equal(orders.take(10, true, false), undefined);
	orders.equip(1, 1, 50);
	orders.rejectCharm(2);
	orders.cast(1);
	assert.equal(orders.take(51, true, false).shot, 3);
	assert.equal(orders.take(52, true, false).shot, 0x209);
	orders.rejectCharm(1);
	assert.equal(orders.charm, undefined);
	for (const [appearance, dead] of [[2, false], [1, true]]) {
		orders.equip(1, 0, 100);
		orders.observe(appearance, dead);
		assert.equal(orders.take(150, true, false), undefined);
	}
	orders.equip(1, 0, 1000);
	assert.equal(orders.take(14000, true, false), undefined);
	orders.choose(1, 15000);
	orders.equip(4, 2, 15001);
	assert.equal(orders.take(15002, true, false).shot, 1);
});

test('greetings name one pet, never replay and always yield to a cast', () => {
	for (const kind of [1, 2, 3, 4, 5]) {
		const orders = new CompanionOrders();
		assert.equal(orders.greet(kind), true);
		orders.observe(kind | 64, false);
		assert.equal(orders.take(50, true, false).shot, 0x300 | kind);
		assert.equal(orders.take(850, true, false), undefined);
		for (const first of ['greet', 'cast']) {
			orders[first](kind);
			orders[first === 'cast' ? 'greet' : 'cast'](kind);
			assert.equal(orders.take(950, true, false).shot, 3);
			assert.equal(orders.take(951, true, false), undefined);
		}
		orders.greet(kind);
		assert.equal(orders.take(1000, false, true), undefined);
		assert.equal(orders.take(1001, true, true), undefined);
		for (const [next, dead] of [[kind, true], [0, false], [1 + (kind % 5), false]]) {
			orders.greet(kind);
			orders.observe(next, dead);
			assert.equal(orders.take(1100, true, false), undefined);
		}
		orders.greet(kind);
		orders.choose(0, 1200);
		assert.equal(orders.greet(kind), false);
		assert.equal(orders.take(1201, true, false).shot, 0);
		assert.equal(orders.take(1202, true, false), undefined);
	}
	for (const stamp of [0, 1, 30, 31, 33, 64, 93]) {
		assert.equal(greeting(0x504300 | stamp), stamp === 1 || stamp === 30);
		assert.equal(greetingBlocked(0x504300 | stamp), stamp === 31);
	}
});
