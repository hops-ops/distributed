/**
 * The rules `src/offline/index.ts` states, one by one. `offline-model.test.mjs`
 * checks that they hold together in any order.
 */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createDistributedClient } from '../dist/client.js';
import { GraphqlHttpError, GraphqlNetworkError, GraphqlWsError } from '../dist/index.js';
import { openOffline } from '../dist/offline/index.js';
import { createDistributedReplica } from '../dist/replica/index.js';
import { replicaOffline } from '../dist/replica/offline-hook.js';
import { bounded, macrotask } from './fixtures/fake-browser.mjs';
import {
	ASKED,
	DATABASE,
	HELD,
	HOUR,
	LIFETIME,
	NOT_STORED,
	OPENING,
	OPTED_IN,
	SAVED,
	STORED,
	World,
	artifact,
	sessionOf
} from './fixtures/offline-world.mjs';
import { replicaCommandDirectProjection } from '../dist/replica/command-runtime/symbols.js';
import { COMMAND_SCHEMA_HASH, commandArtifact, commandRuntime } from './fixtures/replica-commands.mjs';

const json = JSON.stringify;
const MINUTE = HOUR / 60;

/** A world in which `user` saw `queries` and closed the page. */
async function visited(queries = ['all'], options = {}) {
	const world = new World();
	const page = world.open(options);
	for (const query of queries) page.render(query);
	await world.advance(SAVED);
	const seen = Object.fromEntries(queries.map((query) => [query, json(page.shown(query).data)]));
	await page.close();
	return { world, seen };
}

/** The first frame of a live query of ada's. */
function liveFrame(world, query) {
	const frame = world.service.answer('ada', query);
	const { distributed } = frame.extensions;
	distributed.operation = `live:${query}`;
	distributed.live = { mode: 'snapshot', reset: true, cursors: [] };
	Object.assign(distributed.snapshot, { indexesComparable: false, indexes: [] });
	return frame;
}

/** Open a page without a network and show `queries`. */
async function reopened(world, queries = ['all'], options = {}) {
	world.online = false;
	const page = world.open(options);
	for (const query of queries) page.render(query);
	await world.settle();
	return page;
}

/** Hold back what the disk tells `tab` about opening it, until the returned call. */
function slowToOpen(tab) {
	const { indexedDB } = tab;
	const opened = Promise.withResolvers();
	tab.indexedDB = {
		open: (...args) => {
			const request = indexedDB.open(...args);
			return new Proxy(request, {
				get: (_, name) => request[name],
				set: (_, name, handler) => {
					request[name] =
						name === 'onsuccess' ? () => void opened.promise.then(handler) : handler;
					return true;
				}
			});
		}
	};
	return opened.resolve;
}

function assertUnavailable(page, query) {
	const { complete, status, data } = page.shown(query);
	assert.equal(complete, false, `${query} must not be complete`);
	assert.notEqual(status, 'ready');
	assert.deepEqual(data, {}, `${query} must have no data, not even an empty list`);
}

test('a page that was open before shows what its user saw, marked unconfirmed', async () => {
	const { world, seen } = await visited(STORED);
	const page = await reopened(world, STORED);
	for (const query of STORED) {
		assert.equal(page.shown(query).complete, true, query);
		assert.equal(page.shown(query).stale, true, query);
		assert.equal(json(page.shown(query).data), seen[query], query);
	}
	assert.deepEqual(page.states, [
		{ status: 'opening', unconfirmed: false },
		{ status: 'on', unconfirmed: false },
		{ status: 'on', unconfirmed: true }
	]);
});

/* Opting in. */

test('an application that does not opt in touches no storage', async () => {
	const { world } = await visited(STORED, { offline: false });
	assert.equal(world.profile.databases.size, 0);
	const page = await reopened(world, ['all'], { offline: false });
	assertUnavailable(page, 'all');
});

test('a query is stored only if every table it reads, at any depth, is opted in', async () => {
	const { world } = await visited([...STORED, ...NOT_STORED]);
	assert.deepEqual(
		world.stored.map(({ key }) => STORED.find((query) => key.includes(`query:${query}`))).sort(),
		[...STORED].sort()
	);
	assert.doesNotMatch(world.profile.rawText(), /secrets/);
	const page = await reopened(world, NOT_STORED);
	for (const query of NOT_STORED) assertUnavailable(page, query);
});

test('a table that is no longer opted in is not shown, and deleted with the next answer', async () => {
	const { world } = await visited(['all', 'notes']);
	assert.match(world.profile.rawText(), /ada\/notes/);
	const page = await reopened(world, ['all', 'notes'], { models: ['todos'] });
	assert.equal(page.shown('all').complete, true);
	assert.equal(page.shown('notes').complete, false);
	assert.doesNotMatch(json(page.shown('notes').data), /ada\/notes/);
	world.online = true;
	await page.refresh('all');
	await world.advance(SAVED);
	assert.equal(page.state.reason, 'models-changed');
	assert.equal(world.stored.length, 1);
	assert.doesNotMatch(world.profile.rawText(), /ada\/notes/);
});

test('opting in one more table keeps the copy', async () => {
	const { world, seen } = await visited(['all'], { models: ['todos'] });
	const page = await reopened(world, ['all'], { models: ['todos', 'notes'] });
	assert.equal(json(page.shown('all').data), seen.all);
	assert.equal(page.state.reason, undefined);
	await page.close();
	// Nor does the first answer to a page that lists more delete them.
	world.online = true;
	world.open({ models: ['todos', 'notes'] }).render('open');
	await world.advance(SAVED);
	assert.equal(world.stored.length, 2);
});

test('the user and the lifetime must be named', () => {
	const replica = createDistributedReplica();
	const options = { user: 'ada', models: ['todos'], lifetimeMs: HOUR };
	for (const wrong of [
		{ user: undefined },
		{ user: '' },
		{ user: 7 },
		{ models: undefined },
		{ models: 'todos' },
		{ models: [''] },
		{ lifetimeMs: undefined },
		{ lifetimeMs: 0 },
		{ lifetimeMs: Infinity },
		{ lifetimeMs: NaN }
	]) {
		assert.throws(() => openOffline(replica, { ...options, ...wrong }), TypeError, json(wrong));
	}
});

test('on the server it is off and does nothing', () => {
	const offline = openOffline(createDistributedReplica(), {
		user: 'ada',
		models: ['todos'],
		lifetimeMs: HOUR
	});
	const states = [];
	offline.subscribe((state) => states.push(state))();
	assert.deepEqual(states, [{ status: 'off', unconfirmed: false, reason: 'unsupported' }]);
	offline.destroy();
});

/* Whose copy it is. */

test('another user of the browser finds nothing, and with their first answer the copy is theirs', async () => {
	const { world } = await visited(STORED);
	world.session = 'bob';
	const page = await reopened(world, STORED);
	for (const query of STORED) assertUnavailable(page, query);
	assert.equal(world.copy.user, 'ada', 'that a page names bob costs ada nothing');
	world.online = true;
	await page.refresh('all');
	await world.settle();
	assert.equal(page.state.reason, 'other-user');
	assert.equal(world.copy.user, 'bob');
	assert.doesNotMatch(world.profile.rawText(), /ada/);
	await page.close();
	world.session = 'ada';
	assertUnavailable(await reopened(world), 'all');
});

test('a page that names nobody has no copy, and leaves it alone until it signs out', async () => {
	const { world } = await visited();
	const { copy, stored } = world;
	const page = await reopened(world, ['all'], { user: null });
	assertUnavailable(page, 'all');
	assert.deepEqual(page.state, { status: 'off', unconfirmed: false, reason: 'no-user' });
	world.online = true;
	await page.refresh('all');
	await world.advance(SAVED);
	assert.deepEqual([world.copy, world.stored], [copy, stored]);
	await page.offline.signOut();
	assert.deepEqual([world.copy, world.stored], [undefined, []]);
});

test('signing out deletes the copy, in every tab and for good', async () => {
	const world = new World();
	const [first, second] = [world.open(), world.open()];
	first.render('all');
	second.render('notes');
	// Both begin the copy at once: the one that comes second has to ask again.
	await world.advance(ASKED + SAVED);
	assert.equal(world.stored.length, 2);

	world.service.write('ada', 'todos', '1');
	second.refresh('notes');
	await first.offline.signOut();
	assert.equal(first.state.reason, 'signed-out');
	assert.deepEqual([world.copy, world.stored], [undefined, []]);
	await world.advance(SAVED);
	assert.equal(second.state.reason, 'replaced');
	assert.deepEqual([world.copy, world.stored], [undefined, []], 'a tab left behind saved again');
});

test('a page that is slow to open the database does not undo a sign-out', async () => {
	const { world } = await visited();
	const first = world.open();
	await world.settle();
	const second = world.open({ offline: false });
	const opened = slowToOpen(second.tab);
	second.openOffline('ada');
	second.render('all');
	await world.advance(HELD);
	assert.equal(second.shown('all').status, 'ready', 'it had its answer before');
	await first.offline.signOut();
	// Nor does it take the place of who signed in since.
	world.session = 'bob';
	const third = world.open();
	third.render('all');
	await world.advance(SAVED);
	opened();
	await world.advance(ASKED + SAVED);
	assert.equal(second.state.reason, 'user-mismatch', 'its next answer names bob');
	assert.equal(second.shown('all').status, 'ready');
	assert.equal(third.state.status, 'on');
	assert.deepEqual([world.copy.user, world.stored.length], ['bob', 1]);
	assert.doesNotMatch(world.profile.rawText(), /ada\/|"ada"/);
});

test('nor does it take the copy from who was named after it', async () => {
	const world = new World();
	const late = world.open({ offline: false });
	const opened = slowToOpen(late.tab);
	late.openOffline('ada');
	late.render('all');
	await world.advance(HELD);
	assert.equal(late.shown('all').status, 'ready');
	world.session = 'bob';
	const next = world.open();
	next.render('all');
	await world.advance(SAVED);
	opened();
	await world.advance(SAVED);
	assert.deepEqual([world.copy.user, world.stored.length], ['bob', 1]);
	await world.advance(ASKED);
	assert.equal(late.state.reason, 'user-mismatch');
	assert.equal(next.state.status, 'on');
	assert.deepEqual([world.copy.user, world.stored.length], ['bob', 1]);
});

test('a page that ends before its database is open leaves the disk as it is', async () => {
	const { world } = await visited();
	const page = world.open({ user: 'bob' });
	page.offline.destroy();
	await world.advance(SAVED);
	assert.deepEqual([world.copy.user, world.stored.length], ['ada', 1]);
	assert.equal(page.tab.connections.size, 0);
	assert.equal(world.profile.channels.size, 0);
});

test('nor does one undo a refusal', async () => {
	const { world } = await visited();
	const second = world.open({ offline: false });
	const opened = slowToOpen(second.tab);
	second.openOffline('ada');
	second.render('all');
	await world.advance(HELD);
	assert.equal(second.shown('all').status, 'ready');
	world.session = null;
	const first = world.open({ user: 'ada' });
	first.render('all');
	await world.settle();
	assert.equal(first.state.reason, 'refused');
	opened();
	await world.advance(SAVED);
	assert.deepEqual([world.copy, world.stored], [undefined, []]);
	await world.advance(ASKED);
	assert.equal(second.state.reason, 'refused');
	assert.deepEqual([world.copy, world.stored], [undefined, []]);
});

test('on one page the last word counts, however soon it is said', async () => {
	const { world } = await visited();
	const page = await reopened(world);
	const before = page.offline;
	page.openOffline(null);
	assert.equal(before.get().reason, 'replaced', 'at once');
	assertUnavailable(page, 'all');
	page.openOffline('ada');
	world.online = true;
	await page.refresh('all');
	await world.advance(SAVED);
	assert.deepEqual(page.state, { status: 'on', unconfirmed: false });
	assert.equal(world.stored.length, 1);

	void page.offline.signOut();
	page.openOffline('ada');
	void page.offline.signOut();
	await world.advance(SAVED);
	assert.deepEqual([world.copy, world.stored], [undefined, []]);
});

test('signing in again at once after a refusal begins a new copy', async () => {
	const { world } = await visited();
	const page = await reopened(world);
	const { answer } = world.service;
	world.online = true;
	world.service.answer = () => {
		throw new GraphqlHttpError(401);
	};
	const off = Promise.withResolvers();
	page.offline.subscribe(({ status }) => status === 'off' && off.resolve());
	void page.refresh('all');
	await off.promise;
	world.service.answer = answer;
	page.openOffline('ada');
	await world.settle();
	await page.refresh('all');
	await world.advance(SAVED);
	assert.deepEqual(page.state, { status: 'on', unconfirmed: false });
	assert.equal(world.stored.length, 1);
});

