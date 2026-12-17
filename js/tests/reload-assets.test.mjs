import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import test from 'node:test';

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

test('staging verifies every byte and refuses partial, missing, corrupt or cancelled downloads', async (t) => {
	const program = await parseClientProgram(descriptor());
	const calls = [];
	let lastAsset = () => new Response(paths.at(-1));
	t.mock.method(globalThis, 'fetch', async (path, options) => {
		calls.push(path);
		assert.equal(options.mode, 'same-origin');
		assert.equal(options.credentials, 'omit');
		assert.equal(options.cache, 'reload');
		assert.equal(options.redirect, 'error');
		return path === paths.at(-1) ? lastAsset() : new Response(path);
	});
	const stage = () => stageClientProgram(program, new AbortController().signal);
	await stage();
	assert.deepEqual(calls, paths);
	for (const status of [206, 404]) {
		lastAsset = () => new Response(paths.at(-1), { status });
		await assert.rejects(stage(), /complete client program/);
	}
	lastAsset = () => new Response('corrupt');
	await assert.rejects(stage(), /digest mismatch/);
	calls.length = 0;
	await assert.rejects(stageClientProgram(program, AbortSignal.abort()), { name: 'AbortError' });
	assert.deepEqual(calls, []);
});
