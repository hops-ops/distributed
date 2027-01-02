/**
 * What the browser entry points pull into an application bundle: no Node,
 * Svelte compiler or GraphQL printer code, and a size budget for SvelteKit.
 */
import assert from 'node:assert/strict';
import test from 'node:test';

import { build } from 'esbuild';

const bundle = (entry, options) =>
	build({
		entryPoints: [entry],
		bundle: true,
		format: 'esm',
		platform: 'browser',
		metafile: true,
		write: false,
		logLevel: 'silent',
		...options
	});

test('browser entry points carry no Node, compiler or GraphQL printer code', async () => {
	for (const entry of ['src/index.ts', 'src/query/index.ts', 'src/sveltekit/query-load.ts', 'src/replica/index.ts', 'src/offline/index.ts', 'src/sveltekit/index.ts']) {
		const inputs = Object.keys((await bundle(entry)).metafile.inputs);
		assert.deepEqual(
			inputs.filter(
				(path) =>
					path.includes('svelte/compiler') ||
					path.includes('node_modules/graphql/') ||
					path.includes('/src/vite/') ||
					path.includes('/sveltekit/vite.ts') ||
					path.includes('/sveltekit/islands/boundaries.ts') ||
					path.startsWith('node:')
			),
			[],
			entry
		);
	}
});

test('ordinary queries and loaders are independent of the replica and WebSocket runtime', async () => {
	for (const entry of ['src/query/index.ts', 'src/sveltekit/query-load.ts']) {
		const inputs = Object.keys((await bundle(entry)).metafile.inputs);
		assert.deepEqual(inputs.filter(path =>
			path.includes('/distributed-replica/') || path.includes('/command-runtime/') ||
			path.endsWith('/websocket.ts') || path.endsWith('/cache-engine.ts')
		), []);
	}
});

test('the SvelteKit browser bundle stays within its budget', async () => {
	const { outputFiles } = await bundle('src/sveltekit/index.ts');
	// Without `splitting`, a dynamic import is inlined: this one file is all the
	// entry can reach, and what a page loads later counts only if the entry
	// imports it. The command runtime and the list rules are not in it
	// (lazy-command-bundle.test.mjs).
	assert.equal(outputFiles.length, 1);
	// Unminified. ~650 KB after the list rules moved to the command runtime
	// (2026-12-30; ~724 KB before).
	assert.ok(
		outputFiles[0].contents.byteLength < 725_000,
		`SvelteKit browser bundle is ${outputFiles[0].contents.byteLength} bytes`
	);
});

test('only an application that opts in pays for offline use', async () => {
	for (const entry of ['src/index.ts', 'src/query/index.ts', 'src/replica/index.ts', 'src/sveltekit/index.ts']) {
		const inputs = Object.keys((await bundle(entry)).metafile.inputs);
		assert.deepEqual(inputs.filter((path) => path.includes('src/offline/')), [], entry);
	}
	const size = async (contents) => {
		const { outputFiles } = await bundle(undefined, {
			entryPoints: undefined,
			stdin: { contents, resolveDir: '.' },
			minify: true
		});
		return outputFiles[0].contents.byteLength;
	};
	const without = await size(`export * from './src/sveltekit/index.ts';`);
	const opted = await size(
		`export * from './src/sveltekit/index.ts'; export * from './src/offline/index.ts';`
	);
	// Minified, beside the SvelteKit entry it shares the cache with. 14,000 until each
	// query had a schedule of its own, which bounds what a page asks for, 14,400 until
	// that outlived the view of the query, and 14,800 until it outlived the store.
	// 15,600 until the store kept commands, which measured 27,266, and 29,612 once they
	// had their place on the disk, and nothing was sent for a store that has ended. 31,319
	// with the order across stores, a bound on the disk's answers and one on the commands,
	// and 31,816 once the same user in another organization was another session. 33,512
	// since a command stays in the session it was issued in whatever it waits for, in the
	// order of issue, and a page knows which rows it has left on the disk. 33,118 since the
	// command runtime, and not the store, keeps that order, and 33,225 since a command is in
	// the queue of one store at a time.
	assert.ok(opted - without < 33_550, `offline use adds ${opted - without} bytes`);
});