test('signing out on a disk that takes nothing is reported, and done when it is tried again', async () => {
	const { world } = await visited();
	const page = await reopened(world);
	const quota = new DOMException('disk full', 'QuotaExceededError');
	world.profile.fail.put = quota;
	await assert.rejects(page.offline.signOut(), quota);
	assert.equal(page.state.error, quota);
	assertUnavailable(page, 'all');
	// All or nothing: a copy without its number could be begun again.
	assert.deepEqual([world.copy.user, world.stored.length], ['ada', 1]);
	world.profile.fail.put = undefined;
	await page.offline.signOut();
	assert.deepEqual([world.copy, world.stored], [undefined, []]);
});

test('signing out on a full disk makes room for its number first', async () => {
	const { world } = await visited();
	const page = await reopened(world);
	world.profile.fail.full = new DOMException('disk full', 'QuotaExceededError');
	await page.offline.signOut();
	assert.deepEqual([world.copy, world.stored, world.head.count], [undefined, [], 2]);
});

test('signing out is on the disk when it is reported as done', async () => {
	const { world } = await visited();
	const page = await reopened(world);
	world.profile.durabilities.length = 0;
	await page.offline.signOut();
	assert.deepEqual(world.profile.durabilities, ['strict']);
});

test('no answer from before a sign-out brings the copy back, also not under other rights', async () => {
	const { world } = await visited();
	const page = await reopened(world);
	const other = await reopened(world, []);
	other.tab.hears = () => false;
	world.service.role = 'guest';
	world.online = true;
	other.render('all');
	await world.settle();
	assert.equal(other.shown('all').status, 'ready');
	await page.offline.signOut();
	await world.advance(SAVED);
	assert.equal(other.state.reason, 'replaced');
	assert.deepEqual([world.copy, world.stored], [undefined, []]);
});

test('nor does one that is on its way meanwhile, whenever the page has looked at the disk', async () => {
	for (const late of [false, true]) {
		const world = new World();
		const first = world.open();
		first.render('open');
		await world.advance(SAVED);
		const page = world.open({ offline: false });
		const opened = late ? slowToOpen(page.tab) : () => undefined;
		page.openOffline('ada');
		const arrive = world.hold();
		page.render('all');
		await world.advance(HELD);
		assert.equal(page.requests.length, 1);
		world.session = null;
		await first.offline.signOut();
		opened();
		await world.settle();
		arrive();
		await world.advance(SAVED);
		assert.equal(page.shown('all').status, 'ready');
		assert.equal(world.copy, undefined, late ? 'it looked afterwards' : 'it looked before');
		await world.advance(ASKED);
		assert.equal(page.state.reason, late ? 'refused' : 'replaced');
		assert.equal(world.copy, undefined);
	}
});

test('a page that looked at the disk very late asks again then', async () => {
	const world = new World();
	const page = world.open({ offline: false });
	const opened = slowToOpen(page.tab);
	page.openOffline('ada');
	page.render('all');
	await world.advance(20_000);
	assert.deepEqual([page.shown('all').status, page.requests.length], ['ready', 1]);
	opened();
	await world.advance(ASKED + SAVED);
	assert.deepEqual([page.requests.length, world.stored.length], [2, 1]);
});

test('an answer from before a sign-out begins no copy for another user either', async () => {
	const world = new World();
	const [first, page] = [world.open(), world.open()];
	await world.settle();
	world.session = 'bob';
	const arrive = world.hold();
	page.render('all');
	await world.settle();
	await first.offline.signOut();
	arrive();
	await world.advance(SAVED);
	assert.equal(page.state.reason, 'user-mismatch');
	assert.equal(world.copy, undefined);
});

test('a page takes a database that was made anew for one from which it was deleted', async () => {
	const world = new World();
	const page = world.open();
	await world.settle();
	const { id, count } = world.head;
	world.profile.databases.values().next().value.stores.get('copy').rows.clear();
	world.open();
	await world.settle();
	assert.equal(world.head.count, count);
	assert.notEqual(world.head.id, id);
	page.render('all');
	await world.advance(SAVED + ASKED);
	assert.equal(page.state.reason, 'replaced');
	assert.equal(world.stored.length, 0);
});

test('no clock says whether a sign-out came before a page', async () => {
	for (const shift of [-HOUR, -5_000, 5_000, HOUR]) {
		const { world } = await visited();
		await (await reopened(world)).offline.signOut();
		world.profile.shifted += shift;
		world.online = true;
		const page = world.open();
		page.render('all');
		await world.advance(SAVED);
		assert.equal(page.state.status, 'on', `${shift} ms`);
		assert.equal(world.stored.length, 1, `${shift} ms`);
	}
});

test('signing out in one tab takes an unconfirmed copy off the screen of another', async () => {
	const { world } = await visited();
	const shown = await reopened(world);
	assert.equal(shown.shown('all').complete, true);
	const other = await reopened(world, []);
	await other.offline.signOut();
	await world.settle();
	assertUnavailable(shown, 'all');
	assert.equal(shown.state.unconfirmed, false);
});

test('signing out reports a copy it could not delete', async () => {
	const { world } = await visited();
	const page = await reopened(world);
	world.profile.fail.open = new DOMException('no', 'UnknownError');
	await assert.rejects(page.offline.signOut(), { name: 'UnknownError' });
	assert.equal(page.state.error.name, 'UnknownError');
	assertUnavailable(page, 'all');
});

test('signing out deletes the copy of a later version, which this one cannot open', async () => {
	const { world } = await visited();
	const later = world.profile.tab();
	const upgrade = later.indexedDB.open(DATABASE, 99);
	await world.settle();
	upgrade.result.onversionchange = () => upgrade.result.close();
	const page = await reopened(world);
	assert.equal(page.state.reason, 'storage-failed');
	assert.equal(page.state.error.name, 'VersionError');
	assert.match(world.profile.rawText(), /ada/);
	await page.offline.signOut();
	assert.doesNotMatch(world.profile.rawText(), /ada/);
	assert.equal(world.profile.databases.get(DATABASE).version, 99, 'it is that version\'s still');
});

test('one that no version can use is deleted, once whoever has it open lets go of it', async () => {
	const { world } = await visited();
	const later = world.profile.tab();
	const upgrade = later.indexedDB.open(DATABASE, 99);
	await world.settle();
	upgrade.result.onversionchange = () => upgrade.result.close();
	world.profile.databases.get(DATABASE).stores.delete('copy');
	const page = await reopened(world);
	assert.match(world.profile.rawText(), /ada/);
	await page.offline.signOut();
	assert.doesNotMatch(world.profile.rawText(), /ada/);
	assert.equal(later.connections.size, 0);
});

test('a refusal does not, for nobody can say whose that copy is', async () => {
	const { world } = await visited();
	const holder = world.profile.tab().indexedDB.open(DATABASE, 2);
	await world.settle();
	world.profile.tab().indexedDB.open(DATABASE, 99);
	await world.settle();
	// The database is still opening when the page is refused.
	world.session = null;
	world.online = true;
	const page = world.open({ user: 'ada' });
	page.render('all');
	await world.advance(SAVED);
	assert.equal(page.state.reason, 'refused');
	holder.result.close();
	await world.settle();
	assert.equal(page.state.error.name, 'VersionError');
	assert.match(world.profile.rawText(), /ada/);
});

test('a refused copy that could not be deleted is reported', async () => {
	const { world } = await visited();
	world.session = null;
	const page = world.open({ user: 'ada' });
	await world.settle();
	world.profile.fail.open = new DOMException('no', 'UnknownError');
	page.render('all');
	await world.settle();
	assert.equal(page.state.reason, 'refused');
	assert.equal(page.state.error.name, 'UnknownError');
});

test('after the credential changed in the page, the old copy is not shown again', async () => {
	const { world } = await visited(['all', 'open']);
	const page = await reopened(world);
	assert.equal(page.shown('all').complete, true);
	page.replica.invalidateAuthorization();
	assert.deepEqual(page.shown('all').data, {}, 'it is gone at once');
	await world.settle();
	assertUnavailable(page, 'all');
	assert.equal(page.state.unconfirmed, false);
	page.render('open');
	await world.settle();
	assertUnavailable(page, 'open');
	// The next answer may be anybody's: the application named `ada` before.
	world.session = 'bob';
	world.online = true;
	await page.refresh('all');
	await world.advance(SAVED);
	assert.equal(page.state.reason, 'user-mismatch');
	assert.deepEqual([world.copy.user, world.stored], ['bob', []], 'the server named him');
	assert.doesNotMatch(world.profile.rawText(), /ada/);
});

test('rows of a session another tab switched are never saved under the old user', async () => {
	const { world } = await visited();
	world.online = true;
	const page = world.open();
	page.render('all');
	await world.advance(SAVED);
	world.session = 'bob';
	page.refresh('all');
	await world.advance(SAVED);
	assert.match(json(page.shown('all').data), /bob/, 'the replica itself follows the session');
	assert.equal(page.state.reason, 'user-mismatch');
	assert.deepEqual([world.copy.user, world.stored], ['bob', []], 'the server named him');
	assert.doesNotMatch(world.profile.rawText(), /ada/);
});

