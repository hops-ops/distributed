/**
 * The Vite plugin's `games` option: `game-manifest` → `game-client` →
 * `game-wasm` on start, on Rust changes and on build, a `--check` mode for
 * CI, and games-only apps outside the application lifecycle. A fake
 * `distributed` executable records argv and writes deterministic outputs.
 */
import assert from 'node:assert/strict';
import { existsSync } from 'node:fs';
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';

import { Worker } from 'node:worker_threads';

import {
	checkDistributedGames,
	distributedSvelteKit,
	generateDistributedGames
} from '../dist/sveltekit/public-vite.js';
import * as gameVite from '../dist/game/vite.js';

const FAKE = String.raw`
import { appendFileSync, mkdirSync, readFileSync, writeFileSync, existsSync } from 'node:fs';
import { join } from 'node:path';
const args = process.argv.slice(2);
appendFileSync(process.env.FAKE_LOG, JSON.stringify(args) + '\n');
const opt = (name) => args[args.indexOf(name) + 1];
const [command] = args;
if (command === 'game-manifest') {
	const surface = readFileSync(join(process.env.FAKE_RUST, 'src', 'lib.rs'), 'utf8');
	process.stdout.write(JSON.stringify({ name: 'pit', schemaVersion: 3, ...(surface.includes('predict') ? { predict: { export: 'pit_step' } } : {}), source: surface }));
} else if (command === 'game-client') {
	const surface = JSON.parse(readFileSync(opt('--manifest'), 'utf8'));
	const out = opt('--out');
	const text = '// generated (' + opt('--import-extension') + ')\nexport const SOURCE = ' + JSON.stringify(surface.source) + ';\n';
	if (args.includes('--check')) {
		const current = existsSync(join(out, 'index.ts')) ? readFileSync(join(out, 'index.ts'), 'utf8') : '';
		if (current !== text) { process.stderr.write('drift in ' + out); process.exit(1); }
	} else {
		mkdirSync(out, { recursive: true });
		writeFileSync(join(out, 'index.ts'), text);
	}
} else if (command === 'game-wasm') {
	const out = opt('--out');
	const asset = join(process.env.FAKE_RUST, 'sky.json');
	mkdirSync(join(out, 'wasm'), { recursive: true });
	writeFileSync(join(out, 'wasm', 'pit.wasm'), Buffer.concat([
		readFileSync(join(opt('--manifest-path'), '..', 'src', 'lib.rs')), readFileSync(asset)
	]));
	// Compiler metadata changes every run, independently of the browser bytes.
	writeFileSync(join(out, 'wasm', 'pit.stamp.json'), JSON.stringify({
		path: opt('--manifest'), incremental: process.env.CARGO_PROFILE_RELEASE_INCREMENTAL,
		assets: { [asset]: 'digest' }
	}));
} else {
	process.exit(2);
}
`;

async function fixture() {
	const root = await mkdtemp(join(tmpdir(), 'distributed-game-vite-'));
	const app = join(root, 'app');
	const rust = join(root, 'game');
	await mkdir(join(rust, 'src'), { recursive: true });
	await mkdir(join(app, 'src'), { recursive: true });
	await writeFile(join(rust, 'Cargo.toml'), '[package]\nname = "game"\n');
	await writeFile(join(rust, 'src', 'lib.rs'), '// zone v1 with predict\n');
	await writeFile(join(rust, 'sky.json'), '{}');
	const fake = join(root, 'fake-distributed.mjs');
	await writeFile(fake, FAKE);
	const log = join(root, 'argv.log');
	await writeFile(log, '');
	process.env.FAKE_LOG = log;
	process.env.FAKE_RUST = rust;
	const options = (game = {}) => ({
		cwd: app,
		command: process.execPath,
		commandArgs: [fake],
		games: [
			{
				manifest: {
					args: ['game-manifest', '--manifest-path', join(rust, 'Cargo.toml'), '--entrypoint', 'game::pit::game_surface']
				},
				out: 'src/lib/generated/pit',
				...game
			}
		]
	});
	const calls = async () =>
		(await readFile(log, 'utf8')).trim().split('\n').filter(Boolean).map((line) => JSON.parse(line));
	return { root, app, rust, options, calls, out: join(app, 'src/lib/generated/pit') };
}

