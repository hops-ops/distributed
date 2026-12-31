/**
 * The offline copy in a real Chromium, for what the fake browser cannot show:
 * what a page that ends still writes, and tabs that do not respond. Not part of
 * `npm test`, for it needs a Playwright. Fails if a rule does not hold.
 *
 *   npm run build && PLAYWRIGHT=<directory with node_modules/playwright-core> \
 *     node tests/browser/offline-review.mjs
 */
import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import { build } from 'esbuild';

const { chromium } = createRequire(`${process.env.PLAYWRIGHT}/package.json`)('playwright-core');
const { outputFiles } = await build({
	entryPoints: [fileURLToPath(new URL('./offline-review-page.mjs', import.meta.url))],
	bundle: true,
	format: 'iife',
	platform: 'browser',
	write: false,
	// The fixtures use Node only for the fake browser, which is not used here.
	plugins: [
		{
			name: 'no-node',
			setup(within) {
				within.onResolve({ filter: /^node:/ }, () => ({ path: 'node', namespace: 'none' }));
				within.onLoad({ filter: /.*/, namespace: 'none' }, () => ({ contents: 'module.exports = {}' }));
			}
		}
	]
});
const server = createServer((request, response) => {
	const script = request.url === '/page.js';
	response.setHeader('content-type', script ? 'text/javascript' : 'text/html');
	response.end(script ? outputFiles[0].text : '<script src="/page.js"></script>');
});
await new Promise((resolve) => server.listen(0, resolve));
const url = `http://localhost:${server.address().port}/`;
const browser = await chromium.launch();
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

async function open(context, options, queries = ['all']) {
	const page = await context.newPage();
	await page.goto(url);
	await page.evaluate(([given, names]) => start(given, names), [options, queries]);
	return page;
}

async function inContext(run) {
	const context = await browser.newContext();
	try {
		await run(context);
	} finally {
		await context.close();
	}
}

console.log('Chromium', browser.version());

try {
	await inContext(async (context) => {
		const page = await open(context, { user: 'ada', session: 'ada' });
		await wait(800);
		assert.equal((await page.evaluate(() => disk())).user, 'ada');
		await page.evaluate(async () => {
			await offline.signOut();
			open_('bob');
		});
		await wait(800);
		const { user, text } = await page.evaluate(() => disk());
		assert.equal(user, undefined);
		assert.doesNotMatch(text, /ada/);
		await page.close();
		const bob = await open(context, { user: 'bob', session: 'bob', online: false });
		await wait(300);
		assert.equal(await bob.evaluate(() => shown()), '[{}]');
	});
	console.log("ada signs out and bob is named, while the page has ada's session: nothing is stored");

	await inContext(async (context) => {
		const page = await open(context, { user: 'ada', session: 'ada' });
		await wait(500);
		await page.close();
		const again = await open(context, { user: 'ada', session: 'ada', online: false });
		await wait(300);
		assert.match(await again.evaluate(() => shown()), /ada\/todos/);
		assert.equal(await again.evaluate(() => offline.get().unconfirmed), true);
		const other = await open(context, { user: 'ada', session: 'ada', online: false }, []);
		await wait(300);
		await other.evaluate(() => offline.signOut());
		await wait(200);
		assert.equal(await again.evaluate(() => shown()), '[{}]');
	});
	console.log('a page opened again shows the copy, until ada signs out in another tab');

	// A page that ends while it still writes may lose what it wrote.
	for (const after of [150, 300]) {
		await inContext(async (context) => {
			const page = await open(context, { user: 'ada', session: 'ada' });
			await page.waitForFunction(() => shown().includes('ada/todos'), null, { polling: 5 });
			await wait(after);
			await page.goto(`${url}other`);
			await wait(500);
			assert.equal((await page.evaluate(() => disk())).queries, 1, `left ${after} ms after`);
		});
	}
	console.log('a page left 150 ms and 300 ms after its answer has stored it');

	await inContext(async (context) => {
		const stuck = await open(context, { user: 'ada', session: 'ada' }, []);
		await wait(300);
		const session = await context.newCDPSession(stuck);
		await session.send('Debugger.enable');
		await stuck.evaluate(() => void setInterval(() => undefined, 50));
		await session.send('Debugger.pause');
		await wait(200);
		const page = await open(context, { user: 'ada', session: 'ada' });
		await wait(1000);
		assert.equal((await page.evaluate(() => disk())).queries, 1);
		assert.equal((await page.evaluate(() => offline.get())).status, 'on');
	});
	console.log('a tab whose main thread is paused keeps no other from storing');
} finally {
	await browser.close();
	server.close();
}
