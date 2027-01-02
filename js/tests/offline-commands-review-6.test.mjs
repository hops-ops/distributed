/**
 * The sixth, narrow review of the offline command queue (pull request 666, at 146c5dc3a).
 * Each test is named for what it proves, and says since when it fails.
 *
 * While a new version is rolled out, two servers answer one page, and they do not agree on
 * the scope of its session. They do not for any session as this very change is rolled out:
 * a scope now covers the organization and the e-mail, also of a session that has none. Each
 * answer of the other scope then clears the page, which asks for all that is on screen at
 * once, and without a pause.
 */
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import test from 'node:test';
import { macrotask } from './fixtures/fake-browser.mjs';
import { clientPage } from './fixtures/offline-client.mjs';
import { CommandWorld, commandPage } from './fixtures/offline-commands.mjs';
import { SAVED, World, artifact } from './fixtures/offline-world.mjs';

const skip = process.env.OFFLINE_REVIEW !== '1';
/** An answer takes at least two turns, so a page that asks without a pause asks 100 times or more. */
const TURNS = 600;
const turns = async (count) => {
	for (let turn = 0; turn < count; turn += 1) await macrotask();
};

/**
 * A page without a store before an old and a new server. `route` names the one that answers
 * a request. It ends with its test, or it would go on asking during the next one.
 */
function rollout(t, route) {
	const world = new CommandWorld();
	const { service } = world;
	const { scope, command } = service;
	let old = false;
	// As the service has it: the old one names no tenant, and it takes a command for any scope.
	service.scope = (user) => {
		const now = scope.call(service, user);
		if (!old) return { ...now, tenant: 'v1.tenant.north' };
		const digest = createHash('sha256').update(now.cacheScope).digest('base64url');
		return { ...now, cacheScope: `v1.cache-scope.${digest}` };
	};
	service.command = (user, name, variables, operation, expected) =>
		command.call(service, user, name, variables, operation, old ? undefined : expected);
	world.answers = () => {
		old = route() === 'old';
		// A socket is with the new one.
		void Promise.resolve().then(() => (old = false));
		return undefined;
	};
	const page = commandPage(world, { offline: false });
	t.after(() => page.kill());
	return page;
}
const inTurn = () => {
	let asked = 0;
	return () => ((asked += 1) % 2 === 1 ? 'old' : 'new');
};

test(
	'a page with one query asks for it a few times, and not for ever, once it asks again and the two servers answer in turn',
	{ skip: skip && 'K1, new with #670 (020589674): it holds at 6e0460ef2' },
	async (t) => {
		const page = rollout(t, inTurn());
		page.render('tasks');
		await turns(40);
		const before = page.requests.length;
		void page.refresh('tasks');
		await turns(TURNS);
		assert.ok(page.requests.length - before <= 10, `${page.requests.length - before} requests`);
	}
);

test(
	'a page with one query and a command asks a few times, and not for ever, while the two servers answer in turn',
	{ skip: skip && 'K2, new with this pull request: it holds at 6e0460ef2 and at 020589674' },
	async (t) => {
		const page = rollout(t, inTurn());
		page.render('tasks');
		await turns(40);
		const before = page.requests.length;
		page.issue('todo.rename', { id: '1', title: 'mine' });
		await turns(TURNS);
		assert.ok(page.requests.length - before <= 10, `${page.requests.length - before} requests`);
	}
);

test(
	'a page with two queries asks a few times, and not for ever, while the two servers answer in turn',
	{ skip: skip && 'K3, already so at 6e0460ef2' },
	async (t) => {
		const page = rollout(t, inTurn());
		page.render('tasks');
		page.render('secrets');
		await turns(TURNS);
		assert.ok(page.requests.length <= 20, `${page.requests.length} requests`);
	}
);

test(
	'a page with a live query and another one asks a few times, and not for ever, while its requests get to the old server and its sockets to the new one',
	{ skip: skip && 'K4, already so at 6e0460ef2' },
	async (t) => {
		const page = rollout(t, () => 'old');
		page.render('tasks', { live: true });
		page.render('secrets');
		await turns(TURNS);
		assert.ok(
			page.requests.length + page.sockets.length <= 20,
			`${page.requests.length} requests and ${page.sockets.length} sockets`
		);
	}
);

/*
 * K5. No two servers any more: the new one has taken the place of the old one. A service that
 * is built with the gateway reads the scope that a page names with each request
 * (`gatewayFreshness`), and refuses another one without saying which it is now
 * (`GraphqlEngine::prepare_read`, `DeliveryError::ScopeChanged`). The page keeps its old
 * scope and names it again. Every page that is open as such a change is rolled out has this
 * until it is loaded again, or issues a command, which this pull request has take the scope
 * from its answer; a live query ends with `live: 'off'`.
 */
test(
	'a page is answered again after its session has got another scope, if the service reads what the page names with a request',
	{ skip: skip && 'K5, already so at 6e0460ef2' },
	async () => {
		const world = new World();
		const { service } = world;
		const { page } = clientPage(world, {
			answer: (query, { extensions }) => {
				const scope = extensions?.gatewayFreshness?.cacheScope;
				if (scope === undefined || scope === service.scope(world.session).cacheScope) return undefined;
				return Response.json({
					data: null,
					errors: [{ message: 'ScopeChanged', extensions: { code: 'FRESHNESS_SCOPE_CHANGED' } }]
				});
			}
		});
		const tasks = artifact('tasks', page.schema);
		const protocol = { ...tasks.protocol, protocolHash: `sha256:${'5'.repeat(64)}` };
		const watch = page.replica.watch({ ...tasks, protocol }, {}, { live: false });
		await world.advance(SAVED);
		assert.deepEqual([watch.get().complete, watch.get().errors], [true, []]);

		const { scope } = service;
		service.scope = (user) => ({
			...scope.call(service, user),
			cacheScope: `v1.cache-scope.${createHash('sha256').update(`new ${user}`).digest('base64url')}`
		});
		for (let asked = 0; asked < 3; asked += 1) {
			await watch.refresh().catch(() => undefined);
			await world.advance(SAVED);
		}
		assert.deepEqual([watch.get().complete, watch.get().errors], [true, []]);
	}
);