test('generateDistributedGames runs game-manifest → game-client → game-wasm, then is a no-op', async () => {
	const f = await fixture();
	try {
		assert.equal(await generateDistributedGames(f.options()), true);
		const argv = await f.calls();
		assert.deepEqual(argv.map((a) => a[0]), ['game-manifest', 'game-client', 'game-wasm']);
		assert.deepEqual(argv[1].slice(3), ['--out', f.out, '--import-extension', 'ts']);
		assert.equal(argv[2][argv[2].indexOf('--manifest-path') + 1], join(f.rust, 'Cargo.toml'));
		const stamp = JSON.parse(await readFile(join(f.out, 'wasm', 'pit.stamp.json')));
		assert.equal(stamp.incremental, process.env.CARGO_PROFILE_RELEASE_INCREMENTAL);
		assert.match(await readFile(join(f.out, 'index.ts'), 'utf8'), /zone v1/);
		assert.ok(existsSync(join(f.out, 'wasm', 'pit.wasm')));
		assert.equal(await generateDistributedGames(f.options()), false, 'unchanged outputs');

		// CI check: current → ok; drift → fails without writing; never builds WASM.
		await checkDistributedGames(f.options());
		await writeFile(join(f.rust, 'src', 'lib.rs'), '// zone v2 with predict\n');
		await assert.rejects(checkDistributedGames(f.options()), /drift/);
		assert.match(await readFile(join(f.out, 'index.ts'), 'utf8'), /zone v1/);
		assert.ok(!(await f.calls()).slice(6).some((a) => a[0] === 'game-wasm'));
	} finally {
		await rm(f.root, { recursive: true, force: true });
	}
});

test('wasm: auto skips surfaces without a step, false never compiles', async () => {
	const f = await fixture();
	try {
		await writeFile(join(f.rust, 'src', 'lib.rs'), '// zone without a step\n');
		await generateDistributedGames(f.options());
		assert.deepEqual((await f.calls()).map((a) => a[0]), ['game-manifest', 'game-client']);
		await writeFile(join(f.rust, 'src', 'lib.rs'), '// zone with predict\n');
		await generateDistributedGames(f.options({ wasm: false, importExtension: 'js' }));
		const argv = await f.calls();
		assert.deepEqual(argv.slice(2).map((a) => a[0]), ['game-manifest', 'game-client']);
		assert.equal(argv[3].at(-1), 'js');
	} finally {
		await rm(f.root, { recursive: true, force: true });
	}
});

test('invalid game configuration fails before running anything', async () => {
	const f = await fixture();
	try {
		await assert.rejects(
			generateDistributedGames({ ...f.options(), games: [{ manifest: { args: ['client-manifest'] }, out: 'x' }] }),
			/must begin with game-manifest/
		);
		await assert.rejects(
			generateDistributedGames({ ...f.options(), games: [{ manifest: 'surface.json', out: '../outside' }] }),
			/must stay within project root/
		);
		await assert.rejects(
			generateDistributedGames({
				...f.options(),
				games: [
					{ manifest: 'a.json', out: 'src/gen' },
					{ manifest: 'b.json', out: 'src/gen/b' }
				]
			}),
			/must not overlap/
		);
		await assert.rejects(
			generateDistributedGames({ ...f.options(), games: [{ manifest: 'a.json', out: 'x', importExtension: 'mjs' }] }),
			/importExtension/
		);
		assert.deepEqual(await f.calls(), []);
	} finally {
		await rm(f.root, { recursive: true, force: true });
	}
});

