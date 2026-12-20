import { readdir, readFile } from 'node:fs/promises';
import { dirname, join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

import { compile } from 'svelte/compiler';

const src = join(dirname(fileURLToPath(import.meta.url)), '..', 'src');

async function walk(directory) {
	const files = [];
	for (const entry of await readdir(directory, { withFileTypes: true })) {
		const path = join(directory, entry.name);
		if (entry.isDirectory()) files.push(...(await walk(path)));
		else if (entry.name.endsWith('.svelte')) files.push(path);
	}
	return files;
}

const files = await walk(src);
if (files.length < 31) {
	throw new Error(`expected at least 31 components, found ${files.length}`);
}
for (const file of files) {
	const source = await readFile(file, 'utf8');
	const filename = relative(src, file);
	compile(source, { filename, generate: 'client', runes: true });
	compile(source, { filename, generate: 'server', runes: true });
}
console.log(`svelte compile check passed for ${files.length} components`);
