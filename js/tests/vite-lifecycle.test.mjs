import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import { mkdtemp, mkdir, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';

import { distributedSvelteKit } from '../dist/sveltekit/public-vite.js';

const hash = (byte) => `sha256:${byte.repeat(64)}`;

/** The public plugin as `distributed dev` runs it: the CLI's UI environment. */
async function lifecyclePlugin(t, projectRoot, lifecycleRoot) {
	const names = [
		'DISTRIBUTED_LIFECYCLE_OWNS_CLIENT_COMPILE',
		'DISTRIBUTED_LIFECYCLE_CLI_EXECUTABLE',
		'DISTRIBUTED_LIFECYCLE_PROJECT_ROOT',
		'DISTRIBUTED_LIFECYCLE_DIR'
	];
	const previous = names.map((name) => process.env[name]);
	t.after(() => {
		names.forEach((name, index) => {
			if (previous[index] === undefined) delete process.env[name];
			else process.env[name] = previous[index];
		});
	});
	process.env.DISTRIBUTED_LIFECYCLE_OWNS_CLIENT_COMPILE = '1';
	process.env.DISTRIBUTED_LIFECYCLE_CLI_EXECUTABLE = process.execPath;
	process.env.DISTRIBUTED_LIFECYCLE_PROJECT_ROOT = projectRoot;
	process.env.DISTRIBUTED_LIFECYCLE_DIR = lifecycleRoot;
	const plugin = distributedSvelteKit({
		cwd: projectRoot,
		clients: [
			{
				module: '$distributed',
				manifest: 'distributed-client.json',
				surface: 'app',
				documents: ['src/routes/**/*.graphql'],
				out: 'src/generated'
			}
		]
	});
	await plugin.configResolved({ root: projectRoot, command: 'serve' });
	t.after(() => plugin.closeBundle());
	return plugin;
}

function server(overrides = {}) {
	return {
		watcher: { add() {} },
		ws: { send() {} },
		moduleGraph: { getModuleById() {}, invalidateModule() {} },
		...overrides
	};
}

function invoke(handler, method, headers = {}, body = '') {
	return new Promise((resolve, reject) => {
		const request = new EventEmitter();
		request.method = method;
		request.headers = headers;
		const response = {
			statusCode: 200,
			headers: {},
			setHeader(name, value) {
				this.headers[name] = value;
			},
			end(value = '') {
				resolve({ status: this.statusCode, headers: this.headers, body: String(value) });
			}
		};
		try {
			handler(request, response);
			queueMicrotask(() => {
				if (body) request.emit('data', Buffer.from(body));
				request.emit('end');
			});
		} catch (error) {
			reject(error);
		}
	});
}

test('Vite lifecycle side channel registers browsers and writes bounded acknowledgements', async (t) => {
	const root = await mkdtemp(join(tmpdir(), 'distributed-vite-lifecycle-'));
	t.after(() => rm(root, { recursive: true, force: true }));
	const transitionId = hash('c');
	await writeFile(
		join(root, 'dev.json'),
		JSON.stringify({
			schemaVersion: 1,
			phase: 'preparing',
			active: {
				generationId: hash('a'),
				releaseId: hash('b'),
				topologyId: hash('e'),
				compatibilityId: hash('b')
			},
			pending: {
				generationId: transitionId,
				releaseId: hash('d'),
				topologyId: hash('e'),
				compatibilityId: hash('d')
			},
			transitionId,
			deadlineUnixMs: Date.now() + 3_000
		})
	);
	const plugin = await lifecyclePlugin(t, root, root);
	// Every registered path prefixes the lifecycle path; run them in order as
	// Connect does.
	const stack = [];
	plugin.configureServer(server({
		middlewares: {
			use(path, candidate) {
				stack.push([path, candidate]);
			}
		}
	}));
	assert.deepEqual(stack.map(([path]) => path), ['/', '/__distributed/lifecycle']);
	const handler = (request, response) => {
		const run = (index) => stack[index][1](request, response, () => run(index + 1));
		run(0);
	};
	assert.deepEqual(plugin.transformIndexHtml(), [
		{
			tag: 'meta',
			attrs: { name: 'distributed-generation', content: hash('a') },
			injectTo: 'head-prepend'
		}
	]);
	const participantId = 'browser_participant_1234';
	const state = await invoke(handler, 'GET', {
		'x-distributed-participant': participantId
	});
	assert.equal(state.status, 200);
	assert.equal(JSON.parse(state.body).transitionId, transitionId);
	assert.equal(
		JSON.parse(
			await readFile(
				join(root, 'dev-control', 'participants', `${participantId}.json`),
				'utf8'
			)
		).seenAtUnixMs > 0,
		true
	);

	const acknowledged = await invoke(
		handler,
		'POST',
		{
			'content-type': 'application/json',
			host: 'localhost:5180',
			origin: 'http://localhost:5180'
		},
		JSON.stringify({ transitionId, participantId, ok: true })
	);
	assert.equal(acknowledged.status, 204);
	assert.deepEqual(
		JSON.parse(
			await readFile(
				join(root, 'dev-control', 'acks', transitionId, `${participantId}.json`),
				'utf8'
			)
		),
		{ ok: true }
	);
	const invalid = await invoke(
		handler,
		'POST',
		{
			'content-type': 'application/json',
			host: 'localhost:5180',
			origin: 'http://localhost:5180'
		},
		JSON.stringify({ transitionId: '../../escape', participantId, ok: true })
	);
	assert.equal(invalid.status, 400);
	const crossSite = await invoke(
		handler,
		'POST',
		{
			'content-type': 'application/json',
			host: 'localhost:5180',
			origin: 'http://attacker.example'
		},
		JSON.stringify({ transitionId, participantId, ok: false })
	);
	assert.equal(crossSite.status, 403);
	// Through the public gateway Host names this backend and the public
	// authority arrives as x-forwarded-host.
	const proxied = await invoke(
		handler,
		'POST',
		{
			'content-type': 'application/json',
			host: '127.0.0.1:5180',
			'x-forwarded-host': 'localhost:8791',
			origin: 'http://localhost:8791'
		},
		JSON.stringify({ transitionId, participantId, ok: true })
	);
	assert.equal(proxied.status, 204);
	const listed = await invoke(
		handler,
		'POST',
		{
			'content-type': 'application/json',
			host: '127.0.0.1:5180',
			'x-forwarded-host': 'localhost:8791, attacker.example',
			origin: 'http://localhost:8791'
		},
		JSON.stringify({ transitionId, participantId, ok: true })
	);
	assert.equal(listed.status, 403);
});

test('lifecycle suppresses linked framework HMR until generation activation', async (t) => {
	const root = await mkdtemp(join(tmpdir(), 'distributed-vite-framework-'));
	t.after(() => rm(root, { recursive: true, force: true }));
	const dist = join(root, 'node_modules/@hops-ops/distributed/dist');
	await mkdir(dist, { recursive: true });
	await mkdir(join(dist, 'sveltekit'), { recursive: true });
	await writeFile(join(dist, 'sveltekit/lifecycle.js'), 'export {};\n');
	const module = {};
	const invalidated = [];
	const plugin = await lifecyclePlugin(t, root, join(root, '.distributed'));
	assert.deepEqual(
		await plugin.handleHotUpdate({
			file: join(dist, 'sveltekit/lifecycle.js'),
			modules: [module],
			server: server({
				moduleGraph: {
					getModuleById() {},
					invalidateModule(candidate) {
						invalidated.push(candidate);
					}
				}
			})
		}),
		[]
	);
	assert.deepEqual(invalidated, [module]);
	assert.equal(
		await plugin.handleHotUpdate({ file: join(root, 'src/app.ts'), server: server() }),
		undefined
	);
});