for (const createPlugin of [distributedSvelteKit, gameVite.distributedGames]) {
	test(`${createPlugin.name}: one generation per Rust edit, one reload per output change`, async () => {
		const f = await fixture();
		const previous = process.env.DISTRIBUTED_LIFECYCLE_OWNS_CLIENT_COMPILE;
		delete process.env.DISTRIBUTED_LIFECYCLE_OWNS_CLIENT_COMPILE;
		try {
			const plugin = createPlugin(f.options({ watch: [join(f.root, 'missing-is-ignored')] }));
			await plugin.configResolved({ root: f.app, command: 'serve' });
			assert.match(await readFile(join(f.out, 'index.ts'), 'utf8'), /zone v1/);
			const watched = [];
			const sent = [];
			const server = {
				watcher: { add: (paths) => watched.push(...[paths].flat()) },
				ws: { send: (payload) => sent.push(payload) },
				moduleGraph: { getModuleById: () => undefined, invalidateModule: () => undefined }
			};
			plugin.configureServer(server);
			assert.ok(watched.includes(join(f.rust, 'src')));
			assert.ok(watched.includes(join(f.rust, 'Cargo.toml')));
			const sky = join(f.rust, 'sky.json');
			assert.ok(watched.includes(sky));

			// Vite awaits the watcher before dispatching HMR for the same edit.
			const edit = async (file) => {
				await plugin.watchChange(file);
				return plugin.handleHotUpdate({ file, server });
			};
			for (const file of ['app.ts', 'app.css', 'page.svelte', 'sprite.png']) {
				assert.equal(await edit(join(f.app, 'src', file)), undefined);
			}
			assert.equal(await edit(join(f.rust, 'target', 'x.rs')), undefined);
			const commands = async () => (await f.calls()).map(([command]) => command);
			const generation = ['game-manifest', 'game-client', 'game-wasm'];
			assert.deepEqual(await commands(), generation);
			const stamp = JSON.parse(await readFile(join(f.out, 'wasm', 'pit.stamp.json')));
			assert.equal(stamp.incremental, process.env.CARGO_PROFILE_RELEASE_INCREMENTAL ??
				(process.env.CARGO_INCREMENTAL === undefined ? 'true' : undefined));

			const source = join(f.rust, 'src', 'lib.rs');
			await writeFile(source, '// zone v2 with predict\n');
			assert.deepEqual(await edit(source), []);
			assert.deepEqual(await commands(), [...generation, ...generation]);
			assert.match(await readFile(join(f.out, 'index.ts'), 'utf8'), /zone v2/);
			assert.deepEqual(sent, [{ type: 'full-reload', path: '*' }]);

			assert.deepEqual(await edit(join(f.rust, 'Cargo.toml')), []);
			assert.equal(sent.length, 1, 'only the WASM stamp changed');

			await writeFile(source, '// zone v3 with predict\n');
			await Promise.all([plugin.watchChange(source), plugin.watchChange(join(f.rust, 'Cargo.toml'))]);
			assert.equal(sent.length, 2, 'overlapping changes share one reload');
			await writeFile(sky, '{"height":100}');
			assert.deepEqual(await edit(sky), []);
			assert.equal(sent.length, 3, 'only the embedded asset changed');
			assert.equal(await edit(sky), undefined, 'unchanged WASM leaves shared assets to Vite');
			await plugin.closeBundle();
		} finally {
			if (previous !== undefined) process.env.DISTRIBUTED_LIFECYCLE_OWNS_CLIENT_COMPILE = previous;
			await rm(f.root, { recursive: true, force: true });
		}
	});
}

