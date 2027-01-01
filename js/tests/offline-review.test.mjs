/**
 * Review of the offline copy (PR #623). Each test states a rule of
 * `src/offline/index.ts`, the README or the pull request, and failed on
 * 7a311f9cd because the rule did not hold there, or guards a check that no
 * other test noticed.
 */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createDistributedClient } from '../dist/client.js';
import { GraphqlHttpError, GraphqlWsError } from '../dist/index.js';
import { createDistributedReplica } from '../dist/replica/index.js';
import { ASKED, LIFETIME, SAVED, World, artifact } from './fixtures/offline-world.mjs';
import {
	COMMAND_SCHEMA_HASH,
	atomicResponse,
	commandArtifact,
	commandRuntime
} from './fixtures/replica-commands.mjs';

const json = JSON.stringify;

/** `user` saw `queries` and closed the page. */
async function visited(queries = ['all'], world = new World()) {
	const page = world.open();
	for (const query of queries) page.render(query);
	await world.advance(SAVED);
	await page.close();
	return world;
}

/** Open a page without a network and show `queries`. */
async function reopened(world, queries = ['all'], options = {}) {
	world.online = false;
	const page = world.open(options);
	for (const query of queries) page.render(query);
	await world.settle();
	return page;
}

const saved = (world, query) => world.stored.find(({ key }) => key.includes(`query:${query}`));

/* 1. One user's rows are stored for, and shown to, another. */

