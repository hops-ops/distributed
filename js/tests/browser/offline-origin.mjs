/**
 * The offline store in a real browser against the real Rust origin of
 * `tests/e2e-ui` (SQLite, bearer tokens of an issuer in this process), behind a
 * proxy that can cut every connection to `/graphql`. Fails if a rule does not hold.
 *
 * From the root of the repository, with `S=target/offline-origin`, and in `$S/docs`
 * the queries `Todos` and `ChatMessages` of `tests/e2e-ui/ui/src/routes`, one a file,
 * both with `@load @live` and without `@window`:
 *
 *   cargo build -p distributed_cli
 *   cargo build --manifest-path tests/e2e-ui/Cargo.toml -p e2e-runner
 *   target/debug/distributed client-manifest --manifest-path tests/e2e-ui/Cargo.toml \
 *     --package e2e-service --distributed-path . > $S/manifest.json
 *   target/debug/distributed client --manifest $S/manifest.json --surface e2e-ui \
 *     --eligible-role admin --eligible-role user --schema-role user \
 *     --documents "$S/docs/*.graphql" --out $S/out
 *   cd js && npm run build && ORIGIN=<path of e2e-ui> GENERATED=<path of $S/out> \
 *     PLAYWRIGHT=<directory with node_modules/playwright-core> \
 *     node tests/browser/offline-origin.mjs
 */
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createSign, generateKeyPairSync } from 'node:crypto';
import { mkdtemp, rm } from 'node:fs/promises';
import { createServer, request as forward } from 'node:http';
import { createRequire } from 'node:module';
import { connect } from 'node:net';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { build } from 'esbuild';

const { ORIGIN, GENERATED, PLAYWRIGHT, BROWSER = 'chromium' } = process.env;
const here = (path) => fileURLToPath(new URL(path, import.meta.url));
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const until = async (what, holds, ms = 20_000) => {
	for (const end = Date.now() + ms; Date.now() < end; await wait(50)) if (await holds()) return;
	assert.fail(`not in ${ms} ms: ${what}`);
};

const { outputFiles } = await build({
	entryPoints: [here('./offline-origin-page.mjs')],
	bundle: true, format: 'iife', platform: 'browser', write: false, external: ['$lib/*'],
	alias: {
		generated: join(GENERATED, 'index.ts'),
		'@hops-ops/distributed/replica': here('../../dist/replica/index.js')
	}
});

// The issuer.
const { privateKey, publicKey } = generateKeyPairSync('rsa', { modulusLength: 2048 });
const base64 = (value) => Buffer.from(JSON.stringify(value)).toString('base64url');
let issuer;
const tokenOf = (sub, seconds = 3600) => {
	const now = Math.floor(Date.now() / 1000);
	const signed = `${base64({ alg: 'RS256', typ: 'JWT', kid: 'one' })}.${base64({
		iss: issuer, aud: 'offline', sub, iat: now - 100, exp: now + seconds, groups: ['user']
	})}`;
	return `${signed}.${createSign('RSA-SHA256').update(signed).sign(privateKey, 'base64url')}`;
};

