/**
 * What the third review of the offline command queue (#666) found at bfcfe3705. Each test
 * states a rule of the README that the product does not keep. They fail, so they are
 * skipped: `OFFLINE_REVIEW=1 node --test tests/offline-commands-review-3.test.mjs`.
 */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { CommandWorld, commandPage, kept } from './fixtures/offline-commands.mjs';
import { SAVED } from './fixtures/offline-world.mjs';

const MINUTE = 60_000;
const finding = (text) => ({ skip: process.env.OFFLINE_REVIEW === undefined && text });

globalThis.reportError = () => undefined;

const ran = (world) => world.service.ran.map(({ input }) => input.title);
const edit = (page, title, options) => page.issue('todo.rename', { id: '1', title }, options);

async function visited() {
	const world = new CommandWorld();
	const page = commandPage(world);
	page.render('tasks');
	await world.advance(SAVED);
	return { world, page };
}

/*
 * H1. Whose command it is that waits for its store to open. Without a store the first ends
 * with `REPLICA_COMMAND_SCOPE_INVALIDATED` and the second, as the README says of a page that
 * has just begun, with `REPLICA_COMMAND_AUTHORITY_UNAVAILABLE`. The second was seen in
 * Chromium and WebKit too, against the real origin, as soon as another tab kept the disk busy.
 */

for (const named of [true, false]) {
	for (const disk of ['opens at once', 'does not answer']) {
		const page = named ? 'the server had named her to' : 'was just loaded for her';
		test(`a command of ada does not run for bob, who is signed in by now, if ${named ? page + ' the page' : 'the page ' + page}, and the disk ${disk}`,
			finding('H1: it waits for the store, is prepared for bob then, runs, and its caller hears that it did'),
			async () => {
				const world = new CommandWorld();
				if (!named) world.session = 'bob';
				const page = commandPage(world, { user: 'ada', offline: false });
				if (disk === 'does not answer') page.tab.told = () => false;
				if (named) {
					page.render('external');
					await world.advance(SAVED);
					assert.equal(page.replica.scope.user, 'ada');
					// In another tab.
					world.session = 'bob';
				}
				page.render('tasks');
				page.openOffline('ada');
				const { commandId } = edit(page, "ada's words");
				await world.advance(2 * MINUTE);
				assert.equal(page.state.reason, 'user-mismatch');
				assert.deepEqual(world.service.ran, []);
				assert.equal(typeof page.outcomes.get(commandId), 'string');
			}
		);
	}
}

/* H2. The order of issue, if the disk fails while it has a command. */

for (const [name, fail] of [
	['does not answer', (world, page) => void (page.tab.told = () => false)],
	['cannot be opened', (world) => void (world.profile.fail.open = new DOMException('no', 'UnknownError'))]
]) {
	test(`an edit does not run before the one that an earlier visit has left, if the disk ${name}`,
		finding('H2: the newer edit is answered, and the older one replaces it on the next visit'),
		async () => {
			const { world, page } = await visited();
			world.online = false;
			edit(page, 'older');
			await world.advance(SAVED);
			await page.close();

			world.online = true;
			const second = commandPage(world);
			fail(world, second);
			second.render('tasks');
			// The store is on its way, or has failed by now.
			await world.advance(SAVED);
			edit(second, 'newer');
			await world.advance(MINUTE);
			await second.close();
			delete world.profile.fail.open;

			const third = commandPage(world);
			third.render('tasks');
			await world.advance(MINUTE);
			assert.notDeepEqual(ran(world), ['newer', 'older']);
		}
	);
}

test('an edit does not run before one that waits on the disk, after the store of its page has failed',
	finding('H2: the newer edit is answered, and the older one replaces it on the next visit'),
	async () => {
		const { world, page } = await visited();
		world.failing = true;
		const { commandId } = edit(page, 'older');
		await world.advance(SAVED);
		page.tab.told = () => false;
		page.tab.dispatch('visibilitychange');
		await world.advance(MINUTE);
		assert.equal(page.state.reason, 'storage-failed');
		assert.equal(page.outcomes.get(commandId), 'REPLICA_COMMAND_OUTCOME_PENDING');
		world.failing = false;
		edit(page, 'newer');
		await world.advance(MINUTE);
		await page.close();

		const next = commandPage(world);
		next.render('tasks');
		await world.advance(MINUTE);
		assert.notDeepEqual(ran(world), ['newer', 'older']);
	}
);

/* H3. The first command of an old page after a deployment. */

for (const offline of [false, {}]) {
	test(`a page ${offline ? 'with' : 'without'} a store shows its rows after a later version has refused its command`,
		finding('H3: every query of the page is empty and has an error, also those that the command does not touch'),
		async () => {
			const world = new CommandWorld();
			const page = commandPage(world, { offline });
			page.render('tasks');
			page.render('external');
			await world.advance(SAVED);
			const before = structuredClone(page.shown('external').data);
			// The engine compares the scope, which has the schema, before anything else.
			world.service.schema = `sha256:${'7'.repeat(64)}`;
			world.answers = (query) =>
				query.startsWith('Client_')
					? Response.json({
							data: null,
							errors: [{ message: 'no', extensions: { code: 'SESSION_CHANGED' } }],
							...world.service.envelope('ada', 'x')
						})
					: undefined;
			edit(page, 'x');
			await world.advance(SAVED);
			assert.deepEqual(page.shown('external').data, before);
		}
	);
}

/* H4, H5. Two numbers of the README. */

test('a signal ends the wait for a disk that does not answer within 30 seconds, also if the store was replaced',
	finding('H4: after 60 seconds, for the next store waits for the last one'),
	async () => {
		const { world, page } = await visited();
		page.tab.told = () => false;
		edit(page, 'first');
		await world.advance(100);
		page.openOffline('ada');
		const gives = new AbortController();
		const { commandId } = edit(page, 'second', { signal: gives.signal });
		await world.advance(100);
		gives.abort();
		await world.advance(31_000);
		assert.notEqual(page.outcomes.get(commandId), 'pending');
	}
);

test('at most 256 commands wait on a page, those of other tabs included',
	finding('H5: as many as 256 for each tab, if they are issued at the same time'),
	async () => {
		const world = new CommandWorld();
		const pages = [0, 1, 2].map(() => commandPage(world));
		for (const page of pages) page.render('tasks');
		await world.advance(SAVED);
		world.online = false;
		for (const [tab, page] of pages.entries()) {
			for (let number = 0; number < 100; number += 1) {
				page.issue('todo.create', { title: `${tab}/${number}`, done: 'no' });
			}
		}
		await world.advance(SAVED);
		assert.ok(kept(world).length <= 256, `${kept(world).length} wait`);
	}
);

/* This one holds. Without it nothing noticed that the line which sees to it was gone. */

test('a command is not sent once more where the server does not name the user: it may be another one', async () => {
	const world = new CommandWorld();
	world.service.names = () => false;
	const page = commandPage(world, { offline: false });
	page.render('tasks');
	await world.advance(SAVED);
	// Another tab has signed somebody else in, and this page has the cookie.
	world.session = 'bob';
	const { commandId } = edit(page, 'of ada');
	await world.advance(MINUTE);
	assert.equal(page.outcomes.get(commandId), 'REPLICA_COMMAND_SCOPE_INVALIDATED');
	assert.deepEqual(world.service.ran, []);
	assert.equal(page.sent.length, 1);
});