test('dev: a failing Rust change never takes the server down (watcher, HMR, startup); builds still fail', async () => {
	const f = await fixture();
	const previous = process.env.DISTRIBUTED_LIFECYCLE_OWNS_CLIENT_COMPILE;
	delete process.env.DISTRIBUTED_LIFECYCLE_OWNS_CLIENT_COMPILE;
	const logged = [];
	const logger = { error: (message) => logged.push(message) };
	const server = () => {
		const sent = [];
		const listeners = [];
		return {
			sent,
			connect: () => listeners.forEach((listener) => listener()),
			watcher: { add: () => undefined },
			ws: { send: (payload) => sent.push(payload), on: (event, listener) => event === 'connection' && listeners.push(listener) },
			moduleGraph: { getModuleById: () => undefined, invalidateModule: () => undefined },
			httpServer: { once: () => undefined }
		};
	};
	const rustFile = join(f.rust, 'src', 'lib.rs');
	try {
		const plugin = distributedSvelteKit(f.options());
		await plugin.configResolved({ root: f.app, command: 'serve', logger });
		const dev = server();
		plugin.configureServer(dev);

		// Vite's dev watcher awaits `watchChange` without a catch: it must resolve.
		process.env.FAKE_RUST = join(f.root, 'nowhere');
		await plugin.watchChange(rustFile);
		assert.equal(logged.length, 1);
		assert.match(logged[0], /game client generation failed[\s\S]*Distributed compiler command failed/);
		assert.equal(dev.sent.at(-1).type, 'error');
		assert.match(await readFile(join(f.out, 'index.ts'), 'utf8'), /zone v1/, 'last good client kept');
		// HMR sees the same edit and leaves the error overlay in place.
		assert.deepEqual(await plugin.handleHotUpdate({ file: rustFile, server: dev }), []);
		assert.equal(logged.length, 1);

		// Fixed: regenerates, reloads, and a newly opened overlay sees no stale error.
		process.env.FAKE_RUST = f.rust;
		await writeFile(rustFile, '// zone v3 with predict\n');
		await plugin.watchChange(rustFile);
		await plugin.handleHotUpdate({ file: rustFile, server: dev });
		assert.deepEqual(dev.sent.at(-1), { type: 'full-reload', path: '*' });
		const before = dev.sent.length;
		dev.connect();
		assert.equal(dev.sent.length, before);
		await plugin.closeBundle();

		// A broken surface at dev start: the server still starts; the error is
		// logged and replayed to overlays that connect afterwards.
		process.env.FAKE_RUST = join(f.root, 'nowhere');
		const late = distributedSvelteKit(f.options());
		await late.configResolved({ root: f.app, command: 'serve', logger });
		assert.equal(logged.length, 2);
		const lateServer = server();
		late.configureServer(lateServer);
		lateServer.connect();
		assert.equal(lateServer.sent.at(-1).type, 'error');
		await late.closeBundle();

		// Builds fail: one-shot build and `vite build --watch` rebuilds.
		const build = distributedSvelteKit(f.options());
		await assert.rejects(build.configResolved({ root: f.app, command: 'build', logger }), /Distributed compiler command failed/);
		process.env.FAKE_RUST = f.rust;
		const watching = distributedSvelteKit(f.options());
		await watching.configResolved({ root: f.app, command: 'build', logger });
		process.env.FAKE_RUST = join(f.root, 'nowhere');
		await assert.rejects(watching.watchChange(rustFile), /Distributed compiler command failed/);
		await watching.closeBundle();
		assert.equal(logged.length, 2, 'build failures are thrown, not just logged');
	} finally {
		process.env.FAKE_RUST = f.rust;
		if (previous !== undefined) process.env.DISTRIBUTED_LIFECYCLE_OWNS_CLIENT_COMPILE = previous;
		await rm(f.root, { recursive: true, force: true });
	}
});

test('plugin build: one generation per build process (SvelteKit reloads the config)', async () => {
	const f = await fixture();
	try {
		const first = distributedSvelteKit(f.options());
		const second = distributedSvelteKit(f.options());
		await first.configResolved({ root: f.app, command: 'build' });
		await second.configResolved({ root: f.app, command: 'build' });
		assert.equal((await f.calls()).filter((a) => a[0] === 'game-client').length, 1);
		await first.closeBundle();
		await second.closeBundle();
	} finally {
		await rm(f.root, { recursive: true, force: true });
	}
});