// The proxy: the page, the issuer's keys, and `/graphql` of the origin unless it is cut.
let cut = false;
let port;
const counts = { posts: 0, sockets: 0, statuses: [], frames: 0, deltas: 0 };
const sockets = new Set();
const proxy = createServer((request, response) => {
	if (request.url === '/keys') {
		return response.end(JSON.stringify({ keys: [{ ...publicKey.export({ format: 'jwk' }), kid: 'one', alg: 'RS256', use: 'sig' }] }));
	}
	if (request.url !== '/graphql') {
		const script = request.url === '/page.js';
		response.setHeader('content-type', script ? 'text/javascript' : 'text/html');
		return response.end(script ? outputFiles[0].text : '<script src="/page.js"></script>');
	}
	if (cut) return request.socket.destroy();
	counts.posts += 1;
	request.pipe(forward({ port, host: '127.0.0.1', path: '/graphql', method: request.method, headers: request.headers }, (answer) => {
		counts.statuses.push(answer.statusCode);
		response.writeHead(answer.statusCode, answer.headers);
		answer.pipe(response);
	}).on('error', () => response.destroy()));
});
proxy.on('upgrade', (request, socket, head) => {
	if (cut) return socket.destroy();
	counts.sockets += 1;
	const origin = connect(port, '127.0.0.1', () => {
		origin.write(`${request.method} ${request.url} HTTP/1.1\r\n${request.rawHeaders.reduce((all, value, at) => all + value + (at % 2 ? '\r\n' : ': '), '')}\r\n`);
		origin.write(head);
		origin.pipe(socket).pipe(origin);
	});
	for (const one of [origin, socket]) one.on('error', () => undefined).on('close', () => (origin.destroy(), socket.destroy(), sockets.delete(socket)));
	sockets.add(socket);
});
await new Promise((resolve) => proxy.listen(0, '127.0.0.1', resolve));
const url = `http://127.0.0.1:${proxy.address().port}`;
issuer = `${url}/issuer`;
const network = (there) => {
	cut = !there;
	if (cut) for (const socket of sockets) socket.destroy();
};

// The origin.
const free = createServer();
await new Promise((resolve) => free.listen(0, '127.0.0.1', resolve));
({ port } = free.address());
await new Promise((resolve) => free.close(resolve));
const scratch = await mkdtemp(join(dirname(GENERATED), 'database-'));
const origin = spawn(ORIGIN, {
	env: {
		PATH: process.env.PATH, BIND: `127.0.0.1:${port}`, DATABASE_URL: `sqlite:${join(scratch, 'e2e.db')}?mode=rwc`,
		PUBLIC_ORIGIN: url, UI_INTERNAL_ORIGIN: 'http://127.0.0.1:9', GATEWAY_DELIVERY: process.env.GATEWAY_DELIVERY ?? 'none',
		OIDC_ISSUER: issuer, OIDC_AUDIENCE: 'offline', OIDC_JWKS_URI: `${url}/keys`
	},
	stdio: ['ignore', 'ignore', 'pipe']
});
let log = '';
origin.stderr.on('data', (text) => (log += text));

