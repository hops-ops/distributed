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
if (!files.length) throw new Error('no Svelte components found');
for (const file of files) {
	const source = await readFile(file, 'utf8');
	const filename = relative(src, file);
	for (const generate of ['client', 'server']) {
		const { warnings } = compile(source, { filename, generate, runes: true });
		for (const warning of warnings) {
			console.error(filename, warning.toString());
			process.exitCode = 1;
		}
	}
}
if (!process.exitCode) console.log(`svelte compile check passed for ${files.length} components`);
