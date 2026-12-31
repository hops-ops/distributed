/**
 * What the fourth review of the offline copy (PR #623) tried. A test that is
 * skipped fails today: it proves the finding that its reason names.
 */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { macrotask } from './fixtures/fake-browser.mjs';
import { ASKED, SAVED, World } from './fixtures/offline-world.mjs';

const json = JSON.stringify;

/** Let answers that do not wait for a timer of the page arrive. */
async function arrive() {
	for (let turn = 0; turn < 20; turn += 1) await macrotask();
}

/** A world in which `user` saw `queries` and closed the page. */
async function visited(user, queries, world = new World()) {
	world.session = user;
	const page = world.open();
	for (const query of queries) page.render(query);
	await world.advance(SAVED);
	await page.close();
	return world;
}

/** Every query answers when, and as, the test says. */
function answerByHand(world) {
	const waiting = new Map();
	const { service } = world;
	const answer = service.answer.bind(service);
	service.answer = (user, query) => {
		const { promise, resolve, reject } = Promise.withResolvers();
		waiting.set(query, {
			answer: (as = user) => resolve(answer(as, query)),
			unreached: () => reject(new TypeError('Failed to fetch'))
		});
		return promise;
	};
	return waiting;
}

/* 1. The copy of another user on the screen. */

test('a page never shows the copy of the user before, whichever of its requests fails', async () => {
	const seen = [];
	for (let turns = 0; turns < 30; turns += 1) {
		const world = await visited('bob', ['all', 'count']);
		assert.equal(world.copy.user, 'bob');

		// Ada is signed in now, and the application names her: everybody is right.
		world.session = 'ada';
		const page = world.open();
		const waiting = answerByHand(world);
		const watch = page.render('count');
		watch.subscribe(({ data }) => seen.push(json(data)));
		page.render('all');
		await arrive();
		assert.deepEqual([...waiting.keys()].sort(), ['all', 'count'], 'both are on their way');

		// She turns to the tab, so the page looks at the disk. Meanwhile one request
		// is lost, and the other is answered.
		page.tab.dispatch('visibilitychange');
		waiting.get('count').unreached();
		for (let turn = 0; turn < turns; turn += 1) await macrotask();
		waiting.get('all').answer();
		await arrive();
		await arrive();
	}
	assert.deepEqual(seen.filter((data) => data.includes('bob')), []);
});

test('nor rows that the same user saw under other rights, once an answer has named the rights', async () => {
	const seen = [];
	for (let turns = 0; turns < 30; turns += 1) {
		const world = await visited('ada', ['all', 'count']);
		// Her rights were taken from her since.
		world.service.role = 'guest';
		const page = world.open();
		const waiting = answerByHand(world);
		const watch = page.render('count');
		page.render('all');
		await arrive();
		waiting.get('count').unreached();
		for (let turn = 0; turn < turns; turn += 1) await macrotask();
		waiting.get('all').answer();
		await arrive();
		await arrive();
		if (page.shown('all').status !== 'ready') continue;
		assert.equal(page.replica.scope.authorizationGeneration, 'rights:guest');
		if (watch.get().complete) seen.push([turns, json(watch.get().data), page.state]);
	}
	assert.deepEqual(seen, []);
});
