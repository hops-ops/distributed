import { execFileSync } from 'node:child_process';
import { cp, mkdir, readdir, readFile, rm, writeFile } from 'node:fs/promises';
import { basename, dirname, join } from 'node:path';
import { copyDomain, root, ui } from './sources.mjs';

const name = basename(dirname(process.cwd()));
const { exports } = JSON.parse(await readFile('package.json', 'utf8'));
await rm('dist', { force: true, recursive: true });
let entry = '';
let types = '';
if (exports['./components']) {
	const src = '.package/src';
	await rm('.package', { force: true, recursive: true });
	await copyDomain(name, src);
	if (name === 'groups') await copyDomain('players', src, ['PresenceDot.svelte', 'models.ts']);
	if (name === 'matches') await copyDomain('groups', src, ['models.ts']);
	// Include the small binding runtime, never the in-memory example application.
	for (const module of ['auth', 'bind', 'context', 'ids', 'optimistic-store', 'rune-store', 'types']) {
		await cp(join(ui, 'runtime', module + '.ts'), join(src, 'runtime', module + '.ts'));
	}
	await cp(join(ui, 'styles.css'), join(src, 'styles.css'));
	await writeFile('tsconfig.package.json', JSON.stringify({ extends: '../../tsconfig.json', include: ['.package/src/**/*'] }));
	execFileSync(process.execPath, [join(root, 'node_modules/@sveltejs/package/svelte-package.js'),
		'--input', src, '--output', 'dist', '--tsconfig', 'tsconfig.package.json'], { stdio: 'inherit' });
	entry = `export * from './domains/${name}/index.js';\nexport { provideDistributedUi } from './runtime/context.js';\n`;
	types = "export type { UiClient, UiSession } from './runtime/types.js';\n";
}
await mkdir('dist', { recursive: true });
const files = (await readdir('../graphql')).filter(file => file.endsWith('.graphql')).sort();
if (!files.length) throw new Error('No GraphQL documents found');
const names = [];
for (const file of files) {
	const operation = basename(file, '.graphql');
	const query = await readFile(join('../graphql', file), 'utf8');
	if (!query.includes('query ' + operation)) throw new Error('Mismatched operation name in ' + file);
	names.push(operation);
	await cp(join('../graphql', file), join('dist/graphql', file));
}
await writeFile('dist/index.js', entry + `export const documents = Object.freeze(${JSON.stringify(names)});\n`);
await writeFile('dist/index.d.ts', entry + types + `export declare const documents: readonly ${JSON.stringify(names)};\n`);
