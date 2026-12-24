import { mkdir, readFile, readdir, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

export const root = fileURLToPath(new URL('../', import.meta.url));
export const ui = join(root, '../js/ui/src');

// Both the compatibility package and standalone packages assemble the same
// source tree. Publish relative imports so hosts need no workspace aliases.
export async function copyDomain(name, target, files) {
	const src = join(root, name, 'js/src');
	const dest = join(target, 'domains', name);
	await mkdir(dest, { recursive: true });
	for (const file of files ?? await readdir(src)) {
		const source = await readFile(join(src, file), 'utf8');
		await writeFile(join(dest, file), source
			.replaceAll("'#ui/", "'../../runtime/")
			.replaceAll("'#domains/", "'../"));
	}
}
