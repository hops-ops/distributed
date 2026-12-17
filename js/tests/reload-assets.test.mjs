import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { openProgramHost } from '../dist/sveltekit/program-server.js';

import {
	MAX_PROGRAM_BYTES,
	parseClientProgram,
	readProgramJson,
	stageClientProgram
} from '../dist/sveltekit/program-assets.js';

const hash = (s) => createHash('sha256').update(s).digest('hex');
const paths = ['/app.js', '/chunks/lazy.js', '/icon.png', '/preview.wasm', '/style.css'];

function descriptor(files = paths) {
	const assets = files.map((path) => ({ path, sha256: hash(path) }));
	const contractId = hash('contracts');
	const programId = hash(JSON.stringify([
		1, 'test', contractId, assets.map(({ path, sha256 }) => [path, sha256])
	]));
	return { version: 1, application: 'test', contractId, assets, programId };
}

test('a program identifies one application, contract set and ordered asset set', async () => {
	const input = descriptor();
	const parsed = await parseClientProgram(await readProgramJson(Response.json(input)));
	assert.deepEqual(parsed, input);
	for (const change of [
		{ application: 'another' }, { contractId: hash('changed') },
		{ assets: input.assets.slice(1) }, { version: 2 }
	]) {
		await assert.rejects(parseClientProgram({ ...input, ...change }));
	}
	input.assets[0].path = '/edited.js';
	assert.equal(parsed.assets[0].path, '/app.js');
	await assert.rejects(readProgramJson(new Response(' '.repeat(MAX_PROGRAM_BYTES) + '0')), RangeError);
});

test('even a matching digest cannot allow aliased or unsafe asset paths', async () => {
	for (const files of [
		[], ['/same', '/same'], ['/b', '/a'], ['//host/x'], ['/x\\y'],
		['/./x'], ['/x/../y'], ['/%2e%2e/x'], ['/x#frag'], ['/x?query'], ['relative']
	]) {
		await assert.rejects(parseClientProgram(descriptor(files)), TypeError);
	}
});

test('staging reuses the HTTP cache and refreshes only a mismatched asset once', async (t) => {
	const program = await parseClientProgram(descriptor());
	const calls = [];
	t.mock.method(globalThis, 'fetch', async (path, { cache }) => {
		calls.push([path, cache]);
		return new Response(path === '/icon.png' && cache === 'default' ? 'old icon' : path);
	});
	await stageClientProgram(program, new AbortController().signal);
	assert.deepEqual(calls.filter(([, cache]) => cache === 'default').map(([path]) => path), paths);
	assert.deepEqual(calls.filter(([, cache]) => cache !== 'default'), [['/icon.png', 'reload']]);
});

test('staging verifies every byte and refuses partial, missing, corrupt or cancelled downloads', async (t) => {
	const program = await parseClientProgram(descriptor());
	const calls = [];
	let lastAsset = () => new Response(paths.at(-1));
	t.mock.method(globalThis, 'fetch', async (path, options) => {
		calls.push([path, options.cache]);
		assert.equal(options.mode, 'same-origin');
		assert.equal(options.credentials, 'omit');
		assert.equal(options.redirect, 'error');
		return path === paths.at(-1) ? lastAsset() : new Response(path);
	});
	const stage = () => stageClientProgram(program, new AbortController().signal);
	await stage();
	assert.deepEqual(calls, paths.map(path => [path, 'default']));
	for (const status of [206, 404]) {
		lastAsset = () => new Response(paths.at(-1), { status });
		await assert.rejects(stage(), /complete client program/);
	}
	calls.length = 0;
	lastAsset = () => new Response('corrupt');
	await assert.rejects(stage(), /digest mismatch/);
	assert.deepEqual(calls.filter(([path]) => path === paths.at(-1)), [
		[paths.at(-1), 'default'], [paths.at(-1), 'reload']
	]);
	calls.length = 0;
	await assert.rejects(stageClientProgram(program, AbortSignal.abort()), { name: 'AbortError' });
	assert.deepEqual(calls, []);
});

test('idle program streams keep the proxy alive without announcing updates, then close', { timeout: 5000 }, async (t) => {
	const root = await mkdtemp(join(tmpdir(), 'distributed-program-'));
	t.after(() => rm(root, { recursive: true, force: true }));
	await writeFile(join(root, 'app.js'), '/app.js');
	await writeFile(join(root, 'distributed-program.json'), JSON.stringify(descriptor(['/app.js'])));
	const host = await openProgramHost(root, 1);
	t.mock.timers.enable({ apis: ['setTimeout', 'setInterval'] });
	const request = new Request('https://example.test/__distributed/program/events');
	const reader = host.respond(request).body.getReader();
	const frame = async () => new TextDecoder().decode((await reader.read()).value);
	assert.equal(await frame(), 'data: update\n\n');
	for (let elapsed = 30; elapsed < 120; elapsed += 30) {
		t.mock.timers.tick(30_000);
		assert.match(await frame(), /^:[^\n]*\n\n$/);
	}
	t.mock.timers.tick(30_000);
	assert.equal((await reader.read()).done, true);
});