/** Nothing of ada's may be on the disk as bob's, or on bob's screen. */
async function assertBobFindsNothing(world) {
	const mislabelled = world.copy?.user === 'bob' && /ada\/todos/.test(world.profile.rawText());
	for (const page of [...world.pages]) await page.close();
	const bob = await reopened(world, ['all'], { user: 'bob' });
	assert.doesNotMatch(json(bob.shown('all').data), /ada\//, "bob sees ada's rows without a network");
	assert.equal(mislabelled, false, "ada's rows are on the disk as bob's");
}

/**
 * Everything as the README asks for: ada signed out and that was awaited, the
 * requests carry bob's cookie, the session source said so, and only then bob
 * is named. With a cookie the credential the client compares never changes, so
 * the replica still holds ada's rows and scope, and they become bob's copy.
 */
test('a user who signed out is not stored under the next one (cookie session)', async () => {
	const world = new World();
	const page = world.open({ offline: false });
	let sessionChanged;
	const client = createDistributedClient({
		session: {
			getAuth: () => ({}),
			subscribe(listener) {
				sessionChanged = listener;
				return () => undefined;
			}
		},
		replica: {
			scheduler: {
				now: () => world.profile.clock.now(),
				setTimeout: page.tab.setTimeout,
				clearTimeout: page.tab.clearTimeout
			},
			transport: {
				onAnswer: () => () => undefined,
				fetch: async ({ artifact }) =>
					world.service.answer(world.session, artifact.id.slice('query:'.length))
			}
		}
	});
	page.replica = client.replica;
	page.openOffline('ada');
	page.render('all');
	await world.advance(SAVED);

	await page.offline.signOut();
	world.session = 'bob';
	sessionChanged();
	await world.settle();
	page.openOffline('bob');
	await world.advance(SAVED);
	await assertBobFindsNothing(world);
});

/** The rule `59d988fb7` added, which looks at the copy that signing out deleted. */
test('after signing out, rows are not saved under another name while the page has the old session', async () => {
	const world = new World();
	const page = world.open();
	page.render('all');
	await world.advance(SAVED);
	page.offline.destroy();
	page.openOffline(null);
	await world.settle();
	page.offline.destroy();
	page.openOffline('bob');
	await world.advance(SAVED);
	await assertBobFindsNothing(world);
});

/**
 * "It notices only a new user under the scope of the one whose copy is there":
 * a page that starts has no scope yet, so opening deletes ada's copy, and with
 * it the scope that would have told whose session answers next.
 */
test('a new page that names bob notices the session of the user whose copy is there', async () => {
	const world = await visited();
	assert.equal(world.copy.user, 'ada');
	const page = world.open({ user: 'bob' });
	page.render('all');
	await world.advance(SAVED);
	await assertBobFindsNothing(world);
});

/* 2. A stored value is shown, and handed on, as the server's. */

/** `done` of todo 1 is `no` in the copy and `yes` at the server, which answered `all` only. */
async function columnOfTheCopy() {
	const world = await visited(['states']);
	world.service.write('ada', 'todos', '1', { done: 'yes' });
	world.online = true;
	const page = world.open();
	page.render('all');
	await world.advance(SAVED);
	world.online = false;
	page.render('states');
	await world.advance(SAVED);
	return { world, page };
}
const shownDone = (page) => page.shown('states').data.todos?.[0]?.done;

test('a column that only the copy has is shown as stale', async () => {
	const { page } = await columnOfTheCopy();
	assert.equal(page.shown('states').complete, true);
	assert.equal(shownDone(page), 'no');
	assert.equal(page.shown('states').stale, true, 'nothing tells it from an answer of the server');
});

test('a query completed by the copy is asked for when it is shown again', async () => {
	const { world, page } = await columnOfTheCopy();
	page.leave('states');
	world.online = true;
	page.render('states');
	await world.advance(10 * 60_000);
	assert.equal(shownDone(page), 'yes', 'online for ten minutes, and still the value of the copy');
});

test('a column of the copy leaves the screen when its lifetime ends', async () => {
	const { world, page } = await columnOfTheCopy();
	await world.advance(2 * LIFETIME);
	assert.equal(shownDone(page), undefined, 'last confirmed two lifetimes ago');
});

test('signing out takes a column of the copy off the screen', async () => {
	const { page } = await columnOfTheCopy();
	await page.offline.signOut();
	assert.equal(shownDone(page), undefined);
});

test('a dehydrated state carries no column of the copy', async () => {
	const { page } = await columnOfTheCopy();
	const state = page.replica.dehydrate();
	const other = createDistributedReplica();
	assert.equal(other.hydrate(state, page.replica.scope), true);
	const { complete, stale, data } = other.read(artifact('states', page.schema), {});
	assert.equal(complete && !stale, false, `another replica takes this for the server's: ${json(data)}`);
});

/** `#fill` places the rows, which tells every watch, and then says what they are. */
test('rows of the copy are marked before they are shown', async () => {
	const world = await visited();
	const page = await reopened(world, []);
	const seen = [];
	page.replica
		.watch(artifact('all', page.schema), {}, { live: false })
		.subscribe(({ complete }) => complete && seen.push(page.state.unconfirmed));
	await world.settle();
	assert.ok(seen.length > 0);
	assert.ok(!seen.includes(false), `unconfirmed, each time the rows were shown: ${seen}`);
});

/* 3. The lifetime is longer than the server's last answer allows. */

test('opening the store again without a network does not extend a lifetime', async () => {
	const world = new World();
	const page = world.open();
	page.render('all');
	await world.advance(SAVED);
	const { confirmedAt } = saved(world, 'all');
	world.online = false;
	await world.advance(LIFETIME * 0.9);
	page.offline.destroy();
	page.openOffline('ada');
	await world.advance(SAVED);
	assert.equal(saved(world, 'all').confirmedAt, confirmedAt);
});

test("another query's answer does not extend the lifetime of this one", async () => {
	const world = new World();
	const page = world.open();
	page.render('all');
	page.render('open');
	await world.advance(SAVED);
	// ada may not see todo 2 any more, and nobody asks for `all` again.
	world.service.delete('ada', 'todos', '2');
	await world.advance(LIFETIME * 0.9);
	world.service.write('ada', 'todos', '1');
	await page.refresh('open');
	await world.advance(SAVED);
	await page.close();
	await world.advance(LIFETIME / 2);
	const later = await reopened(world);
	assert.doesNotMatch(json(later.shown('all').data), /todos\/2@/, 'last confirmed 1.4 lifetimes ago');
});

test('a query leaves the screen when its own lifetime ends, also beside a newer one', async () => {
	const world = new World();
	const page = world.open();
	page.render('states');
	await world.advance(SAVED);
	page.leave('states');
	await world.advance(LIFETIME / 2);
	page.render('all');
	await world.advance(SAVED);
	await page.close();
	const later = await reopened(world, ['all', 'states']);
	assert.equal(later.shown('states').complete, true);
	await world.advance(LIFETIME / 2);
	assert.equal(later.shown('all').complete, true);
	assert.equal(later.shown('states').complete, false);
});

test('a clock set back keeps a copy that much longer each time, as nothing compares clocks', async () => {
	const world = await visited();
	// Each time to a moment after the last answer, so its age is never negative.
	for (let time = 0; time < 5; time += 1) {
		await world.advance(LIFETIME / 2);
		await (await reopened(world)).close();
		world.profile.clock.time -= LIFETIME / 2;
	}
	const page = await reopened(world);
	assert.equal(page.shown('all').complete, true);
	await world.advance(LIFETIME);
	assert.equal(page.shown('all').complete, false, 'but not once the clock is left alone');
});

/**
 * An Atomic command writes the row into every list it can prove, the placed
 * ones included: the list gets a revision, and nothing knows any more that the
 * rest of it came from the copy (its reason on the disk is `offline-copy`).
 */
test('a list of the copy that a command added to is not saved as confirmed', async () => {
	const world = new World();
	world.service.schema = COMMAND_SCHEMA_HASH;
	const [root] = artifact('all', COMMAND_SCHEMA_HASH).roots;
	const id = { field: 'id', scalar: 'String', codec: 'string', nullable: false };
	const local = { insert: 'local', delete: 'local', reorder: 'local', stableUpdate: 'local' };
	root.coverage = { kind: 'complete' };
	root.order = { input: { kind: 'literal', value: [{ id: 'asc' }] }, fields: [id], tieBreakers: [id] };
	root.pagination = { kind: 'complete', ...local };
	await visited(['all'], world);
	const { confirmedAt } = saved(world, 'all');

	await world.advance(LIFETIME / 2);
	const page = await reopened(world);
	const { service } = world;
	const answer = service.answer.bind(service);
	service.answer = (user, query) => {
		if (query === 'all') throw new GraphqlHttpError(503);
		return answer(user, query);
	};
	world.online = true;
	page.render('open');
	await world.settle();
	const model = { id: 'Todo', identityFields: ['id'] };
	const { run } = commandRuntime(page.replica, commandArtifact({ model, atomic: true }), (request) =>
		atomicResponse(request, page.replica.scope, {
			model,
			scopeToken: 'record:ada:todos:3',
			revision: '1'
		})
	);
	await run({ id: '3', title: 'new' });
	await world.advance(SAVED);
	assert.equal(saved(world, 'all').confirmedAt, confirmedAt, 'the server never answered `all` again');
});

/* 4. A refusal does not delete the copy. */

test('a credential refused after the first answer deletes the copy', async () => {
	const world = new World();
	const page = world.open();
	page.render('all');
	await world.advance(SAVED);
	// The session ended at the server: signed out elsewhere, or revoked.
	world.session = null;
	await page.refresh('all');
	await world.advance(SAVED);
	assert.deepEqual([world.copy, world.stored], [undefined, []]);
});

/**
 * `src/graphql/http.rs` answers a principal without the requested role with
 * 200 and this body, never with 403 (`AuthorityRefusal::Forbidden`, whose test
 * is `only_a_missing_role_is_refused_as_forbidden`).
 */
test('a user whose role was taken away does not keep the copy', async () => {
	const world = await visited();
	const page = await reopened(world);
	world.online = true;
	world.service.answer = () => ({
		data: null,
		errors: [
			{
				message:
					'GraphQL execution requires a named application surface for multi-role principals, a membership-checked role surface, or an anonymous session',
				extensions: { code: 'FORBIDDEN' }
			}
		]
	});
	await page.refresh('all');
	await world.settle();
	assert.equal(page.shown('all').complete, false);
	assert.deepEqual([world.copy, world.stored], [undefined, []]);
});

/* 5. The copy is lost, or saving ends, without need. */

test('a full disk does not delete a copy that only has to be read', async () => {
	const world = await visited();
	world.profile.fail.put = new DOMException('disk full', 'QuotaExceededError');
	const page = await reopened(world);
	assert.equal(page.shown('all').complete, true);
});

test('a credential renewed before the first answer does not end offline use', async () => {
	const world = new World();
	const page = world.open();
	// What `createDistributedClient` does when `getAuth` returns another token.
	page.replica.invalidateAuthorization();
	page.render('all');
	await world.advance(SAVED);
	assert.equal(page.state.status, 'on');
});

test('the rest of a confirmed copy is asked for until it is answered', async () => {
	const world = await visited(['all', 'count']);
	const page = await reopened(world, ['all', 'count']);
	world.online = true;
	await page.refresh('all');
	world.online = false;
	// The one time it asks again fails.
	await world.advance(60_000);
	world.online = true;
	await world.advance(10 * 60_000);
	assert.equal(page.shown('count').stale, false);
});

/*
 * Rules that hold, which no other test of the offline copy notices when they
 * are broken: each of these fails when the check it names is taken out.
 */

/** ada's page shows her copy without a network when the browser freezes it; bob signs in elsewhere. */
async function leftBehind() {
	const world = await visited();
	const page = await reopened(world);
	page.tab.hears = () => false;
	world.online = true;
	world.session = 'bob';
	const next = world.open();
	next.render('all');
	await world.advance(SAVED);
	assert.equal(page.shown('all').complete, true, 'a frozen page shows what it showed');
	return { world, page };
}

test('a page that wakes after another user signed in takes the copy off the screen', async () => {
	const { world, page } = await leftBehind();
	world.online = false;
	page.tab.dispatch('visibilitychange');
	await world.settle();
	assert.deepEqual(page.state, { status: 'on', unconfirmed: false });
	assert.equal(page.shown('all').complete, false);
});

test('a page that slept past the lifetime takes the copy off the screen when it wakes', async () => {
	const world = await visited();
	const page = await reopened(world);
	// A clock that ran on while the timers of the page stood still.
	world.profile.clock.time += LIFETIME;
	page.tab.dispatch('visibilitychange');
	assert.equal(page.shown('all').complete, false);
});

test("a page left behind does not make another user's copy its own (`create: false`)", async () => {
	const { world, page } = await leftBehind();
	// Its own credential is still good, and it reaches the server again.
	world.session = 'ada';
	await page.refresh('all');
	await world.advance(SAVED);
	assert.equal(world.copy.user, 'bob');
	assert.doesNotMatch(world.profile.rawText(), /ada\//);
	// Only what the server says after it knows of him.
	await world.advance(ASKED);
	assert.equal(world.copy.user, 'ada');
	assert.doesNotMatch(world.profile.rawText(), /bob\//);
});

test("a page that is refused does not delete another user's copy (`erase(owner)`)", async () => {
	const { world, page } = await leftBehind();
	world.session = null;
	await page.refresh('all');
	await world.settle();
	assert.equal(page.state.reason, 'refused');
	assert.equal(world.copy.user, 'bob');
	assert.equal(world.stored.length, 1);
});

test('the first answer after the credential changed is nobody\'s, also when no scope was known', async () => {
	const world = new World();
	const page = await reopened(world);
	page.replica.invalidateAuthorization();
	world.session = 'bob';
	world.online = true;
	await page.refresh('all');
	await world.advance(SAVED);
	assert.equal(page.state.reason, 'user-mismatch');
	assert.doesNotMatch(world.profile.rawText(), /bob\//);
});

test('nor when the schema changed as well', async () => {
	const world = await visited();
	world.service.schema = 'schema-2';
	const page = await reopened(world, []);
	page.replica.invalidateAuthorization();
	world.session = 'bob';
	world.online = true;
	page.render('all');
	await world.advance(SAVED);
	assert.equal(page.state.reason, 'user-mismatch');
	assert.doesNotMatch(world.profile.rawText(), /bob\//);
});

test('rows seen under the rights before are not saved under the new ones (`sameOwner` in `save`)', async () => {
	const world = await visited(['open']);
	const page = await reopened(world, []);
	world.online = true;
	page.render('all');
	await world.settle();
	page.tab.hears = () => false;
	// Its rows are not saved yet when the rights change and another page starts again.
	world.service.role = 'guest';
	const next = world.open();
	next.render('open');
	await world.settle();
	assert.equal(next.state.reason, 'scope-changed');
	next.offline.destroy();
	next.openOffline('ada');
	await world.advance(SAVED);
	assert.equal(page.shown('all').status, 'ready');
	assert.equal(world.copy.scope.authorizationGeneration, 'rights:guest');
	assert.equal(saved(world, 'all'), undefined);
});

test('a query is stored only if every root of it is opted in', async () => {
	const world = new World();
	const page = world.open();
	const { live, protocol, ...all } = artifact('all', page.schema);
	const both = {
		...all,
		id: 'query:both',
		protocol: { ...protocol, operation: 'query:both' },
		roots: [...artifact('all', page.schema).roots, ...artifact('secrets', page.schema).roots]
	};
	page.replica.retainOperation(both, {});
	page.render('all');
	page.render('secrets');
	await world.advance(SAVED);
	assert.equal(world.stored.length, 1);
	assert.doesNotMatch(world.profile.rawText(), /secrets/);
});

test('a row that the server deleted in this page does not come back from the copy', async () => {
	const world = await visited(['all', 'open']);
	world.online = true;
	const page = world.open();
	page.render('all');
	await world.settle();
	world.service.delete('ada', 'todos', '2');
	const answer = world.service.answer.bind(world.service);
	world.service.answer = (user, query) => {
		const said = answer(user, query);
		said.extensions.distributed.snapshot.records.push({
			path: ['todos', '1'],
			model: 'Todo',
			scopeToken: 'record:ada:todos:2',
			incarnation: '1',
			revision: '2',
			tombstone: true
		});
		return said;
	};
	await page.refresh('all');
	world.online = false;
	page.render('open');
	await world.settle();
	assert.deepEqual(page.shown('open').data.todos.map(({ id }) => id), ['1']);
});

test('a live stream that is refused (4401) deletes the copy', async () => {
	const world = await visited();
	const page = await reopened(world, []);
	page.render('all', { live: true });
	await world.settle();
	assert.equal(page.shown('all').complete, true);
	page.live.error(new GraphqlWsError('closed', false, 4401));
	await world.settle();
	assert.equal(page.state.reason, 'refused');
	assert.equal(page.shown('all').complete, false);
	assert.equal(world.stored.length, 0);
});
