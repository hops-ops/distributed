/**
 * What a browser bundle of the JavaScript client is made of, built as
 * js/tests/browser-bundle.test.mjs builds it.
 *
 *   (cd js && npm ci)
 *   node tests/live-engine-wasm/bundle.mjs                         # the budgeted bundle
 *   node tests/live-engine-wasm/bundle.mjs js src/index.ts         # another entry
 *   node tests/live-engine-wasm/bundle.mjs js src/sveltekit/index.ts 'replica/query-plan/'
 *
 * With a third argument, the modules whose path matches it are emptied: the
 * bundle without them.
 */
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { brotliCompressSync, gzipSync } from 'node:zlib';
import { build } from '../../js/node_modules/esbuild/lib/main.js';

const [directory = 'js', entry = 'src/sveltekit/index.ts', without] = process.argv.slice(2);

/** Keeps a module's exports, so that its importers still bundle. */
const emptied = {
	name: 'emptied',
	setup: (plugin) =>
		plugin.onLoad({ filter: /\.ts$/ }, ({ path }) => {
			if (without === undefined || !new RegExp(without).test(path)) return;
			const exported = readFileSync(path, 'utf8').matchAll(
				/^export (?:async )?(?:function|const|class) (\w+)/gm
			);
			return { contents: [...exported].map(([, name]) => `export const ${name} = 0;`).join('\n') };
		})
};

const groups = new Map();
for (const minify of [false, true]) {
	const { outputFiles, metafile } = await build({
		absWorkingDir: resolve(directory),
		entryPoints: [entry],
		bundle: true,
		format: 'esm',
		platform: 'browser',
		write: false,
		metafile: true,
		minify,
		plugins: [emptied]
	});
	const { contents } = outputFiles[0];
	console.log(
		`${minify ? 'minified  ' : 'unminified'} ${contents.byteLength} bytes, gzip ${gzipSync(contents, { level: 9 }).length}, brotli ${brotliCompressSync(contents).length}`
	);
	const { inputs } = Object.values(metafile.outputs)[0];
	for (const [path, { bytesInOutput }] of Object.entries(inputs)) {
		const group = path.includes('node_modules/')
			? 'node_modules'
			: path.replace(/^src\//, '').replace(/^((?:replica|internal)\/[^/]+|[^/]+)\/.*$/, '$1/');
		const sizes = groups.get(group) ?? [0, 0];
		sizes[Number(minify)] += bytesInOutput;
		groups.set(group, sizes);
	}
}
console.log('\nunminified  minified  from');
for (const [group, sizes] of [...groups].sort(([, a], [, b]) => b[0] - a[0])) {
	console.log(`${String(sizes[0]).padStart(10)} ${String(sizes[1]).padStart(9)}  ${group}`);
}
