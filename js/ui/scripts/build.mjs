import { mkdir, readdir, readFile, writeFile, copyFile } from 'node:fs/promises';
import { dirname, join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import { spawnSync } from 'node:child_process';

import { compile, compileModule } from 'svelte/compiler';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const src = join(root, 'src');
const dist = join(root, 'dist');

async function walk(directory) {
	const entries = await readdir(directory, { withFileTypes: true });
	const files = [];
	for (const entry of entries) {
		const path = join(directory, entry.name);
		if (entry.isDirectory()) files.push(...(await walk(path)));
		else files.push(path);
	}
	return files;
}

function runTsc() {
	const tsc = join(root, 'node_modules', 'typescript', 'bin', 'tsc');
	const result = spawnSync(process.execPath, [tsc, '-p', 'tsconfig.build.json'], {
		cwd: root,
		stdio: 'inherit'
	});
	if (result.status !== 0) process.exit(result.status ?? 1);
}

async function emitSvelte(file) {
	const source = await readFile(file, 'utf8');
	const rel = relative(src, file);
	const client = compile(source, {
		filename: rel,
		generate: 'client',
		css: 'injected',
		runes: true
	});
	const server = compile(source, {
		filename: rel,
		generate: 'server',
		css: 'injected',
		runes: true
	});
	const outBase = join(dist, rel);
	await mkdir(dirname(outBase), { recursive: true });
	await writeFile(`${outBase}.js`, client.js.code);
	await writeFile(`${outBase.replace(/\.svelte$/, '.svelte.server.js')}`, server.js.code);
	await writeFile(
		join(dist, rel.replace(/\.svelte$/, '.svelte.d.ts')),
		`import type { Component } from 'svelte';\ndeclare const component: Component<Record<string, unknown>>;\nexport default component;\n`
	);
}

async function emitModule(file) {
	const source = await readFile(file, 'utf8');
	const rel = relative(src, file);
	const compiled = compileModule(source, { filename: rel, generate: 'client' });
	const out = join(dist, rel.replace(/\.ts$/, '.js'));
	await mkdir(dirname(out), { recursive: true });
	await writeFile(out, compiled.js.code);
}

const files = await walk(src);
runTsc();
for (const file of files) {
	if (file.endsWith('.svelte')) await emitSvelte(file);
	else if (file.endsWith('.svelte.ts')) await emitModule(file);
	else if (file.endsWith('.css')) {
		const rel = relative(src, file);
		await mkdir(dirname(join(dist, rel)), { recursive: true });
		await copyFile(file, join(dist, rel));
	}
}

// Domain barrels import .svelte; rewrite those specifiers to compiled modules.
for (const file of await walk(dist)) {
	if (!file.endsWith('.js')) continue;
	const source = await readFile(file, 'utf8');
	const compiled = file.endsWith('.svelte.server.js') ? '.svelte.server.js' : '.svelte.js';
	const next = source.replaceAll(/(from\s+['"])(\.[^'"]+)\.svelte(['"])/g, `$1$2${compiled}$3`);
	if (next !== source) await writeFile(file, next);
}

console.error('built @hops-ops/distributed-ui');
