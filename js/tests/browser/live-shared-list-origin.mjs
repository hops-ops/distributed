/**
 * A live list beside another, non-live query of it, against the real Rust origin of
 * `tests/e2e-ui` (SQLite, bearer tokens of an issuer in this process). The rows of a user
 * are filtered by owner, so the origin answers in `snapshot` mode. Skipped unless `ORIGIN`
 * and `GENERATED` are given; `offline-origin.mjs` says how to make both. The documents are
 * two queries of `todos(order_by: [{ status: asc }, { todo_id: asc }])`: `Todos` with
 * `@load @live` and the fields `todo_id status`, and `TodoTitles` with `@load` and the
 * fields `todo_id title`.
 *
 *   cd js && npm run build && ORIGIN=<path of e2e-ui> GENERATED=<path of $S/out> \
 *     node tests/browser/live-shared-list-origin.mjs
 */
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createSign, generateKeyPairSync } from 'node:crypto';
import { mkdtemp, rm } from 'node:fs/promises';
import { createServer } from 'node:http';
import { dirname, join } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { build } from 'esbuild';

const { ORIGIN, GENERATED } = process.env;
const here = (path) => fileURLToPath(new URL(path, import.meta.url));
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const until = async (what, holds, ms = 20_000) => {
	for (const end = Date.now() + ms; Date.now() < end; await wait(20)) if (await holds()) return;
	assert.fail(`not in ${ms} ms: ${what}`);
};
const listen = (server) =>
	new Promise((resolve) => server.listen(0, '127.0.0.1', () => resolve(server.address().port)));

/** Start the service, and give what opens a page of a user at it, with counts of what it sends. */
async function start(t) {
	const { privateKey, publicKey } = generateKeyPairSync('rsa', { modulusLength: 2048 });
	const key = { ...publicKey.export({ format: 'jwk' }), kid: 'one', alg: 'RS256', use: 'sig' };
	const keys = createServer((_, response) => response.end(JSON.stringify({ keys: [key] })));
	const issuer = `http://127.0.0.1:${await listen(keys)}`;
	const free = createServer();
	const port = await listen(free);
	await new Promise((resolve) => free.close(resolve));
	const scratch = await mkdtemp(join(dirname(GENERATED), 'live-list-'));
	const url = `http://127.0.0.1:${port}`;
	const origin = spawn(ORIGIN, {
		env: {
			PATH: process.env.PATH,
			BIND: `127.0.0.1:${port}`,
			DATABASE_URL: `sqlite:${join(scratch, 'e2e.db')}?mode=rwc`,
			PUBLIC_ORIGIN: url,
			UI_INTERNAL_ORIGIN: 'http://127.0.0.1:9',
			GATEWAY_DELIVERY: 'none',
			OIDC_ISSUER: issuer,
			OIDC_AUDIENCE: 'page',
			OIDC_JWKS_URI: `${issuer}/keys`
		},
		stdio: ['ignore', 'ignore', 'pipe']
	});
	const ended = new Promise((resolve) => origin.once('exit', resolve));
	const watches = [];
	const clients = [];
	t.after(async () => {
		for (const one of [...watches, ...clients]) one.destroy();
		origin.kill();
		await ended;
		keys.close();
		await rm(scratch, { recursive: true, force: true });
	});
	let log = '';
	origin.stderr.on('data', (text) => (log += text));
	await until('the origin listens', () => /listening on/.test(log), 60_000);

	const bundle = join(scratch, 'page.mjs');
	await build({
		stdin: {
			contents: `export * from 'generated'; export { createDistributedClient } from '${here('../../dist/client.js')}';`,
			resolveDir: here('.')
		},
		bundle: true, format: 'esm', platform: 'node', outfile: bundle, external: ['$lib/*'],
		alias: {
			generated: join(GENERATED, 'index.ts'),
			'@hops-ops/distributed/replica': here('../../dist/replica/index.js')
		}
	});
	const { Operation_Todos, Operation_TodoTitles, createCommands, createDistributedClient } =
		await import(bundle);

	const base64 = (value) => Buffer.from(JSON.stringify(value)).toString('base64url');
	const tokenOf = (sub) => {
		const now = Math.floor(Date.now() / 1000);
		const signed = `${base64({ alg: 'RS256', typ: 'JWT', kid: 'one' })}.${base64({
			iss: issuer, aud: 'page', sub, iat: now - 100, exp: now + 3600, groups: ['user']
		})}`;
		return `${signed}.${createSign('RSA-SHA256').update(signed).sign(privateKey, 'base64url')}`;
	};
	return (user) => {
		const sent = { requests: 0, streams: 0, modes: new Set(), differences: 0 };
		const accessToken = tokenOf(user);
		class Socket extends WebSocket {
			constructor(...given) {
				super(...given);
				this.addEventListener('message', ({ data }) => {
					const { type, payload } = JSON.parse(data);
					const { live, difference } = (type === 'next' && payload.extensions?.distributed) || {};
					if (live !== undefined) sent.modes.add(live.mode);
					if (difference !== undefined) sent.differences += 1;
				});
			}
			send(text) {
				if (JSON.parse(text).type === 'subscribe') sent.streams += 1;
				super.send(text);
			}
		}
		const client = createDistributedClient({
			url: `${url}/graphql`,
			session: { getAuth: () => ({ accessToken }) },
			fetch: (...given) => {
				sent.requests += 1;
				return fetch(...given);
			},
			webSocket: Socket,
			createCommands
		});
		clients.push(client);
		const show = (operation, live) => {
			const watch = client.replica.watch(operation, {}, { live });
			watch.subscribe(() => undefined);
			watches.push(watch);
			return watch;
		};
		return {
			sent,
			list: () => show(Operation_Todos, true),
			titles: () => show(Operation_TodoTitles, false),
			create: (title) => client.commands.todo.create({ title })
		};
	};
}

const count = (watch) => watch.get().data.todos?.length;
const state = (watch) => {
	const { status, live, complete, stale, fetching, data } = watch.get();
	return { status, live, complete, stale, fetching, rows: data.todos?.length };
};

test(
	'a live list shows each row that another page adds, beside a query of it that was shown later',
	{ skip: !ORIGIN || !GENERATED, timeout: 180_000 },
	async (t) => {
		const visit = await start(t);
		const page = visit('ada');
		const list = page.list();
		await until('the list is answered', () => count(list) === 0 && list.get().live === 'active');
		const other = visit('ada');
		const elsewhere = other.list();
		await until('the other page is answered', () => count(elsewhere) === 0);

		await other.create('one');
		await until('both show the first row', () => count(list) === 1 && count(elsewhere) === 1);
		const titles = page.titles();
		await until('the second query is answered', () => titles.get().status === 'ready');
		const before = { ...page.sent };
		for (const [at, title] of ['two', 'three', 'four'].entries()) {
			await other.create(title);
			await until(`the page that added ${title} shows it`, () => count(elsewhere) === at + 2);
			await wait(3_000);
			t.diagnostic(`after ${title}: list ${JSON.stringify(state(list))}, titles ${JSON.stringify(state(titles))}`);
		}
		t.diagnostic(`mode ${[...page.sent.modes]}, ${page.sent.differences} differences`);
		t.diagnostic(`requests ${page.sent.requests - before.requests}, streams ${page.sent.streams - before.streams}, for three rows`);
		assert.deepEqual([...page.sent.modes], ['snapshot']);
		assert.equal(count(list), 4);
		assert.equal(list.get().status, 'ready');
		assert.equal(count(titles), 4);
	}
);
