import assert from 'node:assert/strict';
import test from 'node:test';
import { BUTTON } from '#mobpit';
import { CompanionOrders } from '../src/mobpit/companion-input.ts';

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
