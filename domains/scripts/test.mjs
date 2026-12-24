// Verify the packages as installed, without resolving imports through the checkout.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import { mkdtemp, readFile, readdir, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { root } from './sources.mjs';

const built = process.argv.includes('--built');
const packages = built ? [process.cwd()] : (await readdir(root))
	.filter(name => name !== 'commerce' && existsSync(join(root, name, 'js/package.json')))
	.map(name => join(root, name, 'js'));
assert.ok(packages.length);
const dir = await mkdtemp(join(tmpdir(), 'distributed-domains-'));
const run = (cmd, args, cwd = dir) => execFileSync(cmd, args, { cwd, stdio: 'inherit' });
const archives = [];
const imports = [];
try {
	await writeFile(join(dir, 'package.json'), JSON.stringify({ private: true, type: 'module' }));
	for (const cwd of packages) {
		if (!built) run('npm', ['run', 'build'], cwd);
		const [archive] = JSON.parse(execFileSync('npm', ['pack', '--ignore-scripts', '--json', '--pack-destination', dir], { cwd }));
		const pkg = JSON.parse(await readFile(join(cwd, 'package.json'), 'utf8'));
		const paths = new Set(archive.files.map(file => './' + file.path));
		for (const [key, value] of Object.entries(pkg.exports)) {
			if (key.includes('*')) continue;
			for (const path of typeof value === 'string' ? [value] : Object.values(value)) {
				assert.ok(paths.has(path), pkg.name + ' missing ' + path);
			}
		}
		const i = archives.length;
		archives.push(archive.filename);
		imports.push(`import { documents as docs${i} } from '${pkg.name}';`);
		const files = await readdir(join(cwd, '../graphql'));
		imports.push(`assert.deepEqual(docs${i}.map(op => op + '.graphql'), ${JSON.stringify(files.sort())});`);
		for (const file of files) {
			const original = await readFile(join(cwd, '../graphql', file), 'utf8');
			imports.push(`assert.equal(readFileSync(require.resolve('${pkg.name}/graphql/${file}'), 'utf8'), ${JSON.stringify(original)});`);
		}
		if (pkg.exports['./components']) {
			imports.push(`import type { UiClient as Client${i} } from '${pkg.name}';`);
			imports.push(`import * as views${i} from '${pkg.name}/components';`);
			imports.push(`for (const view of Object.values(views${i})) assert.equal(typeof view, 'function');`);
			imports.push(`assert.ok(require.resolve('${pkg.name}/styles.css'));`);
		}
	}
	const { devDependencies } = JSON.parse(await readFile(join(root, 'package.json'), 'utf8'));
	run('npm', ['install', '--ignore-scripts', '--no-audit', '--no-fund', 'svelte@' + devDependencies.svelte, ...archives]);
	// Compile the tarball's own Svelte files during ESM loading, including nested views.
	await writeFile(join(dir, 'svelte.mjs'), `
		import { compile } from 'svelte/compiler';
		import { readFile } from 'node:fs/promises';
		export async function load(url, context, next) {
			if (!url.endsWith('.svelte')) return next(url, context);
			const source = await readFile(new URL(url), 'utf8');
			return { format: 'module', shortCircuit: true, source: compile(source, { filename: url, generate: 'server' }).js.code };
		}
	`);
	await writeFile(join(dir, 'consumer.mjs'), `
		import assert from 'node:assert/strict';
		import { readFileSync } from 'node:fs';
		import { createRequire } from 'node:module';
		const require = createRequire(import.meta.url);
		${imports.filter(line => !line.startsWith('import type')).join('\n')}
	`);
	await writeFile(join(dir, 'register.mjs'), "import { register } from 'node:module'; register('./svelte.mjs', import.meta.url);");
	run(process.execPath, ['--import', './register.mjs', 'consumer.mjs']);
	await writeFile(join(dir, 'consumer.ts'), imports.filter(line => line.startsWith('import')).join('\n'));
	run(process.execPath, [join(root, 'node_modules/typescript/bin/tsc'), '--noEmit', '--strict',
		'--module', 'esnext', '--moduleResolution', 'bundler', '--target', 'es2022', 'consumer.ts']);
	console.log('Installed and checked', packages.length, 'domain packages');
} finally {
	await rm(dir, { recursive: true, force: true });
}