const browser = await createRequire(`${PLAYWRIGHT}/package.json`)('playwright-core')[BROWSER].launch();
console.log(BROWSER, browser.version());
try {
	await until('the origin listens', () => /listening on/.test(log), 60_000);
	const context = await browser.newContext();
	const visit = async (options) => {
		const page = await context.newPage();
		page.on('websocket', (socket) => socket.on('framereceived', ({ payload }) => {
			const { type, payload: frame } = JSON.parse(String(payload));
			if (type !== 'next') return;
			counts.frames += 1;
			if (!/"mode":"snapshot"/.test(JSON.stringify(frame))) counts.deltas += 1;
		}));
		await page.goto(url);
		await page.evaluate((given) => start(given), options);
		return page;
	};
	const shows = (page, text) => until(`the page shows ${text}`, async () => (await page.evaluate(() => shown())).includes(text));
	/** Commands need a session that the server has named. */
	const run = async (page, name, input) => {
		await until('the server names the user', async () => (await page.evaluate(() => state())).user !== undefined);
		await page.evaluate(([[model, verb], given]) => client.commands[model][verb](given), [name.split('.'), input]);
	};
	const disk = async (page) => JSON.stringify(await page.evaluate(() => disk()));

	const ada = await visit({ user: 'ada', token: tokenOf('ada') });
	await run(ada, 'todo.create', { title: 'ada private one' });
	await shows(ada, 'ada private one');
	await run(ada, 'chat.post', { room_id: 'lobby', body: 'ada says one' });
	await shows(ada, 'ada says one');
	for (const at of [2, 3]) await run(ada, 'todo.create', { title: `ada private ${at}` });
	await shows(ada, 'ada private 3');
	await until('the rows are on the disk', async () => /ada private 3/.test(await disk(ada)));
	console.log('ada, with a network:', await ada.evaluate(() => state()), counts);

	network(false);
	const away = await visit({ user: 'ada', token: tokenOf('ada') });
	await shows(away, 'ada private 3');
	assert.equal((await away.evaluate(() => state())).unconfirmed, true);
	const other = await visit({ user: 'bob', token: tokenOf('bob') });
	await wait(1500);
	assert.equal(await other.evaluate(() => shown()), '[{},{}]');
	assert.doesNotMatch(await other.evaluate(() => seen.join()), /private/);
	console.log('without one: ada sees her copy, bob nothing');

	network(true);
	await until("bob is answered, and ada's copy is gone", async () => !/private/.test(await disk(other)));
	await until('the page that was away is confirmed', async () => !(await away.evaluate(() => state())).unconfirmed);
	assert.doesNotMatch(await other.evaluate(() => seen.join()), /ada private/);
	console.log('with one again:', await away.evaluate(() => state()), await other.evaluate(() => state()));
	// Tabs of two users side by side do not take the copy from one another for ever.
	// A stream that lost its socket waits the longer the longer there was no network.
	await until('every page has its socket again', () => sockets.size === 3, 60_000);
	await wait(3000);
	const calm = { ...counts };
	await wait(10_000);
	assert.deepEqual([counts.posts, counts.sockets], [calm.posts, calm.sockets]);
	for (const page of [ada, away, other]) await page.close();
	const plain = await visit({ token: tokenOf('ada') });
	await shows(plain, 'ada private 3');
	await wait(3000);
	console.log('10 s with tabs of two users: no request, no socket; a page without a store:',
		counts.posts - calm.posts, 'requests,', counts.sockets - calm.sockets, 'sockets');
	await plain.close();

	// The token of a page is refused, and it is renewed for as long as a person takes to sign in.
	const again = await visit({ user: 'ada', token: tokenOf('ada') });
	await until('her rows are stored again', async () => /ada private 3/.test(await disk(again)));
	await again.close();
	network(false);
	const refused = await visit({ user: 'ada', token: tokenOf('ada', -4000), renews: true });
	await shows(refused, 'ada private 3');
	network(true);
	counts.statuses.length = 0;
	await refused.evaluate(() => void refresh());
	await until('the origin refuses the token', () => counts.statuses.includes(401));
	await wait(200);
	assert.doesNotMatch(await refused.evaluate(() => shown()), /ada private/, 'a refusal is an answer');
	await wait(5000);
	assert.doesNotMatch(await refused.evaluate(() => shown()), /ada private/, 'also while the token is renewed');
	console.log('after a 401, while the token is renewed:', await refused.evaluate(() => state()));
	await refused.evaluate((token) => ((window.token = token), window.renewed?.()), tokenOf('ada'));
	await until('the page is confirmed', async () => !(await refused.evaluate(() => state())).unconfirmed);

	// Sign-out, with a second tab open, and what is on the disk then.
	const second = await visit({ user: 'ada', token: tokenOf('ada') });
	await shows(second, 'ada private 3');
	await until('her rows are stored', async () => /ada private 3/.test(await disk(second)));
	await refused.evaluate(() => offline.signOut());
	await wait(1500);
	const left = await disk(refused);
	assert.doesNotMatch(left, /ada/);
	console.log('after signOut():', left, await second.evaluate(() => state()));
	await second.close();
	await refused.close();
	const bob = await visit({ user: 'bob', token: tokenOf('bob') });
	await run(bob, 'todo.create', { title: 'bob private one' });
	await until("bob's rows are stored", async () => /bob private one/.test(await disk(bob)));
	assert.doesNotMatch(await disk(bob), /ada private/);
	assert.doesNotMatch(await bob.evaluate(() => seen.join()), /ada private/);
	network(false);
	const late = await visit({ user: 'ada', token: tokenOf('ada') });
	await wait(1500);
	assert.equal(await late.evaluate(() => shown()), '[{},{}]');
	console.log('then bob:', await bob.evaluate(() => state()), 'and ada without a network sees nothing', counts);
} catch (error) {
	console.error(log.slice(-3000));
	throw error;
} finally {
	await browser.close();
	origin.kill();
	proxy.closeAllConnections();
	proxy.close();
	await rm(scratch, { recursive: true, force: true });
}
