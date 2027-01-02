/**
 * The real Rust origin of `tests/e2e-ui` (SQLite, bearer tokens of an issuer in this
 * process), behind a proxy that can cut the connections to `/graphql` and lose its
 * answers, for the scripts that open `offline-origin-page.mjs` in a real browser.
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
 *     PLAYWRIGHT=<directory with node_modules/playwright-core> [BROWSER=webkit] [CLIENT=lazy] \
 *     node tests/browser/<script>.mjs
 *
 * The client has the code of its commands from the start, or, if it is `lazy` as the one
 * that is generated for SvelteKit, loads it with the first command.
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

const { ORIGIN, GENERATED, PLAYWRIGHT, BROWSER = 'chromium', CLIENT = 'eager' } = process.env;
const here = (path) => fileURLToPath(new URL(path, import.meta.url));
export const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
export const until = async (what, holds, ms = 20_000) => {
	for (const end = Date.now() + ms; Date.now() < end; await wait(50)) if (await holds()) return;
	assert.fail(`not in ${ms} ms: ${what}`);
};

/**
 * `cuts(request)`: there is no network for whoever sends it. `loses(request)`: the
 * origin answers it, and the answer does not arrive. `late()`: in how many ms the code
 * of the commands is there, if a page loads it. Assign others at any time.
 * Runs `script` and ends everything that was started, whatever becomes of it.
 */
export async function withOrigin(script) {
	const { outputFiles } = await build({
		entryPoints: [here('./offline-origin-page.mjs')],
		bundle: true, format: 'esm', splitting: true, platform: 'browser', write: false, external: ['$lib/*'],
		outdir: '/', entryNames: 'page', logOverride: { 'import-is-undefined': 'silent' },
		alias: {
			generated: GENERATED,
			'the-commands': join(GENERATED, CLIENT === 'lazy' ? 'lazy-commands.ts' : 'commands.ts'),
			'@hops-ops/distributed/replica/lazy': here('../../dist/replica/lazy.js'),
			'@hops-ops/distributed/replica': here('../../dist/replica/index.js')
		}
	});
	const scripts = new Map(outputFiles.map(({ path, text }) => [path, text]));

	// The issuer.
	const { privateKey, publicKey } = generateKeyPairSync('rsa', { modulusLength: 2048 });
	const base64 = (value) => Buffer.from(JSON.stringify(value)).toString('base64url');
	const tokenOf = (sub, seconds = 3600, org_id = undefined) => {
		const now = Math.floor(Date.now() / 1000);
		const signed = `${base64({ alg: 'RS256', typ: 'JWT', kid: 'one' })}.${base64({
			iss: issuer, aud: 'offline', sub, iat: now - 100, exp: now + seconds, groups: ['user'], org_id
		})}`;
		return `${signed}.${createSign('RSA-SHA256').update(signed).sign(privateKey, 'base64url')}`;
	};

	// The proxy: the page, the issuer's keys, and `/graphql` of the origin.
	let port;
	const counts = { posts: 0, sockets: 0, statuses: [] };
	const sockets = new Map();
	const world = { tokenOf, counts, sockets, cuts: () => false, loses: () => false, late: () => 0 };
	const proxy = createServer((request, response) => {
		if (request.url === '/keys') {
			return response.end(JSON.stringify({ keys: [{ ...publicKey.export({ format: 'jwk' }), kid: 'one', alg: 'RS256', use: 'sig' }] }));
		}
		if (request.url !== '/graphql') {
			const script = scripts.get(request.url);
			response.setHeader('content-type', script ? 'text/javascript' : 'text/html');
			const ends = () => response.end(script ?? '<script type="module" src="/page.js"></script>');
			return void (request.url.startsWith('/commands-') ? setTimeout(ends, world.late()) : ends());
		}
		if (world.cuts(request)) return request.socket.destroy();
		counts.posts += 1;
		request.pipe(forward({ port, host: '127.0.0.1', path: '/graphql', method: request.method, headers: request.headers }, (answer) => {
			if (world.loses(request)) return answer.resume().on('end', () => request.socket.destroy());
			counts.statuses.push(answer.statusCode);
			response.writeHead(answer.statusCode, answer.headers);
			answer.pipe(response);
		}).on('error', () => response.destroy()));
	});
	proxy.on('upgrade', (request, socket, head) => {
		if (world.cuts(request)) return socket.destroy();
		counts.sockets += 1;
		const origin = connect(port, '127.0.0.1', () => {
			origin.write(`${request.method} ${request.url} HTTP/1.1\r\n${request.rawHeaders.reduce((all, value, at) => all + value + (at % 2 ? '\r\n' : ': '), '')}\r\n`);
			origin.write(head);
			origin.pipe(socket).pipe(origin);
		});
		for (const one of [origin, socket]) one.on('error', () => undefined).on('close', () => (origin.destroy(), socket.destroy(), sockets.delete(socket)));
		sockets.set(socket, request);
	});
	await new Promise((resolve) => proxy.listen(0, '127.0.0.1', resolve));
	world.url = `http://127.0.0.1:${proxy.address().port}`;
	const issuer = `${world.url}/issuer`;
	/** Ends the sockets of everyone for whom there is no network now. */
	world.drop = () => {
		for (const [socket, request] of sockets) if (world.cuts(request)) socket.destroy();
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
			PUBLIC_ORIGIN: world.url, UI_INTERNAL_ORIGIN: 'http://127.0.0.1:9', GATEWAY_DELIVERY: process.env.GATEWAY_DELIVERY ?? 'none',
			OIDC_ISSUER: issuer, OIDC_AUDIENCE: 'offline', OIDC_JWKS_URI: `${world.url}/keys`
		},
		stdio: ['ignore', 'ignore', 'pipe']
	});
	let log = '';
	origin.stderr.on('data', (text) => (log += text));

	try {
		world.browser = await createRequire(`${PLAYWRIGHT}/package.json`)('playwright-core')[BROWSER].launch();
		console.log(BROWSER, world.browser.version(), CLIENT);
		await until('the origin listens', () => /listening on/.test(log), 60_000);
		await script(world);
	} catch (error) {
		console.error(log.slice(-3000));
		throw error;
	} finally {
		await world.browser?.close();
		origin.kill();
		proxy.closeAllConnections();
		proxy.close();
		await rm(scratch, { recursive: true, force: true });
	}
}
