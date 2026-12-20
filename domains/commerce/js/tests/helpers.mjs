import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { compile } from 'svelte/compiler';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');

export function compileSvelte(relativePath, generate) {
	const filename = join(root, relativePath);
	const source = readFileSync(filename, 'utf8');
	const compiled = compile(source, {
		filename,
		generate,
		css: 'injected'
	});
	return compiled.js.code;
}

export async function importCompiled(code, name) {
	const dir = join(root, 'tests', '.compiled');
	const { mkdirSync, writeFileSync } = await import('node:fs');
	mkdirSync(dir, { recursive: true });
	const file = join(dir, name);
	writeFileSync(file, code);
	return import(pathToFileURL(file).href + `?t=${Date.now()}`);
}