/** The same user in another tenant, or in one where the copy knows of none yet. */
test('a copy of another tenant of the same user is as another user\'s', async () => {
	for (const before of ['ada@north', 'ada']) {
		const world = new World();
		world.session = before;
		const first = world.open();
		first.render('all');
		await world.advance(SAVED);
		await first.close();
		assert.deepEqual([sessionOf(world.copy), world.stored.length], [before, 1]);

		// Without a network nobody can know that it is not that one.
		world.session = 'ada@south';
		const page = await reopened(world);
		assert.match(json(page.shown('all').data), new RegExp(`${before}/`));
		await page.close();
		world.online = true;
		const next = world.open();
		next.render('all');
		await world.advance(SAVED);
		assert.deepEqual(next.state, { status: 'on', unconfirmed: false, reason: 'other-user' });
		assert.equal(sessionOf(world.copy), 'ada@south');
		assert.ok(!world.profile.rawText().includes(`${before}/`));

		// And an open page hears of it from the next answer.
		world.session = before;
		await next.refresh('all');
		await world.advance(SAVED);
		assert.match(json(next.shown('all').data), new RegExp(`${before}/`));
		assert.equal(next.state.reason, 'user-mismatch');
		assert.deepEqual([sessionOf(world.copy), world.stored], [before, []]);
		assert.doesNotMatch(world.profile.rawText(), /south\//);
		next.openOffline('ada');
		next.render('all');
		await next.refresh('all');
		await world.advance(SAVED);
		assert.deepEqual([next.state.status, world.stored.length], ['on', 1]);
	}
});

test('a page that has shown the copy of one tenant shows none of another', async () => {
	const world = new World();
	world.session = 'ada@north';
	const first = world.open();
	first.render('all');
	await world.advance(SAVED);
	await first.close();
	const page = await reopened(world);
	assert.match(json(page.shown('all').data), /north/);
	world.session = 'ada@south';
	world.online = true;
	const other = world.open();
	other.render('all');
	await world.advance(SAVED);
	world.online = false;
	assert.deepEqual([sessionOf(world.copy), world.stored.length], ['ada@south', 1]);
	await world.advance(HOUR / 60);
	assertUnavailable(page, 'all');
});

test('who is in another tenant by now is not told that the copy of the last one expired', async () => {
	for (const [session, reason] of [['ada@north', { reason: 'expired' }], ['ada@south', {}]]) {
		const world = new World();
		world.session = 'ada@north';
		const first = world.open({ lifetimeMs: HOUR });
		first.render('all');
		await world.advance(SAVED);
		await first.close();
		await world.advance(2 * HOUR);
		world.session = session;
		const page = world.open({ offline: false });
		page.render('all');
		await world.advance(SAVED);
		page.openOffline('ada', { lifetimeMs: HOUR });
		await world.advance(SAVED);
		assert.deepEqual(page.state, { status: 'on', unconfirmed: false, ...reason });
	}
});

test('what else a copy holds stays for as long as the tenant is the same', async () => {
	const world = new World();
	world.session = 'ada@north';
	const first = world.open();
	for (const query of ['all', 'open']) first.render(query);
	await world.advance(SAVED);
	await first.close();
	assert.equal(world.stored.length, 2);
	const page = world.open();
	page.render('all');
	await world.advance(SAVED);
	assert.deepEqual(page.state, { status: 'on', unconfirmed: false });
	assert.deepEqual([sessionOf(world.copy), world.stored.length], ['ada@north', 2]);
});

test('rows are not saved under another name while the page has the old session', async () => {
	const world = new World();
	const page = world.open();
	page.render('all');
	await world.advance(SAVED);
	// The application names the next user too early, and does so twice.
	for (const attempt of ['first', 'second']) {
		page.openOffline('bob');
		await world.advance(SAVED);
		assert.equal(page.state.reason, 'user-mismatch', attempt);
		assert.equal(world.copy.user, 'ada', attempt);
	}
	// With the new session it is the usual change of user.
	world.session = 'bob';
	await page.refresh('all');
	page.openOffline('bob');
	await world.advance(ASKED + SAVED);
	assert.equal(page.state.status, 'on');
	assert.equal(world.copy.user, 'bob');
	assert.equal(world.stored.length, 1);
	assert.doesNotMatch(world.profile.rawText(), /ada\//);
});

/** The scope and rows of `user`, from a server that names them as `name`, if at all. */
function naming(world, name) {
	const scope = world.service.scope.bind(world.service);
	world.service.scope = (user) => ({ ...scope(user), user: name });
	return () => (world.service.scope = scope);
}

test('what a server without a name for the user answers is shown, and not stored', async () => {
	const { world } = await visited();
	const { stored, copy } = world;
	naming(world, undefined);
	const page = world.open();
	page.render('all');
	await world.advance(HOUR / 4);
	assert.deepEqual(page.state, { status: 'on', unconfirmed: false });
	assert.deepEqual([world.copy, world.stored], [copy, stored]);
	assert.equal(page.shown('all').status, 'ready');
	assert.equal(page.shown('all').stale, false);
	assert.equal(page.requests.length, 1, 'there is no use in asking again');
});

test('of servers that name the user and others that do not, only the first count', async () => {
	const world = new World();
	const page = world.open();
	page.render('all');
	await world.advance(SAVED);
	const [{ confirmedAt }] = world.stored;
	const named = naming(world, undefined);
	world.service.write('ada', 'todos', '1');
	await page.refresh('all');
	page.render('states');
	await world.advance(ASKED + SAVED);
	assert.match(json(page.shown('all').data), /todos\/1@1\.2/);
	assert.deepEqual(page.state, { status: 'on', unconfirmed: false });
	assert.deepEqual(world.stored.map((query) => query.confirmedAt), [confirmedAt]);
	assert.doesNotMatch(world.profile.rawText(), /todos\/1@1\.2/);
	named();
	await page.refresh('all');
	await page.refresh('states');
	await world.advance(SAVED);
	assert.equal(world.stored.length, 2);
	assert.match(world.profile.rawText(), /todos\/1@1\.2/);
});

test('an answer without a name costs no other query its own', async () => {
	const world = new World();
	const page = world.open();
	page.render('all');
	await world.advance(SAVED);
	naming(world, undefined);
	page.render('count');
	await world.advance(ASKED + SAVED);
	assert.equal(page.shown('count').status, 'ready');
	assert.equal(page.requests.length, 2);
});

test('nor does it say whose a new credential is', async () => {
	const { world } = await visited(['all', 'notes']);
	const page = world.open();
	page.replica.invalidateAuthorization();
	naming(world, undefined);
	page.render('all');
	await world.advance(SAVED);
	assert.equal(page.shown('all').status, 'ready');
	world.online = false;
	page.render('notes');
	await world.settle();
	assert.equal(page.shown('notes').complete, false);
});

test('nor does an answer that was asked for before the page had looked at the disk', async () => {
	const { world } = await visited(['all', 'notes']);
	const page = world.open({ offline: false });
	const opened = slowToOpen(page.tab);
	page.openOffline('ada');
	page.replica.invalidateAuthorization();
	page.render('all');
	await world.advance(HELD);
	assert.equal(page.replica.scope.user, 'ada');
	world.online = false;
	opened();
	page.render('notes');
	await world.settle();
	assert.equal(page.state.status, 'on');
	assert.equal(page.shown('notes').complete, false);
	// One that was asked for since does.
	world.online = true;
	await page.refresh('all');
	world.online = false;
	await page.refresh('notes');
	await world.settle();
	assert.equal(page.shown('notes').complete, true);
});

test('a row that a command confirmed is stored, whatever was answered last', async () => {
	const world = new World();
	const page = world.open();
	page.render('all');
	await world.advance(SAVED);
	const named = naming(world, undefined);
	page.render('count');
	await world.settle();
	named();
	page.predict('1', 'more');
	page.replica[replicaCommandDirectProjection]('command:1:more', {
		model: { id: 'Todo', identityFields: ['id'] },
		identity: '1',
		evidence: {
			path: [],
			model: 'Todo',
			scopeToken: 'record:ada:todos:1',
			incarnation: '1',
			revision: '2',
			tombstone: false
		},
		fields: { id: '1', title: 'ada/todos/1@1.2' }
	});
	await world.advance(SAVED);
	assert.match(json(page.shown('all').data), /todos\/1@1\.2/);
	assert.match(world.profile.rawText(), /todos\/1@1\.2/);
});

test('a row that came without a name is stored with no other query either', async () => {
	const world = new World();
	const page = world.open();
	page.render('all');
	page.render('open');
	await world.advance(SAVED);
	page.leave('all');
	const named = naming(world, undefined);
	world.service.write('ada', 'todos', '1');
	await page.refresh('open');
	page.render('all');
	named();
	page.render('count');
	await world.advance(SAVED);
	assert.match(json(page.shown('all').data), /todos\/1@1\.2/);
	assert.doesNotMatch(world.profile.rawText(), /todos\/1@1\.2/);
});

test('an answer that names another user under the same scope is not stored', async () => {
	const world = new World();
	const page = world.open();
	page.render('all');
	await world.advance(SAVED);
	naming(world, 'bob');
	await page.refresh('all');
	await world.advance(SAVED);
	assert.equal(page.state.reason, 'user-mismatch');
	assert.deepEqual([world.copy.user, world.stored], ['bob', []]);
	assert.equal(page.shown('all').status, 'ready');
});

test('a page that names the wrong user does not cost the right one their copy', async () => {
	const world = new World();
	const page = world.open();
	page.render('all');
	await world.advance(SAVED);
	page.openOffline('bob');
	await world.advance(SAVED);
	assert.equal(page.state.reason, 'user-mismatch');
	assert.deepEqual([world.copy.user, world.stored.length], ['ada', 1]);
	// Nor does one that was left behind, once it hears whose session it is.
	page.openOffline('ada');
	page.tab.hears = () => false;
	await world.settle();
	world.session = 'bob';
	const next = world.open();
	next.render('all');
	await world.advance(SAVED);
	await page.refresh('all');
	await world.advance(SAVED);
	assert.equal(page.state.reason, 'user-mismatch');
	assert.deepEqual([world.copy.user, world.stored.length], ['bob', 1]);
	assert.equal(next.state.status, 'on');
});

test('opening again on the same page ends the store before', async () => {
	const world = await visited().then(({ world }) => world);
	const page = await reopened(world);
	const before = page.offline;
	const listeners = page.tab.listenerCount();
	page.openOffline('ada');
	assert.equal(before.get().reason, 'replaced');
	await world.settle();
	assert.equal(page.shown('all').complete, true);
	assert.equal(page.state.unconfirmed, true);
	assert.equal(page.tab.listenerCount(), listeners, 'the store before still listens');
	page.openOffline(null);
	await world.settle();
	assertUnavailable(page, 'all');
	assert.equal(page.tab.listenerCount(), 0);
});

test('a frozen page neither saves into the copy of the next user nor shows it', async () => {
	const { world } = await visited(['open']);
	const page = await reopened(world, ['open']);
	world.online = true;
	page.render('all');
	await world.settle();
	assert.equal(page.state.unconfirmed, false);
	// Before it saves, the browser freezes it and another user signs in.
	assert.equal(world.stored.length, 1);
	page.tab.hears = () => false;
	world.session = 'bob';
	const next = world.open();
	next.render('open');
	await world.advance(ASKED + SAVED);
	assert.equal(page.state.reason, 'user-mismatch', 'its next answer names bob');
	assert.equal(world.copy.user, 'bob');
	assert.equal(world.stored.length, 1);
	assert.doesNotMatch(world.profile.rawText(), /ada\//);
});

test('a page that was left behind cannot read the copy of the next user', async () => {
	const { world } = await visited(['open']);
	const page = await reopened(world, []);
	page.tab.hears = () => false;
	world.online = true;
	world.session = 'bob';
	const next = world.open();
	next.render('all');
	await world.advance(SAVED);
	assert.equal(world.stored.length, 1);
	await next.close();
	world.online = false;
	page.render('all');
	await world.settle();
	assertUnavailable(page, 'all');
});

test('a page does not complete its rows with those of other rights', async () => {
	const { world } = await visited(['open']);
	const page = world.open();
	page.render('all');
	await world.advance(SAVED);
	page.tab.hears = () => false;
	world.service.role = 'guest';
	const next = world.open();
	next.render('open');
	await world.advance(SAVED);
	assert.equal(world.copy.scope.authorizationGeneration, 'rights:guest');
	world.online = false;
	page.render('open');
	await world.settle();
	assert.equal(page.state.reason, 'replaced');
	assertUnavailable(page, 'open');
});

test('a page without an answer waits for its own when another gets other rights', async () => {
	const { world } = await visited();
	const page = await reopened(world);
	world.service.role = 'guest';
	world.online = true;
	const next = world.open();
	next.render('open');
	await world.settle();
	assert.deepEqual(page.state, { status: 'on', unconfirmed: false });
	await world.advance(ASKED);
	assert.equal(page.shown('all').status, 'ready', 'it has asked in its turn');
	await world.advance(SAVED);
	assert.equal(world.stored.length, 2, 'both save into the new copy');
});

test('nor does it matter that the rights it waits with are those it opened under', async () => {
	const { world } = await visited();
	const page = await reopened(world);
	world.service.role = 'guest';
	world.online = true;
	const next = world.open();
	world.service.answer = ((answer) => (user, query) => {
		if (world.service.role === 'member' || query === 'open') return answer(user, query);
		throw new GraphqlHttpError(503);
	})(world.service.answer.bind(world.service));
	next.render('open');
	await world.settle();
	assert.equal(world.copy.scope.authorizationGeneration, 'rights:guest');
	assertUnavailable(page, 'all');
	world.service.role = 'member';
	await page.refresh('all');
	await world.advance(SAVED);
	assert.deepEqual(page.state, { status: 'on', unconfirmed: false, reason: 'scope-changed' });
	assert.equal(world.copy.scope.authorizationGeneration, 'rights:member');
	assert.equal(world.stored.length, 1);
});

test('a page left behind takes the next copy only with an answer it asks for then', async () => {
	const world = new World();
	const page = await reopened(world, []);
	page.tab.hears = () => false;
	world.online = true;
	world.session = 'bob';
	const next = world.open();
	next.render('all');
	await world.advance(SAVED);
	world.session = 'ada';
	page.render('all');
	await world.advance(SAVED);
	assert.equal(page.shown('all').status, 'ready');
	assert.deepEqual([world.copy.user, world.stored.length], ['bob', 1]);
	await world.advance(ASKED);
	assert.deepEqual([world.copy.user, world.stored.length], ['ada', 1]);
	assert.equal(next.state.reason, 'replaced');
	assert.doesNotMatch(world.profile.rawText(), /bob/);
});

test('when the token of the same user was renewed, the copy fills in what is not answered again', async () => {
	const { world, seen } = await visited(['all', 'count']);
	const page = world.open();
	page.render('all');
	page.render('count');
	await world.advance(SAVED);
	const answer = world.service.answer.bind(world.service);
	world.service.answer = (user, query) => {
		if (query === 'count') throw new GraphqlNetworkError('Failed to fetch');
		return answer(user, query);
	};
	page.replica.invalidateAuthorization();
	await world.settle();
	assert.equal(page.shown('all').stale, false);
	assert.equal(page.shown('count').stale, true);
	assert.equal(json(page.shown('count').data), seen.count);
});

test('after an answer has named the user, what is lost from then on is shown again', async () => {
	const { world, seen } = await visited(['all', 'count']);
	const page = world.open();
	page.replica.invalidateAuthorization();
	world.online = false;
	page.render('count');
	await world.settle();
	assertUnavailable(page, 'count');
	world.online = true;
	page.render('all');
	await world.settle();
	assertUnavailable(page, 'count');
	world.online = false;
	await page.refresh('count');
	await world.settle();
	assert.equal(json(page.shown('count').data), seen.count);
});

test('a credential that changes while the disk is read keeps the copy away', async () => {
	for (let tasks = 0; tasks < 40; tasks += 1) {
		const { world } = await visited();
		const page = await reopened(world, []);
		const watch = page.render('all');
		for (let task = 0; task < tasks; task += 1) await macrotask();
		if (page.shown('all').complete) return assert.ok(tasks > 1, 'the disk was read at once');
		page.replica.invalidateAuthorization();
		const shown = [];
		watch.subscribe(({ data }) => shown.push(json(data)));
		await world.settle();
		assert.deepEqual([...new Set(shown)], ['{}'], 'not even for a moment');
	}
	assert.fail('the disk was never read');
});

test('a query that is left takes its copy along with its next turn, also while the disk is read', async () => {
	const { world } = await visited();
	for (let tasks = 0; tasks < 20; tasks += 1) {
		const page = await reopened(world, []);
		page.render('all');
		for (let task = 0; task < tasks; task += 1) await macrotask();
		page.leave('all');
		await world.advance(ASKED);
		assert.deepEqual(page.state, { status: 'on', unconfirmed: false }, `left after ${tasks}`);
		await page.close();
	}
});

/* The lifetime. */

test('a copy opens until its lifetime ends, and is deleted then', async () => {
	const { world, seen } = await visited();
	const { confirmedAt } = world.stored[0];
	await world.advance(confirmedAt + LIFETIME - 1 - OPENING - world.profile.clock.now());
	let page = await reopened(world);
	assert.equal(json(page.shown('all').data), seen.all);
	page.kill();
	await world.advance(1);
	page = await reopened(world);
	assertUnavailable(page, 'all');
	assert.equal(page.state.reason, 'expired');
	assert.deepEqual(world.stored, []);
});

test('a copy on the screen is taken away when its lifetime ends', async () => {
	const { world } = await visited();
	const page = await reopened(world);
	await world.advance(LIFETIME);
	assertUnavailable(page, 'all');
	assert.deepEqual(page.state, { status: 'on', unconfirmed: false, reason: 'expired' });
	assert.deepEqual(world.stored, []);
});

test('every page that showed it says why', async () => {
	const { world } = await visited();
	const pages = [await reopened(world), await reopened(world)];
	await world.advance(LIFETIME);
	assert.deepEqual(pages.map(({ state }) => state.reason), ['expired', 'expired']);
});

test('a page that is open all the while does not show a copy past its lifetime', async () => {
	const { world } = await visited();
	const page = await reopened(world, []);
	await world.advance(LIFETIME);
	page.render('all');
	await world.settle();
	assertUnavailable(page, 'all');
});

test('a column that only the copy has is not saved as confirmed', async () => {
	const { world } = await visited(['all', 'states']);
	const saved = (query) => world.stored.find(({ key }) => key.includes(`query:${query}`));
	const before = saved('states').confirmedAt;
	const page = await reopened(world, ['all', 'states']);
	world.online = true;
	await page.refresh('all');
	world.online = false;
	// It lost the copy to that answer, and gets it back once it is lost twice.
	await world.advance(MINUTE);
	assert.ok(saved('all').confirmedAt > before);
	assert.equal(page.shown('states').complete, true);
	assert.equal(saved('states').confirmedAt, before);
});

test('being offline does not extend a lifetime', async () => {
	const { world } = await visited();
	for (let visit = 0; visit < 3; visit += 1) {
		const page = await reopened(world);
		assert.equal(page.shown('all').complete, true);
		page.leave('all');
		page.render('all');
		await world.advance(LIFETIME / 4);
		await page.close();
	}
	await world.advance(LIFETIME / 4);
	assertUnavailable(await reopened(world), 'all');
});

test('each query has the lifetime of its own last answer', async () => {
	const world = new World();
	const page = world.open();
	page.render('all');
	page.render('open');
	await world.advance(LIFETIME / 2);
	await page.refresh('open');
	await world.advance(SAVED);
	await page.close();
	await world.advance(LIFETIME / 2);
	const later = await reopened(world, ['all', 'open']);
	assert.equal(later.shown('open').complete, true);
	assert.equal(later.state.reason, 'expired');
	assert.equal(world.stored.length, 1);
});

test('a clock that is set back keeps a copy that much longer, but not from another life', async () => {
	const { world } = await visited();
	await world.advance(HOUR / 2);
	world.profile.shifted -= HOUR;
	let page = await reopened(world);
	assert.equal(page.shown('all').complete, true, 'saved in half an hour');
	page.kill();
	await world.advance(HOUR / 2 + LIFETIME);
	page = await reopened(world);
	assertUnavailable(page, 'all');
	assert.deepEqual(world.stored, []);

	const again = await visited();
	again.world.profile.shifted -= LIFETIME + HOUR;
	assertUnavailable(await reopened(again.world), 'all');
	assert.deepEqual(again.world.stored, [], 'saved in more than a lifetime');
});

test('after the clock was set back, the next copy is kept', async () => {
	const { world } = await visited();
	world.profile.shifted -= HOUR / 2;
	const page = world.open();
	page.render('all');
	await world.advance(SAVED);
	await page.close();
	assert.equal((await reopened(world)).shown('all').complete, true);
});

test('opening deletes what is past its lifetime, whatever the page shows', async () => {
	const { world } = await visited();
	await world.advance(LIFETIME);
	const page = world.open({ user: 'bob' });
	await world.settle();
	assert.deepEqual(world.stored, []);
	assert.equal(page.state.reason, undefined, 'it was not a copy of bob');
});

test('a clock set back while the copy is shown does not keep it there', async () => {
	const { world } = await visited();
	const page = await reopened(world);
	world.profile.shifted -= HOUR / 2;
	await world.advance(LIFETIME - 60_000);
	assert.equal(page.shown('all').complete, true);
	await world.advance(60_000);
	assertUnavailable(page, 'all');
});

test('a lifetime longer than a timer can wait is kept to, also by a page that slept', async () => {
	const lifetimeMs = 90 * 24 * HOUR;
	const { world, seen } = await visited(['count', 'all'], { lifetimeMs });
	const page = await reopened(world, ['count', 'all'], { lifetimeMs });
	await world.advance(5 * 60_000);
	assert.equal(json(page.shown('count').data), seen.count);
	// The device sleeps: no timer of the page runs meanwhile.
	world.profile.shifted += lifetimeMs;
	await world.advance(60_000);
	assertUnavailable(page, 'count');
});

test('what is saved is kept no longer than its lifetime, whoever looks', async () => {
	const { world } = await visited(['open']);
	const page = world.open();
	await world.advance(LIFETIME);
	page.render('all');
	await world.advance(SAVED);
	assert.deepEqual(world.stored.map(({ key }) => key.includes('query:all')), [true]);
});

test('no more than a hundred queries are kept, those that were saved last', async () => {
	const world = new World();
	const page = world.open();
	page.render('all');
	await world.advance(SAVED);
	const [stored] = world.stored;
	const { rows } = world.profile.databases.get(DATABASE).stores.get('queries');
	for (let text = 0; text < 150; text += 1) {
		const key = `search:${text}`;
		rows.set(key, { ...stored, key, saved: (world.head.saves += 1) });
	}
	await world.advance(HOUR / 2);
	await page.refresh('all');
	await world.advance(SAVED);
	assert.equal(world.stored.length, 100);
	assert.ok(rows.has(stored.key));
	assert.ok(rows.has('search:149') && !rows.has('search:50'));
});

/** From now on the list of todos fails in every answer, and nothing else. */
function failInPart(world) {
	const answer = world.service.answer.bind(world.service);
	world.service.answer = (user, query) => {
		const { extensions } = answer(user, query);
		extensions.distributed.snapshot.records = [];
		return { data: {}, errors: [{ message: 'the list failed', path: ['todos'] }], extensions };
	};
}

/** What a server rendered for ada with `queries`. */
async function rendered(world, queries = ['all']) {
	const server = world.open({ offline: false });
	for (const query of queries) server.render(query);
	await world.settle();
	return server.replica.dehydrate();
}

test('a page rendered on the server is asked for once, and counts from that request', async () => {
	const world = new World();
	const state = await rendered(world, ['all', 'open', 'secrets']);
	const page = world.open();
	page.replica.hydrate(state, state.scope);
	page.render('all');
	page.render('open', { live: true });
	page.render('secrets');
	await world.advance(SAVED);
	assert.deepEqual([page.state.status, world.stored], ['on', []], 'nobody knows how old it is');
	// A stream is opened after the epoch was read, so its frames do count.
	page.live.next(liveFrame(world, 'open'));
	await world.advance(ASKED);
	const asked = page.requests.filter(({ operation }) => operation === 'query');
	assert.deepEqual(asked.map(({ operationId }) => operationId), ['query:all'], 'and for no other');
	const at = world.answers.findLast((answer) => answer.page === page).at;
	await world.advance(HOUR / 4);
	assert.equal(world.stored.length, 2);
	assert.equal(world.stored.find(({ key }) => key.includes('query:all')).confirmedAt, at);
	assert.equal(page.requests.length, 2);
});

test('nor is one asked for again whose answers are never whole', async () => {
	const world = new World();
	const state = await rendered(world);
	failInPart(world);
	const page = world.open();
	page.replica.hydrate(state, state.scope);
	page.render('all');
	await world.advance(HOUR / 4);
	assert.equal(page.shown('all').status, 'ready');
	assert.deepEqual(page.shown('all').errors, []);
	assert.equal(page.requests.length, 1);
	assert.deepEqual(world.stored, []);
	page.render('count');
	await world.advance(HOUR / 4);
	assert.equal(page.requests.length, 2, 'nor with every answer to another');
});

test('what the store asks for on its own the page hears nothing of, unless it asks too', async () => {
	const world = new World();
	const state = await rendered(world);
	const page = world.open();
	page.replica.hydrate(state, state.scope);
	const heard = [];
	page.render('all').subscribe(({ status, fetching, errors }) =>
		heard.push([status, fetching, errors.length])
	);
	const { answer } = world.service;
	let arrive;
	world.service.answer = function (...query) {
		world.profile.busy -= 1;
		return new Promise((resolve, reject) => {
			arrive = (how) => {
				world.profile.busy += 1;
				how === undefined ? resolve(answer.apply(this, query)) : reject(how);
			};
		});
	};
	await world.advance(ASKED);
	assert.equal(page.requests.length, 1);
	arrive(new GraphqlNetworkError('Failed to fetch'));
	await world.advance(2 * ASKED);
	assert.equal(page.requests.length, 2);
	assert.deepEqual([...new Set(heard.map(json))], [json(['ready', false, 0])]);
	// The person presses "refresh" while the store is asking: that is one request.
	const refreshed = page.refresh('all');
	assert.equal(page.shown('all').fetching, true);
	arrive(new GraphqlNetworkError('Failed to fetch'));
	await refreshed;
	assert.equal(page.requests.length, 2);
	assert.deepEqual([page.shown('all').fetching, page.shown('all').errors.length], [false, 1]);
	await world.advance(10_000);
	arrive();
	await world.advance(SAVED);
	assert.equal(world.stored.length, 1);
});

test('what the page asks for afterwards it hears of again', async () => {
	const world = new World();
	const page = world.open({ offline: false });
	page.render('all');
	await world.settle();
	page.openOffline('ada');
	await world.advance(ASKED + SAVED);
	assert.equal(page.requests.length, 2);
	world.failing = true;
	await page.refresh('all');
	assert.equal(page.shown('all').errors.length, 1);
});

test('also if it left the query, or its credential changed, while the store asked', async () => {
	for (const end of [
		(page) => page.leave('all'),
		(page) => page.replica.invalidateAuthorization()
	]) {
		const world = new World();
		const page = world.open({ offline: false });
		page.render('all');
		await world.settle();
		page.openOffline('ada');
		world.hold();
		await world.advance(ASKED);
		assert.equal(page.requests.length, 2);
		// That request gets no answer any more; what is asked from now on does.
		world.hold()();
		world.failing = true;
		end(page);
		await world.advance(HOUR / 4);
		page.render('all');
		await world.settle();
		assert.equal(page.shown('all').errors.length, 1);
	}
});

test('that the credential was refused is heard also of what the store asks for', async () => {
	for (const refuse of [
		() => {
			throw new GraphqlHttpError(401);
		},
		() => ({ errors: [{ message: 'no role', extensions: { code: 'FORBIDDEN' } }] })
	]) {
		const { world } = await visited(['open']);
		const state = await rendered(world);
		const page = world.open();
		page.replica.hydrate(state, state.scope);
		page.render('all');
		world.service.answer = refuse;
		await world.advance(ASKED);
		assert.equal(page.state.reason, 'refused');
		assert.deepEqual([world.copy, world.stored], [undefined, []]);
	}
});

test('a page is asked for too when its rows come later', async () => {
	const world = new World();
	const state = await rendered(world);
	world.online = false;
	const page = world.open();
	page.render('all');
	await world.advance(ASKED);
	assert.equal(page.requests.length, 2, 'it was lost, so it is asked for again');
	world.online = true;
	page.replica.hydrate(state, state.scope);
	await world.advance(2 * ASKED + SAVED);
	assert.equal(page.requests.length, 3);
	assert.equal(world.stored.length, 1);
});

test('a query of it that is shown later is asked for then', async () => {
	const world = new World();
	const state = await rendered(world, ['all', 'count']);
	const page = world.open();
	page.replica.hydrate(state, state.scope);
	page.render('all');
	await world.advance(60_000);
	page.render('count');
	await world.settle();
	assert.deepEqual([page.shown('count').status, page.requests.length], ['ready', 1]);
	await world.advance(ASKED + SAVED);
	assert.deepEqual([page.requests.length, world.stored.length], [2, 2]);
});

test('a page rendered on the server does not begin a copy', async () => {
	const world = new World();
	const state = await rendered(world);
	const page = world.open();
	await world.settle();
	page.replica.hydrate(state, { ...state.scope, user: 'ada' });
	await world.advance(SAVED);
	assert.equal(page.state.status, 'on');
	assert.equal(world.copy, undefined);
});

test('a page out of a cache does not extend a lifetime', async () => {
	const { world } = await visited();
	const [{ confirmedAt }] = world.stored;
	const state = await rendered(world);
	await world.advance(HOUR / 2);
	const page = await reopened(world, []);
	page.replica.hydrate(state, state.scope);
	page.render('all');
	await world.advance(HOUR / 4);
	assert.deepEqual(world.stored.map((query) => query.confirmedAt), [confirmedAt]);
	// It says nothing of the failed requests, and asks when the network is back.
	assert.deepEqual(
		[page.shown('all').status, page.shown('all').fetching, page.shown('all').errors.length],
		['ready', false, 0]
	);
	world.online = true;
	page.tab.dispatch('online');
	await world.advance(SAVED);
	assert.ok(world.stored[0].confirmedAt > confirmedAt);
	const { length } = page.requests;
	await world.advance(HOUR / 4);
	assert.equal(page.requests.length, length);
});

test('a query answered before the store was opened is asked for once more', async () => {
	const world = new World();
	const page = world.open({ offline: false });
	page.render('all');
	page.render('secrets');
	await world.advance(HOUR / 4);
	page.openOffline('ada');
	await world.advance(ASKED + SAVED);
	assert.equal(page.requests.length, 3);
	assert.equal(world.stored.length, 1);
	assert.ok(world.profile.now() - world.stored[0].confirmedAt < HOUR / 4);
});

test('so is one whose request was under way when the store was opened', async () => {
	for (const slow of [false, true]) {
		const world = new World();
		const page = world.open({ offline: false });
		const arrive = slow ? world.hold() : () => undefined;
		page.render('all');
		await world.settle();
		page.openOffline('ada');
		await world.settle();
		arrive();
		await world.advance(OPENING + SAVED);
		assert.equal(page.shown('all').status, 'ready');
		assert.equal(world.stored.length, 0, 'it was asked for before anybody looked at the disk');
		await world.advance(ASKED);
		assert.equal(page.requests.length, 2);
		assert.equal(world.stored.length, 1);
	}
});

test('the same rows make the same page on the server, whenever it is rendered', async () => {
	const world = new World();
	const first = await rendered(world);
	await world.advance(HOUR);
	assert.equal(json(await rendered(world)), json(first));
});

test('a query counts from when its answer was asked for, however late that comes', async () => {
	const world = new World();
	const page = world.open();
	page.render('all');
	await world.advance(SAVED);
	await world.advance(HOUR / 4);
	const at = world.profile.now();
	const arrive = world.hold();
	void page.refresh('all');
	await world.advance(HOUR / 4);
	arrive();
	await world.advance(SAVED);
	assert.equal(world.stored[0].confirmedAt, at);
});

test('one that was under way for a whole lifetime replaces no later one', async () => {
	const { world } = await visited(['count']);
	const [slow, page] = [world.open(), world.open()];
	const arrive = world.hold();
	slow.render('all');
	await world.settle();
	world.hold()(); // Only this one is held up.
	await world.advance(LIFETIME);
	page.render('all');
	await world.advance(SAVED);
	const { stored } = world;
	assert.equal(stored.length, 1);
	arrive();
	await world.advance(SAVED);
	assert.equal(slow.shown('all').status, 'ready');
	assert.deepEqual(world.stored, stored);
});

test('beside a later list with a row that it knows nothing of, a stored query is not complete', async () => {
	// The page has one state of the list that both read, and the notes of a new todo
	// are on no disk.
	const { world } = await visited(['notes']);
	const page = world.open();
	page.render('all');
	world.service.write('ada', 'todos', '3');
	await page.refresh('all');
	await world.advance(SAVED);
	await page.close();
	world.online = false;
	const both = await reopened(world, ['all', 'notes']);
	assert.equal(both.shown('all').data.todos.length, 3);
	assert.deepEqual([both.shown('notes').complete, both.shown('notes').data.todos.length], [false, 2]);
	const alone = await reopened(world, ['notes']);
	assert.deepEqual([alone.shown('notes').complete, alone.shown('notes').data.todos.length], [true, 2]);
});

test('nor does one that was asked for before the clock was set back by a lifetime', async () => {
	const { world } = await visited(['count']);
	const [slow, page] = [world.open(), world.open()];
	const arrive = world.hold();
	slow.render('all');
	await world.settle();
	world.hold()(); // Only this one is held up.
	world.profile.shifted -= LIFETIME + HOUR;
	page.render('all');
	await world.advance(SAVED);
	const { stored } = world;
	assert.equal(stored.length, 1);
	arrive();
	await world.advance(SAVED);
	assert.equal(slow.shown('all').status, 'ready');
	assert.deepEqual(world.stored, stored);
});

test('what another query leaves incomplete does not replace the last whole answer', async () => {
	const { world, seen } = await visited(['states']);
	const page = world.open();
	page.render('states');
	page.render('all');
	await world.advance(SAVED);
	const answer = world.service.answer.bind(world.service);
	world.service.answer = (user, query) => {
		if (query === 'states') throw new GraphqlHttpError(503);
		return answer(user, query);
	};
	world.service.write('ada', 'todos', '9');
	await page.refresh('all');
	await world.advance(SAVED);
	assert.equal(page.shown('states').complete, false);
	await page.close();
	const next = await reopened(world, ['states']);
	assert.equal(next.shown('states').complete, true);
	assert.equal(json(next.shown('states').data), seen.states);
});

/* The server's word. */

test('a page that comes back to a query does not replace the later answer of another', async () => {
	const world = new World();
	const page = world.open();
	page.render('all');
	page.render('notes');
	await world.advance(SAVED);
	page.leave('notes');
	world.service.write('ada', 'notes', '1n', { pinned: true });
	const other = world.open();
	other.render('notes');
	await world.advance(SAVED);
	const later = json(world.stored);
	page.render('notes');
	await world.advance(SAVED);
	assert.equal(page.shown('notes').status, 'ready');
	assert.equal(page.requests.length, 2, 'the replica still has the rows');
	assert.equal(json(world.stored), later);
});

test('the first answer under the same scope confirms the copy', async () => {
	const { world } = await visited(['all', 'open']);
	const page = await reopened(world, ['all', 'open']);
	world.online = true;
	world.service.write('ada', 'todos', '3');
	await page.refresh('all');
	await world.settle();
	assert.deepEqual(page.state, { status: 'on', unconfirmed: false });
	assert.match(json(page.shown('all').data), /todos\/3@1\.1/);
	await world.advance(ASKED);
	assert.equal(page.shown('open').status, 'ready', 'the other query was asked for in its turn');
	await world.advance(SAVED);
	assert.match(world.profile.rawText(), /todos\/3@1\.1/);
});

test('what was stored under other rights leaves the screen, also where the server has no answer yet', async () => {
	const { world } = await visited(['all', 'notes']);
	const page = await reopened(world, ['all', 'notes']);
	assert.equal(page.shown('notes').complete, true);
	world.online = true;
	world.service.role = 'guest';
	const answer = world.service.answer.bind(world.service);
	world.service.answer = (user, query) => {
		if (query === 'notes') throw new GraphqlHttpError(503);
		return answer(user, query);
	};
	await page.refresh('all');
	await world.settle();
	assert.equal(page.shown('all').complete, true);
	const { complete, status, data } = page.shown('notes');
	// As any query that failed, with or without offline use.
	assert.deepEqual({ complete, status, data }, { complete: false, status: 'error', data: { todos: [] } });
});

test('no row of other rights is on the screen beside one of the answer', async () => {
	const world = new World();
	const { service } = world;
	service.text = (user, table, { id }) => `${user}/${table}/${id}#${service.role}`;
	service.rows('ada');
	service.write('ada', 'todos', '2', { done: 'yes' });
	const before = world.open();
	before.render('all');
	await world.advance(SAVED);
	await before.close();
	const page = await reopened(world);
	page.render('open');
	const seen = [];
	page.watch('all').subscribe(({ data }) => seen.push(json(data)));
	world.online = true;
	service.role = 'guest';
	await page.refresh('open');
	await world.advance(ASKED);
	assert.match(seen[0], /1#member.*2#member/);
	assert.match(seen.at(-1), /1#guest.*2#guest/);
	assert.deepEqual(seen.filter((data) => /#guest/.test(data) && /#member/.test(data)), []);
});

test('a mistake of the program is not a missing network', async () => {
	const { world } = await visited();
	world.service.answer = () => {
		throw new TypeError('x is not a function');
	};
	const page = world.open();
	page.render('all');
	await world.advance(ASKED);
	assert.equal(page.shown('all').status, 'error');
	assertUnavailable(page, 'all');
	assert.equal(page.state.unconfirmed, false);
});

test('the first answer under other rights deletes the copy, nothing of it stays, and a new one begins', async () => {
	const { world } = await visited(['all', 'notes']);
	const page = await reopened(world, ['all', 'notes']);
	const seen = [];
	page.replica
		.watch(artifact('notes', page.schema), {}, { live: false })
		.subscribe(({ complete, stale }) => seen.push({ complete, stale, state: page.state }));
	world.online = true;
	world.service.role = 'guest';
	await page.refresh('all');
	await world.settle();
	assert.equal(page.shown('all').complete, true, 'the answer itself is shown');
	assert.ok(seen.some(({ complete, stale }) => complete && stale));
	assert.ok(
		!seen.some(({ complete, stale, state }) => complete && stale && !state.unconfirmed),
		'rows of the deleted copy were shown as confirmed'
	);
	assert.deepEqual(page.state, { status: 'on', unconfirmed: false, reason: 'scope-changed' });
	assert.equal(world.copy.scope.authorizationGeneration, 'rights:guest');
	await world.advance(ASKED + SAVED);
	assert.equal(world.stored.length, 2);
	assert.doesNotMatch(json(world.stored), /rights:member/);
});

test('an answer that is not admitted neither confirms the copy nor ends it', async () => {
	const { world, seen } = await visited();
	const { copy, stored } = world;
	const page = await reopened(world);
	world.online = true;
	const { service } = world;
	const answer = service.answer.bind(service);
	service.answer = (user, query) => {
		const envelope = answer(user, query);
		// The same row twice, with other evidence each time.
		const { records } = envelope.extensions.distributed.snapshot;
		records.push({ ...records[0], revision: '9' });
		return envelope;
	};
	await page.refresh('all');
	await world.settle();
	assert.equal(page.shown('all').status, 'error');
	assert.equal(page.replica.scope, undefined);
	assert.deepEqual(page.state, { status: 'on', unconfirmed: false });
	assert.equal(page.shown('all').complete, false, 'there is a network');
	assert.deepEqual([world.copy, world.stored], [copy, stored]);
	world.online = false;
	await page.refresh('all');
	await world.advance(ASKED);
	assert.equal(json(page.shown('all').data), seen.all);
});

for (const [name, refusal] of [
	['401', new GraphqlHttpError(401)],
	['403', new GraphqlHttpError(403)]
]) {
	test(`a refused credential (${name}) deletes the copy`, async () => {
		const { world } = await visited();
		const page = await reopened(world);
		const { service } = world;
		world.online = true;
		service.answer = () => {
			throw refusal;
		};
		await page.refresh('all');
		await world.settle();
		assert.equal(page.state.reason, 'refused');
		assertUnavailable(page, 'all');
		assert.deepEqual([world.copy, world.stored], [undefined, []]);
	});
}

/** The client of an application with tokens, of which `ada-1` has just expired. */
/** A page of ada's over a copy, its client given `session` and answered by `fetch`. */
function clientPage(world, session, fetch) {
	const page = world.open({ offline: false });
	const { setTimeout, clearTimeout } = page.tab;
	const client = createDistributedClient({
		url: 'http://service/graphql',
		onAuthError: () => undefined,
		session,
		fetch: bounded(fetch),
		replica: {
			scheduler: { now: () => world.profile.clock.now(), setTimeout, clearTimeout },
			random: () => 0
		}
	});
	page.replica = client.replica;
	page.openOffline('ada');
	page.render('all');
	return { page, client };
}

const EXPIRED = () => Response.json({ error: 'expired' }, { status: 401 });

test('a token that is renewed after a 401 leaves the copy alone', async () => {
	// Also if the session cannot be read for a moment after it was renewed.
	for (const fails of [0, 2, 3]) {
		const { world, seen } = await visited();
		let token = 'ada-1';
		let reads = 0;
		const { page } = clientPage(
			world,
			{
				getAuth: () => {
					if (token === 'ada-2' && (reads += 1) === fails) throw new Error('no session');
					return { accessToken: token };
				},
				subscribe: () => () => undefined
			},
			async (_, { headers }) => {
				if (new Headers(headers).get('authorization') === 'Bearer ada-2') {
					return Response.json(world.service.answer('ada', 'all'));
				}
				token = 'ada-2';
				return EXPIRED();
			}
		);
		await world.advance(ASKED);
		assert.equal(token, 'ada-2');
		assert.deepEqual(page.state, { status: 'on', unconfirmed: false });
		assert.equal(world.stored.length, 1);
		assert.equal(json(page.shown('all').data), seen.all);
	}
});

test('a renewal that fails is no refusal of a token that somebody else renewed meanwhile', async () => {
	const { world } = await visited();
	let token = 'ada-1';
	const provider = Promise.withResolvers();
	const { page } = clientPage(
		world,
		{ getAuth: () => ({ accessToken: token }), renew: () => provider.promise },
		async (_, { headers }) =>
			new Headers(headers).get('authorization') === 'Bearer ada-2'
				? Response.json(world.service.answer('ada', 'all'))
				: EXPIRED()
	);
	await world.settle();
	// Another tab did, and nothing tells this client of it.
	token = 'ada-2';
	provider.reject(new Error('invalid_grant: the refresh token was used before'));
	await world.advance(SAVED);
	assert.deepEqual(page.state, { status: 'on', unconfirmed: false });
	assert.deepEqual([world.copy.user, world.stored.length], ['ada', 1]);
});

test('a refusal of a cookie session does not count against the one after it', async () => {
	const { world } = await visited();
	let user = 'ada';
	const refusal = Promise.withResolvers();
	// Every session has the same credential, as far as a script can see.
	const { page, client } = clientPage(world, { getAuth: () => ({}) }, async () =>
		user === 'ada' ? refusal.promise : Response.json(world.service.answer(user, 'all'))
	);
	await world.settle();
	user = 'bob';
	client.invalidateAuthorization();
	page.openOffline('bob');
	await world.advance(ASKED + SAVED);
	assert.deepEqual([world.copy.user, world.stored.length], ['bob', 1]);
	refusal.resolve(EXPIRED());
	await world.advance(SAVED);
	assert.equal(page.state.status, 'on', `the store is ${page.state.reason}`);
	assert.deepEqual([world.copy?.user, world.stored.length], ['bob', 1]);
});

test('a refusal of the cookie session in use deletes the copy', async () => {
	const { world } = await visited();
	const { page, client } = clientPage(world, { getAuth: () => ({}) }, async () => EXPIRED());
	client.invalidateAuthorization();
	await world.advance(SAVED);
	assert.equal(page.state.reason, 'refused');
	assert.deepEqual([world.copy, world.stored], [undefined, []]);
});

test('a live stream whose token is renewed (4401) leaves the copy on the disk', async () => {
	const { world } = await visited();
	const { copy, stored } = world;
	const page = await reopened(world, []);
	page.render('all', { live: true });
	await world.settle();
	page.live.error(new GraphqlWsError('closed', true, 4401));
	await world.settle();
	assert.deepEqual(page.state, { status: 'on', unconfirmed: false });
	assertUnavailable(page, 'all');
	assert.deepEqual([world.copy, world.stored], [copy, stored]);
});

test('a live stream for which the user lacks the role deletes the copy', async () => {
	const { world } = await visited();
	const page = await reopened(world, []);
	page.render('all', { live: true });
	await world.settle();
	page.live.next({ data: null, errors: [{ message: 'no', extensions: { code: 'FORBIDDEN' } }] });
	await world.settle();
	assert.equal(page.state.reason, 'refused');
	assertUnavailable(page, 'all');
	assert.deepEqual([world.copy, world.stored], [undefined, []]);
});

test('nor does a refusal of the next user, once the page has none', async () => {
	const { world } = await visited();
	const page = world.open({ offline: false });
	world.session = 'bob';
	const arrive = world.hold();
	page.render('all');
	await world.settle();
	page.openOffline('ada');
	await world.settle();
	arrive();
	await world.settle();
	assert.equal(page.state.reason, 'user-mismatch');
	world.session = null;
	await page.refresh('all');
	await world.advance(SAVED);
	assert.deepEqual([world.copy.user, world.stored.length], ['ada', 1]);
	page.offline.destroy();
	assert.equal(page.state.reason, 'user-mismatch', 'the first reason stays');
});

test('a refusal deletes the copy of the user, whatever tables it holds', async () => {
	const { world } = await visited(['all'], { models: ['todos'] });
	const page = await reopened(world, []);
	page.tab.hears = () => false;
	const older = world.open({ models: ['todos'] });
	await older.offline.signOut();
	const again = world.open({ models: ['todos'] });
	world.online = true;
	again.render('all');
	await world.advance(SAVED);
	assert.equal(world.stored.length, 1);
	world.session = null;
	page.render('open');
	await world.settle();
	assert.equal(page.state.reason, 'refused');
	assert.deepEqual([world.copy, world.stored], [undefined, []]);
});

test('a credential refused before the copy was read deletes it too', async () => {
	const { world } = await visited();
	world.session = null;
	const page = world.open({ user: 'ada' });
	page.render('all');
	await world.advance(SAVED);
	assert.equal(page.state.reason, 'refused');
	assertUnavailable(page, 'all');
	assert.deepEqual([world.copy, world.stored], [undefined, []]);
});

test('a server that fails takes the copy off the screen, and is asked until it answers', async () => {
	const { world, seen } = await visited();
	const page = await reopened(world);
	const { copy, stored } = world;
	const { answer } = world.service;
	world.online = true;
	world.service.answer = () => {
		throw new GraphqlHttpError(503);
	};
	await page.refresh('all');
	await world.advance(10_000);
	assertUnavailable(page, 'all');
	assert.deepEqual(page.state, { status: 'on', unconfirmed: false });
	assert.deepEqual([world.copy, world.stored], [copy, stored], 'it says nothing about the copy');
	world.service.answer = answer;
	await world.advance(60_000);
	assert.equal(page.shown('all').status, 'ready');
	assert.equal(json(page.shown('all').data), seen.all);
	const { length } = page.requests;
	await world.advance(10 * 60_000);
	assert.equal(page.requests.length, length);
});

test('while an answer can still come, nothing of the copy is shown', async () => {
	const { world, seen } = await visited(['all', 'open']);
	const page = world.open();
	const { answer } = world.service;
	const arrived = Promise.withResolvers();
	world.service.answer = async function (user, query) {
		if (query === 'open') return answer.call(this, user, query);
		world.profile.busy -= 1;
		await arrived.promise;
		world.profile.busy += 1;
		throw new GraphqlNetworkError('Failed to fetch');
	};
	page.render('all');
	page.render('open');
	await world.advance(HOUR / 4);
	assert.equal(page.shown('all').complete, false, 'however slow the network is');
	assert.equal(page.shown('open').stale, false);
	arrived.resolve();
	await world.settle();
	assert.equal(json(page.shown('all').data), seen.all);
	assert.equal(page.shown('all').stale, true);
});

test('any answer takes the copy off the screen, and what it was shown for is asked for in its turn', async () => {
	const { world, seen } = await visited(['all', 'count', 'open']);
	const page = world.open();
	page.render('count');
	await world.settle();
	world.online = false;
	const shown = [];
	page.render('all').subscribe(({ data }) => shown.push(json(data)));
	page.render('open');
	// Long enough for the store to ask only once a minute.
	await world.advance(HOUR / 4);
	assert.deepEqual(['all', 'open'].map((query) => json(page.shown(query).data)), [seen.all, seen.open]);
	assert.deepEqual([...new Set(shown)], ['{}', seen.all], 'a retry does not blank it');

	world.online = true;
	const release = world.hold();
	const asked = page.requests.length;
	void page.refresh('count');
	await world.settle();
	assert.equal(json(page.shown('all').data), seen.all, 'the answer is not there yet');
	const { answer } = world.service;
	world.service.answer = function (...query) {
		// The answers to these two are slow to come.
		return new Promise((resolve) => {
			world.profile.busy -= 1;
			world.later = () => resolve(answer.apply(this, query));
		});
	};
	release();
	await world.settle();
	assertUnavailable(page, 'all');
	assertUnavailable(page, 'open');
	assert.equal(page.requests.length, asked + 1, 'and at no other time');
	await world.advance(MINUTE);
	assert.equal(page.requests.length, asked + 3);
	assert.equal(page.shown('all').fetching, true);
});

test('an unconfirmed copy asks until the server answers, and no longer', async () => {
	const { world } = await visited();
	const page = world.open();
	world.online = false;
	page.render('all');
	await world.settle();
	assert.equal(page.state.unconfirmed, true);
	const asked = page.requests.length;
	await world.advance(10_000);
	assert.ok(page.requests.length > asked, 'nobody asked again');
	world.online = true;
	page.tab.dispatch('online');
	await world.settle();
	assert.equal(page.state.unconfirmed, false);
	const answered = page.requests.length;
	await world.advance(10 * 60_000);
	assert.equal(page.requests.length, answered, 'it kept asking');
	assert.equal(page.tab.timerCount(), 0, 'it still works for a copy that has served');
});

test('a page that shows nothing of a copy, once it was answered, asks no more than one without offline use', async () => {
	const world = new World();
	const page = world.open();
	page.render('count');
	await world.advance(SAVED);
	world.service.answer = () => {
		throw new GraphqlHttpError(503);
	};
	page.render('all');
	await world.settle();
	const asked = page.requests.length;
	page.tab.dispatch('online');
	await world.advance(10 * 60_000);
	assert.equal(page.requests.length, asked);
});

test('one answer ends the copy, and the rest of it is asked for in its turn', async () => {
	const { world } = await visited(['all', 'count']);
	const page = await reopened(world, ['all', 'count']);
	world.online = true;
	await page.refresh('all');
	await world.settle();
	assert.equal(page.state.unconfirmed, false);
	await world.advance(ASKED);
	assert.equal(page.shown('count').stale, false);
	assert.equal(page.shown('count').status, 'ready');
	const asked = page.requests.length;
	await world.advance(HOUR / 2);
	assert.equal(page.requests.length, asked, 'a page that is up to date still asks');
});

test('an unconfirmed copy is no authority', async () => {
	// Commands that cannot ask the server for one of them are not kept.
	const world = new World();
	world.service.schema = COMMAND_SCHEMA_HASH;
	const before = world.open();
	before.render('all');
	await world.advance(SAVED);
	await before.close();
	const page = await reopened(world);
	assert.equal(page.shown('all').complete, true);
	assert.equal(page.replica.scope, undefined);
	assert.throws(() => page.replica.dehydrate(), /before the server establishes/);
	await page.refresh('all');
	for (const { extensions } of page.requests) {
		assert.doesNotMatch(json(extensions ?? {}), /cacheScope|cache:ada|resume:/);
	}
	const { run, requests } = commandRuntime(
		page.replica,
		commandArtifact({ model: { id: 'Todo', identityFields: ['id'] } })
	);
	await assert.rejects(run({ id: '1', title: 'PREDICTED' }), {
		code: 'REPLICA_COMMAND_AUTHORITY_UNAVAILABLE'
	});
	assert.deepEqual(requests, []);
	assert.doesNotMatch(json(page.shown('all').data), /PREDICTED/);
});

test('the server\'s first word wins over a stored row that claims to be newer', async () => {
	const world = new World();
	for (let edit = 0; edit < 5; edit += 1) world.service.write('ada', 'todos', '1');
	world.service.delete('ada', 'todos', '2');
	world.service.write('ada', 'todos', '2');
	const before = world.open();
	before.render('all');
	before.render('open');
	await world.advance(SAVED);
	assert.match(world.profile.rawText(), /todos\/1@1\.6/);
	await before.close();

	const page = await reopened(world, ['all', 'open']);
	// The database was restored: the same rows, at earlier lives and revisions.
	const restored = new World().service;
	world.service.answer = (...query) => restored.answer(...query);
	world.online = true;
	await page.refresh('all');
	await world.settle();
	assert.match(json(page.shown('all').data), /todos\/1@1\.1.*todos\/2@1\.1/);
	await page.refresh('open');
	assert.equal(page.shown('open').complete, true);
	assert.doesNotThrow(() => page.replica.dehydrate());
});

test('what the server rendered or answered is not replaced by an older copy', async () => {
	const { world } = await visited(['all', 'open']);
	world.service.write('ada', 'todos', '1');
	const page = world.open();
	page.render('all');
	await world.settle();
	world.online = false;
	page.render('open');
	await world.settle();
	assert.match(json(page.shown('all').data), /todos\/1@1\.2/);
	assert.match(json(page.shown('open').data), /todos\/1@1\.2/, 'the shared row is the newer one');
	assert.equal(page.shown('open').stale, true);
});

test('a page the server rendered for another user is not stored under this one', async () => {
	const { world } = await visited();
	world.session = 'bob';
	const server = world.open({ offline: false });
	server.render('all');
	await world.settle();
	const state = server.replica.dehydrate();
	const page = world.open({ user: 'ada' });
	page.replica.hydrate(state, state.scope);
	page.render('all');
	await world.advance(SAVED);
	assert.equal(page.state.status, 'on', 'the state does not say whose it is');
	assert.doesNotMatch(world.profile.rawText(), /bob/);
	await world.advance(ASKED);
	assert.equal(page.state.reason, 'user-mismatch', 'but the next answer does');
	assert.deepEqual([world.copy.user, world.stored], ['bob', []]);
});

test('what the server rendered confirms the copy as an answer does', async () => {
	const { world } = await visited(['all', 'count']);
	const server = world.open({ offline: false });
	server.render('all');
	await world.settle();
	const state = server.replica.dehydrate();
	const page = await reopened(world, ['all', 'count']);
	assert.equal(page.state.unconfirmed, true);
	page.replica.hydrate(state, state.scope);
	await world.settle();
	assert.deepEqual(page.state, { status: 'on', unconfirmed: false });
	assert.equal(page.shown('all').stale, false);
	assert.equal(page.shown('count').stale, true);
});

test('also if that page has nothing of what the copy shows', async () => {
	const { world } = await visited(['count']);
	const server = world.open({ offline: false });
	server.render('all');
	await world.settle();
	const state = server.replica.dehydrate();
	const page = await reopened(world, ['count']);
	page.replica.hydrate(state, state.scope);
	await world.settle();
	assert.deepEqual(page.state, { status: 'on', unconfirmed: false });
	assert.equal(page.shown('count').complete, true);
	assert.equal(page.shown('count').stale, true);
});

test('a live query counts from when its stream was opened, and is asked for again in time', async () => {
	const world = new World();
	const page = world.open();
	page.render('all', { live: true });
	await world.advance(SAVED);
	const opened = world.stored[0].confirmedAt;
	await world.advance(HOUR / 4);
	world.service.write('ada', 'todos', '1');
	page.live.next(liveFrame(world, 'all'));
	await world.advance(SAVED);
	assert.match(world.profile.rawText(), /todos\/1@1\.2/);
	assert.ok(world.stored[0].confirmedAt - opened < SAVED, 'the frame does not say how old it is');
	const { live } = page;
	await world.advance(HOUR / 4);
	live.next(liveFrame(world, 'all'));
	const at = world.profile.now();
	await world.advance(ASKED + SAVED);
	assert.ok(world.stored[0].confirmedAt >= at);
	assert.notEqual(page.live, live, 'its frames count from now on too');
});

test('so is one whose stream overtakes what the store asks for', async () => {
	const world = new World();
	const page = world.open();
	page.render('all', { live: true });
	await world.advance(SAVED);
	await world.advance(HOUR / 2);
	const half = world.profile.now();
	page.live.next(liveFrame(world, 'all'));
	const arrive = world.hold();
	await world.advance(ASKED);
	page.live.next(liveFrame(world, 'all'));
	arrive();
	await world.advance(SAVED);
	assert.ok(world.stored[0].confirmedAt >= half);
});

test('an answer in which something failed does not extend a lifetime', async () => {
	const world = new World();
	const page = world.open();
	page.render('all');
	await world.advance(SAVED);
	const [{ confirmedAt }] = world.stored;
	await world.advance(HOUR / 2);
	failInPart(world);
	await page.refresh('all');
	await world.advance(SAVED);
	assert.equal(page.shown('all').complete, true, 'what it had stays');
	assert.equal(world.stored[0].confirmedAt, confirmedAt);
});

test('such an answer takes the copy off the screen as any other', async () => {
	const { world } = await visited();
	const page = await reopened(world);
	assert.equal(page.shown('all').complete, true);
	failInPart(world);
	world.online = true;
	await page.refresh('all');
	await world.settle();
	assertUnavailable(page, 'all');
	const { length } = page.requests;
	await world.advance(HOUR / 4);
	assert.equal(page.requests.length, length, 'the server has said what it has to say');
});

test('a query that was lost once is asked for until it is answered whole', async () => {
	const world = new World();
	const page = world.open();
	page.render('all');
	await world.advance(SAVED);
	const { answer } = world.service;
	world.online = false;
	await page.refresh('all');
	world.online = true;
	failInPart(world);
	await world.advance(2 * MINUTE);
	page.requests.length = 0;
	await world.advance(5 * MINUTE);
	assert.equal(page.requests.length, 5);
	assert.equal(page.shown('all').complete, true, 'and the page hears nothing of it');
	world.service.answer = answer;
	await world.advance(MINUTE);
	page.requests.length = 0;
	await world.advance(5 * MINUTE);
	assert.equal(page.requests.length, 0);
});

test('a query that the page left before it was lost is not asked for again', async () => {
	const world = new World();
	world.online = false;
	const page = world.open();
	const arrive = world.hold();
	page.render('all');
	await world.settle();
	assert.equal(page.requests.length, 1);
	page.leave('all');
	arrive();
	await world.advance(5 * MINUTE);
	assert.deepEqual(world.answers.map(({ outcome }) => outcome), ['unreached']);
	assert.equal(page.requests.length, 1);
});

test('nor is one that the page left after it was lost', async () => {
	const world = new World();
	world.online = false;
	const page = world.open();
	page.render('notes');
	page.render('all');
	await world.settle();
	page.leave('all');
	page.requests.length = 0;
	page.tab.dispatch('online');
	await world.advance(MINUTE);
	assert.ok(page.requests.length > 1, 'the control: the other one is');
	assert.ok(!page.requests.includes('all'));
});

test('what only the store asks for is asked for again also after a failure of the server', async () => {
	const world = new World();
	const page = world.open({ offline: false });
	page.render('all');
	await world.settle();
	page.requests.length = 0;
	world.failing = true;
	page.openOffline('ada');
	await world.advance(MINUTE);
	assert.equal(page.requests.length, 4, 'after 2, 6, 14 and 30 seconds');
	assert.equal(page.shown('all').status, 'ready');
	world.failing = false;
	await world.advance(MINUTE);
	assert.equal(world.stored.length, 1);
	assert.equal(page.requests.length, 5);
});

test('no answer from a server that is behind extends one either', async () => {
	const world = new World();
	world.service.write('ada', 'todos', '1');
	const page = world.open();
	page.render('all');
	await world.advance(SAVED);
	const [{ confirmedAt }] = world.stored;
	await world.advance(HOUR / 2);
	const behind = new World().service;
	world.service.answer = (...query) => behind.answer(...query);
	await page.refresh('all');
	await world.advance(SAVED);
	assert.match(json(page.shown('all').data), /todos\/1@1\.2/, 'the later rows stay');
	assert.equal(world.stored[0].confirmedAt, confirmedAt);
});

test('state of another scope that arrives while the disk is read keeps the copy away', async () => {
	for (let tasks = 0; tasks < 20; tasks += 1) {
		const { world } = await visited();
		world.service.role = 'guest';
		const server = world.open({ offline: false });
		server.render('count');
		await world.settle();
		const state = server.replica.dehydrate();
		const page = await reopened(world, []);
		page.render('all');
		for (let task = 0; task < tasks; task += 1) await macrotask();
		if (page.shown('all').complete) return assert.ok(tasks > 1, 'the disk was read at once');
		page.replica.hydrate(state, state.scope);
		await world.settle();
		assertUnavailable(page, 'all');
	}
	assert.fail('the disk was never read');
});

test('a dehydrated state carries nothing that came from the copy', async () => {
	const { world } = await visited(['all', 'open']);
	const page = await reopened(world, ['all', 'open']);
	world.online = true;
	await page.refresh('all');
	const state = page.replica.dehydrate();
	assert.equal(state.payload.cache.indexes.length, 1);
	const other = createDistributedReplica();
	assert.equal(other.hydrate(state, page.replica.scope), true);
	assert.equal(other.read(artifact('all', page.schema), {}).complete, true);
	assert.equal(other.read(artifact('open', page.schema), {}).complete, false);
});

/* What is saved. */

test('a prediction is never saved', async () => {
	const world = new World();
	const page = world.open();
	page.render('all');
	await world.advance(SAVED);
	page.predict('1', 'PREDICTED');
	assert.match(json(page.shown('all').data), /PREDICTED/);
	const before = world.profile.rawText();
	await world.advance(SAVED);
	assert.equal(world.profile.rawText(), before);
	world.service.write('ada', 'todos', '2');
	page.refresh('all');
	await world.advance(SAVED);
	assert.match(world.profile.rawText(), /todos\/2@1\.2/);
	assert.doesNotMatch(world.profile.rawText(), /PREDICTED/);
});

test('a page that is left soon after an answer has saved it', async () => {
	const world = new World();
	const page = world.open();
	page.render('all');
	await world.advance(100);
	page.kill();
	assert.equal(world.stored.length, 1);
});

test('a page that is hidden saves at once', async () => {
	const world = new World();
	const page = world.open();
	page.render('all');
	await world.settle();
	page.tab.dispatch('visibilitychange');
	await world.settle();
	page.kill();
	assert.equal(world.stored.length, 1);
});

test('a row that another answer changed is saved with every query that shows it', async () => {
	const world = new World();
	const page = world.open();
	page.render('all');
	page.render('open');
	await world.advance(SAVED);
	const at = world.profile.now();
	world.service.write('ada', 'todos', '1');
	await page.refresh('all');
	await world.advance(SAVED);
	await page.close();
	const next = await reopened(world, ['open']);
	assert.match(json(next.shown('open').data), /todos\/1@1\.2/);
	const open = world.stored.find(({ key }) => key.includes('query:open'));
	assert.ok(open.confirmedAt < at, 'its own answer is the older one');
});

test('a query that changes all the time is written twice a second', async () => {
	const world = new World();
	const page = world.open();
	page.render('all');
	await world.advance(SAVED);
	const { puts } = world.traffic;
	puts.length = 0;
	for (let times = 0; times < 20; times += 1) {
		world.service.write('ada', 'todos', '1');
		await page.refresh('all');
		await world.advance(100);
	}
	assert.ok(puts.length >= 3 && puts.length <= 5, `${puts.length} times in two seconds`);
});

test('only what changed is written, and only what is missing is read', async () => {
	const world = new World();
	const page = world.open();
	page.render('all');
	page.render('count');
	await world.advance(SAVED);
	const { gets, puts } = world.traffic;
	gets.length = 0;
	puts.length = 0;
	await page.refresh('count');
	await world.advance(SAVED);
	assert.equal(puts.length, 1);
	assert.match(puts[0], /query:count/);
	gets.length = 0;
	page.render('open');
	await world.settle();
	assert.deepEqual(gets, [], 'with a network the copy is not even read');
	world.online = false;
	await page.refresh('all');
	await world.settle();
	assert.deepEqual(gets, [], 'nor without one what the server has given');
	await page.close();
	const next = await reopened(world);
	gets.length = 0;
	next.render('count');
	await world.settle();
	assert.equal(next.shown('count').complete, true);
	assert.equal(gets.length, 1);
	assert.match(gets[0], /query:count/);
});

test('a list left at once is saved', async () => {
	const world = new World();
	const page = world.open();
	page.render('all');
	await world.settle();
	page.leave('all');
	await world.settle();
	assert.equal(world.stored.length, 1);
});

test('an empty list is empty, a list never loaded is unavailable', async () => {
	const world = new World();
	for (const id of ['1', '2']) world.service.write('ada', 'todos', id, { done: 'yes' });
	const before = world.open();
	before.render('open');
	await world.advance(SAVED);
	await before.close();
	const page = await reopened(world, ['open', 'all']);
	assert.deepEqual(page.shown('open').data, { todos: [] });
	assert.equal(page.shown('open').complete, true);
	assertUnavailable(page, 'all');
	assert.equal(page.shown('all').status, 'error');
});

test('a query that shares a stored list but was never loaded is not complete', async () => {
	const { world } = await visited(['all']);
	const page = await reopened(world, ['all', 'notes']);
	assert.equal(page.shown('all').complete, true);
	assert.equal(page.shown('notes').complete, false);
	assert.equal(page.shown('notes').status, 'error');
});

test('a related row that was never loaded is not known to be absent', async () => {
	const { world } = await visited(['all'], { models: ['todos'] });
	const page = await reopened(world, ['all', 'pins'], { models: ['todos'] });
	assert.equal(page.shown('all').complete, true);
	assert.equal(page.shown('pins').complete, false);
	world.online = true;
	world.service.write('ada', 'notes', '1n', { pinned: true });
	await page.refresh('pins');
	assert.deepEqual(
		page.shown('pins').data.todos.map(({ pinned }) => pinned?.id ?? null),
		['1n', null]
	);
	// One that the server said is absent is stored as such.
	const all = await visited(['pins']);
	const again = await reopened(all.world, ['pins']);
	assert.equal(json(again.shown('pins').data), all.seen.pins);
});

test('of a row that the server gave this page it counts as absent, as without offline use', async () => {
	for (const offline of [false, true]) {
		const world = new World();
		const page = world.open({ offline });
		page.render('all');
		await world.settle();
		world.online = false;
		page.render('pins');
		await world.settle();
		const { complete, data } = page.shown('pins');
		assert.equal(complete, true);
		assert.deepEqual(data.todos.map(({ pinned }) => pinned), [null, null]);
	}
});

test('of two stored queries with one list the newer is shown, whichever comes first', async () => {
	const { world } = await visited(['notes']);
	world.service.delete('ada', 'todos', '1');
	const page = world.open();
	page.render('all');
	await world.advance(SAVED);
	const seen = json(page.shown('all').data);
	await page.close();
	for (const queries of [['all', 'notes'], ['notes', 'all']]) {
		const again = await reopened(world, queries);
		assert.equal(json(again.shown('all').data), seen);
		await again.close();
	}
});

test('the first requests of a page wait for the disk, but not for long', async () => {
	const world = new World();
	const page = world.open({ offline: false });
	slowToOpen(page.tab);
	page.openOffline('ada');
	page.render('all', { live: true });
	page.render('open', { live: true });
	page.leave('open');
	await world.advance(HELD - 1);
	assert.deepEqual(page.requests, []);
	await world.advance(1);
	assert.deepEqual(
		page.requests.map(({ operationId }) => operationId).sort(),
		['live:all', 'query:all', 'query:open'],
		'and a stream that was left meanwhile is not opened'
	);
	assert.equal(page.shown('all').status, 'ready');
});

test('nor for a store that has ended', async () => {
	const world = new World();
	const page = world.open({ offline: false });
	slowToOpen(page.tab);
	page.openOffline('ada');
	page.render('all');
	await world.settle();
	assert.deepEqual(page.requests, []);
	page.offline.destroy();
	await world.settle();
	assert.equal(page.requests.length, 1);
});

/* Several tabs. */

test('a page that began the copy shows what another tab added to it', async () => {
	const world = new World();
	const [page, other] = [world.open(), world.open()];
	page.render('all');
	await world.advance(SAVED);
	other.render('notes');
	await world.advance(ASKED + SAVED);
	assert.equal(world.stored.length, 2);
	world.online = false;
	page.render('notes');
	await world.settle();
	assert.equal(page.shown('notes').complete, true);
});

test('of two applications under one name the last has the copy; under two each has its own', async () => {
	const world = new World();
	const first = world.open({ models: ['todos'] });
	first.render('all');
	await world.advance(SAVED);
	const second = world.open();
	second.render('all');
	await world.advance(HOUR / 4);
	assert.equal(first.state.reason, 'replaced');
	assert.equal(second.state.status, 'on');
	assert.deepEqual([first.requests.length, second.requests.length], [1, 1], 'they do not fight');
	first.openOffline('ada', { name: 'first' });
	await world.advance(ASKED + SAVED);
	assert.deepEqual([first.state.status, second.state.status], ['on', 'on']);
	await first.offline.signOut();
	assert.equal(world.stored.length, 1);
	assert.equal(second.state.status, 'on');
});

test('every tab saves what it sees, whatever became of the others', async () => {
	const world = new World();
	const [frozen, first, second] = [world.open(), world.open(), world.open()];
	await world.settle();
	frozen.tab.hears = () => false;
	first.render('all');
	second.render('open');
	await world.settle();
	first.kill();
	// The first one had begun the copy, so the second has to ask again.
	await world.advance(ASKED + SAVED);
	assert.deepEqual(world.stored.map(({ key }) => /query:(\w+)/.exec(key)[1]), ['open']);
	second.render('all');
	await world.advance(SAVED);
	assert.equal(world.stored.length, 2);
	assert.equal(second.state.status, 'on');
});

test('of two tabs the last to save a query decides, and what it saved says how old it is', async () => {
	const world = new World();
	const [writer, behind] = [world.open(), world.open()];
	writer.render('count');
	await world.advance(ASKED);
	behind.render('all');
	await world.settle();
	const at = world.answers.findLast((answer) => answer.page === behind).at;
	await world.profile.clock.advance(1);
	world.service.write('ada', 'todos', '1');
	writer.render('all');
	await world.settle();
	writer.leave('all');
	await world.settle();
	assert.match(world.profile.rawText(), /todos\/1@1\.2/);
	await world.advance(SAVED);
	const stored = world.stored.find(({ key }) => key.includes('query:all'));
	assert.equal(stored.confirmedAt, at);
	assert.doesNotMatch(json(stored), /todos\/1@1\.2/);
});

test('when the person clears the data of the site, the copy leaves the screen too', async () => {
	const { world } = await visited();
	const page = await reopened(world);
	assert.equal(page.shown('all').complete, true);
	world.profile.clearSiteData();
	await world.settle();
	assert.equal(page.state.reason, 'replaced');
	assertUnavailable(page, 'all');
	assert.equal(world.profile.databases.size, 0);
});

/* A deployment. */

test('a copy of another schema is not shown, and deleted with the next answer', async () => {
	const { world } = await visited(['all', 'open']);
	world.service.schema = 'schema-2';
	const page = await reopened(world);
	assertUnavailable(page, 'all');
	assert.deepEqual(page.state, { status: 'on', unconfirmed: false, reason: 'schema-changed' });
	assert.equal(world.stored.length, 2);
	world.online = true;
	await page.refresh('all');
	await world.advance(SAVED);
	assert.equal(world.stored.length, 1);
	const seen = json(page.shown('all').data);
	await page.close();
	const later = await reopened(world);
	assert.equal(json(later.shown('all').data), seen);
	assert.equal(later.state.reason, undefined);
});

test('a page of the old version cannot add to the copy of the new one', async () => {
	const world = new World();
	const old = world.open();
	old.render('all');
	await world.advance(SAVED);
	world.service.schema = 'schema-2';
	const page = world.open();
	page.render('all');
	await world.advance(SAVED);
	assert.equal(page.state.reason, 'schema-changed');
	old.leave('all');
	old.render('all');
	await world.advance(SAVED);
	assert.equal(old.state.reason, 'replaced');
	assert.equal(world.copy.scope.schemaHash, 'schema-2');
	assert.ok(world.stored.every(({ key }) => key.includes('schema-2')));
});

/* Where the browser cannot store. */

for (const missing of ['indexedDB', 'BroadcastChannel']) {
	test(`without ${missing} offline use is off and nothing else changes`, async () => {
		const world = new World();
		const page = world.open({ missing: [missing] });
		page.render('all');
		await world.advance(SAVED);
		assert.deepEqual(page.states, [{ status: 'off', unconfirmed: false, reason: 'unsupported' }]);
		assert.equal(page.shown('all').status, 'ready');
		assert.equal(world.profile.databases.size, 0);
		await page.offline.signOut();
		page.offline.destroy();
	});
}

for (const [operation, error] of [
	['open', new DOMException('private window', 'InvalidStateError')],
	['put', new DOMException('disk full', 'QuotaExceededError')]
]) {
	test(`${error.name} (${operation}) turns offline use off and tells why`, async () => {
		const world = new World();
		world.profile.fail[operation] = error;
		const page = world.open();
		page.render('all');
		await world.advance(SAVED);
		assert.equal(page.state.status, 'off');
		assert.equal(page.state.reason, 'storage-failed');
		assert.equal(page.state.error, error);
		assert.equal(page.shown('all').status, 'ready');
		await page.refresh('all');
		assert.equal(page.shown('all').status, 'ready');
		assert.equal(page.tab.listenerCount(), 0);
	});
}

test('a copy that can no longer be updated stays until its lifetime ends', async () => {
	const world = new World();
	const page = world.open();
	page.render('all');
	await world.advance(SAVED);
	const { copy, stored } = world;
	world.service.write('ada', 'todos', '1');
	page.refresh('all');
	await world.settle();
	const quota = new DOMException('disk full', 'QuotaExceededError');
	world.profile.fail.put = quota;
	await world.advance(SAVED);
	assert.deepEqual([page.state.reason, page.state.error], ['storage-failed', quota]);
	assert.deepEqual([world.copy, world.stored], [copy, stored]);
	await world.advance(LIFETIME);
	await reopened(world);
	assert.deepEqual(world.stored, []);
});

test('a tab makes way for a newer version', async () => {
	const { world } = await visited();
	const page = await reopened(world);
	const request = world.profile.tab().indexedDB.open(DATABASE, 99);
	let blocked = false;
	request.onblocked = () => (blocked = true);
	await world.settle();
	assert.equal(blocked, false);
	assert.equal(page.state.reason, 'replaced');
	assertUnavailable(page, 'all');
});

test('a damaged copy is not shown as complete, and one that cannot be read not at all', async () => {
	for (const damage of [
		(row) => (row.cache.records[0].fields = {}),
		(row) => (row.cache.records = []),
		(row) => (row.cache.indexes = [])
	]) {
		const { world } = await visited();
		damage(world.stored[0]);
		assert.equal((await reopened(world)).shown('all').complete, false);
	}
	const { world } = await visited();
	world.stored[0].cache = 'nonsense';
	const page = await reopened(world);
	assertUnavailable(page, 'all');
	assert.equal(page.state.reason, 'storage-failed');
	await page.close();
	world.online = true;
	const next = world.open();
	next.render('all');
	await world.advance(SAVED);
	await next.close();
	assert.equal((await reopened(world)).shown('all').complete, true, 'an answer replaces it');
});

test('rows of which nobody knows whose they are do not become those of the next user', async () => {
	for (const damage of [
		{ id: undefined },
		{ count: '1' },
		{ saves: undefined },
		{ erased: undefined },
		{ owner: { user: undefined } },
		{ owner: { models: undefined } },
		{ owner: { scope: undefined } }
	]) {
		const { world } = await visited(['all', 'notes']);
		const { head } = world;
		const owner = { ...head.owner, ...damage.owner };
		const { rows } = world.profile.databases.get(DATABASE).stores.get('copy');
		rows.set('head', { ...head, ...damage, owner });
		const page = await reopened(world);
		assertUnavailable(page, 'all');
		await page.close();
		world.online = true;
		world.session = 'bob';
		const next = world.open({ user: 'bob' });
		next.render('count');
		await world.advance(SAVED);
		assert.deepEqual([world.copy.user, world.stored.length], ['bob', 1]);
		const { count, saves, erased } = world.head;
		assert.ok([count, saves, erased].every(Number.isSafeInteger));
		assert.doesNotMatch(world.profile.rawText(), /ada\//);
	}
});

test('a listener that throws keeps nobody else from hearing', async () => {
	const { reportError } = globalThis;
	const reported = [];
	globalThis.reportError = ({ errors }) => reported.push(...errors);
	try {
		const world = new World();
		const page = world.open({ offline: false });
		page.openOffline('ada');
		const heard = [];
		const wrong = new Error('a mistake of the page');
		page.offline.subscribe(({ status }) => {
			if (status === 'on') throw wrong;
		});
		page.offline.subscribe(({ status }) => heard.push(status));
		await world.settle();
		assert.deepEqual(heard, ['opening', 'on']);
		assert.deepEqual(reported, [wrong]);
	} finally {
		globalThis.reportError = reportError;
	}
});

test('destroying it leaves the copy and no listener behind', async () => {
	const world = new World();
	const page = world.open();
	page.render('all');
	await world.settle();
	page.offline.destroy();
	await world.settle();
	assert.equal(world.stored.length, 1, 'what was seen last is saved on the way out');
	assert.equal(page.state.reason, 'closed');
	assert.equal(page.tab.listenerCount(), 0);
	assert.equal(page.tab.timerCount(), 0);
	assert.equal(page.tab.connections.size, 0);
	assert.equal(world.profile.channels.size, 0);
	assert.deepEqual([...OPTED_IN], world.copy.models);
});

test('nor does one that is destroyed while it opens leave anything', async () => {
	for (let tasks = 0; tasks < 30; tasks += 1) {
		const world = new World();
		const page = world.open();
		for (let task = 0; task < tasks; task += 1) await macrotask();
		const opened = page.state.status === 'on';
		const { length } = world.profile.durabilities;
		page.offline.destroy();
		await world.settle();
		assert.equal(world.profile.durabilities.length, length, 'it does not begin to read the disk');
		assert.equal(page.tab.timerCount(), 0);
		assert.equal(page.tab.connections.size, 0);
		assert.equal(world.profile.channels.size, 0);
		if (opened) return assert.ok(tasks > 1);
	}
	assert.fail('it never opened');
});

test('the store watches each query once, as long as the page shows it', async () => {
	const world = new World();
	const page = world.open({ offline: false });
	const { replica } = page;
	const host = replica[replicaOffline].bind(replica);
	let watched = 0;
	replica[replicaOffline] = (observer) => {
		const given = host(observer);
		const watch = (...args) => {
			const stop = given.engine.watch(...args);
			watched += 1;
			return () => {
				watched -= 1;
				stop();
			};
		};
		const engine = new Proxy(given.engine, {
			get: (engine, name) => (name === 'watch' ? watch : engine[name].bind(engine))
		});
		return { ...given, engine };
	};
	page.openOffline('ada');
	page.render('all');
	page.render('count');
	const second = replica.watch(artifact('all', 'schema-1'), {}, { live: false });
	await world.settle();
	assert.equal(watched, 2);
	second.destroy();
	page.leave('count');
	await world.advance(HOUR / 4);
	assert.equal(watched, 1);
	page.offline.destroy();
	page.render('open');
	await world.settle();
	assert.equal(watched, 0);
});
