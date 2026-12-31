/**
 * Review of the offline copy (PR #623) in a real Chromium. Not part of
 * `npm test`: it needs a Playwright, and prints what happened.
 *
 *   npm run build && PLAYWRIGHT=<directory with node_modules/playwright-core> \
 *     node tests/browser/offline-review.mjs
 */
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

console.log("\n1. ada signs out, bob is named, the page still has ada's session");
await inContext(async (context) => {
	const page = await open(context, { user: 'ada', session: 'ada' });
	await wait(800);
	await page.evaluate(async () => {
		await offline.signOut();
		open_('bob');
	});
	await wait(800);
	const { user, text } = await page.evaluate(() => disk());
	console.log(`   on disk as ${user}'s, with ada's rows: ${text.includes('ada/todos')}`);
	await page.close();
	const bob = await open(context, { user: 'bob', session: 'bob', online: false });
	await wait(300);
	console.log('   bob sees without a network:', await bob.evaluate(() => shown()));
});

console.log('\n5. a page that is left soon after its answer');
for (const after of [300, 800]) {
	await inContext(async (context) => {
		const page = await open(context, { user: 'ada', session: 'ada' });
		await wait(after);
		await page.goto(`${url}other`);
		await wait(500);
		console.log(`   left after ${after} ms: queries stored`, (await page.evaluate(() => disk())).queries);
	});
}

console.log('\n5. the tab with the lock does not respond (its main thread is paused)');
for (const paused of [false, true]) {
	await inContext(async (context) => {
		const writer = await open(context, { user: 'ada', session: 'ada' }, []);
		await wait(300);
		if (paused) {
			const session = await context.newCDPSession(writer);
			await session.send('Debugger.enable');
			await writer.evaluate(() => void setInterval(() => undefined, 50));
			await session.send('Debugger.pause');
			await wait(200);
		}
		const page = await open(context, { user: 'ada', session: 'ada' });
		await wait(3000);
		const { queries } = await page.evaluate(() => disk());
		const { status } = await page.evaluate(() => offline.get());
		console.log(`   paused ${paused}: queries stored ${queries}, the app is told "${status}"`);
	});
}

await browser.close();
server.close();