test('games-free configuration still requires the lifecycle and a surface', async () => {
	const previous = process.env.DISTRIBUTED_LIFECYCLE_OWNS_CLIENT_COMPILE;
	const previousCli = process.env.DISTRIBUTED_LIFECYCLE_CLI_EXECUTABLE;
	delete process.env.DISTRIBUTED_LIFECYCLE_OWNS_CLIENT_COMPILE;
	try {
		assert.throws(() => distributedSvelteKit({ clients: [] }), /distributed dev/);
		assert.throws(() => distributedSvelteKit({ games: [] }), /distributed dev/);
		// Under the lifecycle an empty configuration is still rejected.
		process.env.DISTRIBUTED_LIFECYCLE_OWNS_CLIENT_COMPILE = '1';
		process.env.DISTRIBUTED_LIFECYCLE_CLI_EXECUTABLE = process.execPath;
		const plugin = distributedSvelteKit({ games: [] });
		await assert.rejects(plugin.configResolved({ root: tmpdir() }), /at least one client or game surface/);
	} finally {
		if (previous === undefined) delete process.env.DISTRIBUTED_LIFECYCLE_OWNS_CLIENT_COMPILE;
		else process.env.DISTRIBUTED_LIFECYCLE_OWNS_CLIENT_COMPILE = previous;
		if (previousCli === undefined) delete process.env.DISTRIBUTED_LIFECYCLE_CLI_EXECUTABLE;
		else process.env.DISTRIBUTED_LIFECYCLE_CLI_EXECUTABLE = previousCli;
	}
});

test('SvelteKit config-probe workers never generate games', async () => {
	const f = await fixture();
	try {
		for (const entry of ['../dist/sveltekit/public-vite.js', '../dist/game/vite.js']) {
			await new Promise((resolvePromise, rejectPromise) => {
				const worker = new Worker(
					String.raw`
const { parentPort, workerData } = require('node:worker_threads');
(async () => {
  const entry = await import(workerData.moduleUrl);
  const plugin = (entry.distributedSvelteKit ?? entry.distributedGames)(workerData.options);
  await plugin.configResolved({ root: workerData.options.cwd, command: 'build' });
  await plugin.closeBundle();
  parentPort.postMessage({});
})().catch((error) => {
  parentPort.postMessage({ error: error?.stack ?? String(error) });
});
`,
					{
						eval: true,
						env: { ...process.env, SVELTEKIT_FORK: 'true' },
						workerData: { moduleUrl: new URL(entry, import.meta.url).href, options: f.options() }
					}
				);
				worker.once('message', (message) => {
					if (message?.error !== undefined) rejectPromise(new Error(message.error));
					else resolvePromise();
				});
				worker.once('error', rejectPromise);
			});
		}
		assert.deepEqual(await f.calls(), []);
	} finally {
		await rm(f.root, { recursive: true, force: true });
	}
});

test('@hops-ops/distributed/game/vite: games-only plugin for any Vite app, no lifecycle', async () => {
	const f = await fixture();
	const owned = process.env.DISTRIBUTED_LIFECYCLE_OWNS_CLIENT_COMPILE;
	delete process.env.DISTRIBUTED_LIFECYCLE_OWNS_CLIENT_COMPILE;
	try {
		const options = f.options();
		assert.throws(() => gameVite.distributedGames({ ...options, games: [] }), /at least one game surface/);
		assert.throws(() => gameVite.distributedGames({ cwd: f.app }), /requires a `games` array/);
		// GraphQL clients are not accepted here, so the lifecycle is never required.
		const plugin = gameVite.distributedGames({ ...options, clients: [{ module: '$distributed' }] });
		assert.equal(typeof plugin.name, 'string');

		assert.equal(await gameVite.generateDistributedGames(options), true);
		assert.match(await readFile(join(f.out, 'index.ts'), 'utf8'), /zone v1/);
		// Determinism check right after a generation passes and never writes.
		await gameVite.checkDistributedGames(options);
	} finally {
		if (owned !== undefined) process.env.DISTRIBUTED_LIFECYCLE_OWNS_CLIENT_COMPILE = owned;
		await rm(f.root, { recursive: true, force: true });
	}
});
