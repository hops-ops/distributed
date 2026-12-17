// Run after distributed build. Repackage a UI-only edit in a private tree,
// leaving the active generation and the developer's UI files untouched.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { once } from 'node:events';
import { cp, mkdtemp, readFile, rm, symlink, writeFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { join, resolve } from 'node:path';
import { Readable } from 'node:stream';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { chromium } from 'playwright';
import { openProgramHost } from '../../../js/dist/sveltekit/program-server.js';

const root = fileURLToPath(new URL('../', import.meta.url));
const cli = resolve(process.env.DISTRIBUTED ?? join(root, '../../target/debug/distributed'));
const first = join(root, 'ui/build');
const scratch = await mkdtemp(join(root, '.distributed/reload-'));
const ui = join(scratch, 'ui');
const second = join(ui, 'build');
const host = await openProgramHost(first, 1);
let browser;
let serve;
let corrupt;
const downloads = [];
let documents = 0;

const server = createServer((req, res) => {
	const request = new Request(new URL(req.url, origin));
	const control = host.respond(request);
	if (control) {
		res.writeHead(control.status, Object.fromEntries(control.headers));
		const stream = Readable.fromWeb(control.body);
		res.on('close', () => stream.destroy());
		return stream.pipe(res);
	}
	if (req.headers['sec-fetch-dest'] === 'document') documents++;
	if (req.headers['sec-fetch-dest'] === 'empty' && req.url.startsWith('/_app/immutable/')) {
		downloads.push(req.url);
	}
	if (corrupt === req.url) {
		res.setHeader('Cache-Control', 'no-store');
		return res.end('corrupt');
	}
	return serve(req, res);
});
server.listen(0, '127.0.0.1');
await once(server, 'listening');
const origin = 'http://127.0.0.1:' + server.address().port;

async function adapter(build, sequence) {
	Object.assign(process.env, {
		ORIGIN: origin, OIDC_ISSUER: origin, OIDC_CLIENT_ID: 'test', AUTH_SECRET: 'production-reload-test-only-secret',
		AUTH_TRUST_HOST: 'true', DISTRIBUTED_PROGRAM_ROOT: build,
		DISTRIBUTED_PROGRAM_SEQUENCE: String(sequence)
	});
	return (await import(pathToFileURL(join(build, 'handler.js')))).handler;
}

async function buildCandidate() {
	await cp(join(root, 'ui'), ui, {
		recursive: true,
		filter: path => !['node_modules', 'build', '.svelte-kit', '.env'].includes(path.split('/').pop())
	});
	await symlink(join(root, 'ui/node_modules'), join(ui, 'node_modules'), 'dir');
	const beacon = join(ui, 'src/lib/components/HmrBeacon.svelte');
	await writeFile(beacon, (await readFile(beacon, 'utf8')).replace('End to end', 'Release two'));
	execFileSync('npm', ['run', 'build'], {
		cwd: ui, stdio: 'inherit', env: {
			...process.env,
			DISTRIBUTED_LIFECYCLE_PROJECT_ROOT: scratch,
			DISTRIBUTED_LIFECYCLE_OWNS_CLIENT_COMPILE: '1',
			DISTRIBUTED_LIFECYCLE_DIR: join(root, '.distributed/lifecycle'),
			DISTRIBUTED_LIFECYCLE_CLI_EXECUTABLE: cli
		}
	});
	execFileSync(cli, ['seal', root, '--build', second], { stdio: 'inherit' });
	const candidate = await openProgramHost(second, 2);
	assert.equal(candidate.release.program.contractId, host.release.program.contractId);
	assert.notEqual(candidate.release.program.programId, host.release.program.programId);
	return candidate;
}

async function tab(context, draft, missed = false) {
	const page = await context.newPage();
	page.on('pageerror', error => console.error(error));
	if (missed) await page.addInitScript(() => { delete window.EventSource; });
	const [response] = await Promise.all([
		page.goto(origin + '/?tab=' + draft),
		page.waitForResponse(origin + '/__distributed/program')
	]);
	assert.equal(response.status(), 200);
	await page.waitForFunction(() => !!window.__distributedReloadState);
	await page.evaluate(value => { window.__distributedReloadState.value = value; }, draft);
	return page;
}

async function restored(page, draft, label) {
	await page.waitForFunction(([expected, text]) =>
		window.__distributedReloadState?.value === expected &&
		document.querySelector('[data-hmr-beacon]')?.textContent.includes(text), [draft, label]);
	assert.equal(page.url(), origin + '/?tab=' + draft);
}

try {
	const candidate = await buildCandidate();
	const a = await adapter(first, 1);
	serve = a;
	browser = await chromium.launch({ headless: true });
	const context = await browser.newContext();
	const live = await tab(context, 'first');
	const sleeping = await tab(context, 'second', true);
	const b = await adapter(second, 2);
	// A shared chunk may already be cached by the first document.
	const original = new Set(host.release.program.assets.map(asset => asset.path));
	const bad = candidate.release.program.assets.find(({ path }) =>
		path.startsWith('/_app/immutable/') && path.endsWith('.js') && !original.has(path));
	assert.ok(bad, 'The edit must produce a new JS chunk');
	corrupt = bad.path;
	serve = b;
	host.activate(candidate.release);
	await live.getByText('Retry update').waitFor();
	assert.equal(documents, 2);
	assert.equal(await live.evaluate(() => window.__distributedReloadState.value), 'first');
	corrupt = undefined;
	await live.getByText('Retry update').click();
	await restored(live, 'first', 'Release two');
	assert.equal(downloads.filter(path => path === bad.path).length, 3, 'Bad response, refresh and user retry');
	downloads.length = 0;
	await sleeping.evaluate(() => window.dispatchEvent(new Event('online')));
	await restored(sleeping, 'second', 'Release two');
	assert.equal(documents, 4);
	assert.deepEqual(downloads, [], 'The second tab should reuse all staged immutable assets');
	assert.throws(() => host.activate(host.release));
	const verify = process.env.E2E_TEST_BEARER
		? await (await import('./production-command.mjs')).prepareCommand(browser, origin)
		: undefined;
	const rollback = await openProgramHost(first, 3);
	serve = a;
	host.activate(rollback.release);
	await sleeping.evaluate(() => window.dispatchEvent(new Event('online')));
	await Promise.all([restored(live, 'first', 'End to end'), restored(sleeping, 'second', 'End to end')]);
	await verify?.();
	assert.equal(documents, verify ? 10 : 6);
	console.log('Production reload passed with two builds, corrupt asset, retry, cache reuse, SSE, missed hint, tab state and rollback');
} finally {
	await browser?.close();
	server.closeAllConnections();
	server.close();
	await rm(scratch, { force: true, recursive: true });
}
