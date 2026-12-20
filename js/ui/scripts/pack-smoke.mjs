import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import { mkdtemp, mkdir, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';

const execFileAsync = promisify(execFile);
const packageRoot = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const npmCommand = process.platform === 'win32' ? 'npm.cmd' : 'npm';

async function run(command, args, cwd) {
	return execFileAsync(command, args, { cwd, env: process.env, maxBuffer: 10 * 1024 * 1024 });
}

const packageJson = JSON.parse(await readFile(join(packageRoot, 'package.json'), 'utf8'));
assert.deepEqual(Object.keys(packageJson.exports).sort(), [
	'.',
	'./access',
	'./community',
	'./engagement',
	'./game',
	'./learning',
	'./notifications',
	'./package.json',
	'./presence',
	'./social',
	'./styles.css'
]);

const temporaryRoot = await mkdtemp(join(tmpdir(), 'distributed-ui-pack-'));
try {
	const packDirectory = join(temporaryRoot, 'pack');
	await mkdir(packDirectory);
	const { stdout } = await run(
		npmCommand,
		['pack', '--json', '--ignore-scripts', '--pack-destination', packDirectory],
		packageRoot
	);
	const packed = JSON.parse(stdout.trim())[0];
	const paths = new Set(packed.files.map((file) => file.path));
	for (const required of ['README.md', 'package.json', 'dist/index.js', 'dist/game/index.js', 'dist/styles.css']) {
		assert.ok(paths.has(required), `tarball missing ${required}`);
	}
	assert.equal([...paths].some((path) => path.startsWith('tests/') || path.startsWith('scripts/')), false);
	assert.ok(paths.has('src/domains/groups/PartyRoster.svelte'), 'Vite consumers compile the published Svelte sources');

	const consumer = join(temporaryRoot, 'consumer');
	await mkdir(consumer);
	await writeFile(join(consumer, 'package.json'), JSON.stringify({ name: 'ui-smoke', type: 'module' }));
	const tarball = join(packDirectory, packed.filename);
	await run(
		npmCommand,
		['install', '--ignore-scripts', '--no-audit', '--no-fund', tarball, `svelte@${packageJson.devDependencies.svelte}`],
		consumer
	);
	await writeFile(
		join(consumer, 'runtime.mjs'),
		`import assert from 'node:assert/strict';
import * as root from '@hops-ops/distributed-ui';
import * as game from '@hops-ops/distributed-ui/game';
import * as presence from '@hops-ops/distributed-ui/presence';
assert.equal(typeof root.createMemoryUiClient, 'function');
assert.equal(typeof presence.PresenceDot, 'function');
assert.equal(typeof game.PartyRoster, 'function');
`
	);
	await run(process.execPath, ['runtime.mjs'], consumer);
	console.log(`Pack smoke passed for ${packageJson.name}@${packageJson.version}`);
} finally {
	await rm(temporaryRoot, { recursive: true, force: true });
}
