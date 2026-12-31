/**
 * Pages of a real Chromium that open, save and sign out at the same moment, in
 * whatever order it lets them. Fails if two users' rows meet, or if a copy
 * outlives its sign-out.
 *
 *   npm run build && PLAYWRIGHT=<directory with node_modules/playwright-core> \
 *     ROUNDS=12 node tests/browser/offline-race.mjs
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
const rounds = Number(process.env.ROUNDS ?? 15);
const read = (page) => page.evaluate(() => disk());
let kept = 0;
try {
	// ada and bob open tabs at the same moment, over and over.
	for (let round = 0; round < rounds; round += 1) {
		await inContext(async (context) => {
			const tabs = await Promise.all(['ada', 'bob', 'ada', 'bob'].map(async (user, at) => {
				const page = await context.newPage();
				await page.goto(url);
				return { page, user, at };
			}));
			await Promise.all(tabs.map(({ page, user, at }) =>
				page.evaluate(async ([user, wait]) => {
					await new Promise((r) => setTimeout(r, wait));
					start({ user, session: user }, ['all', 'open', 'count']);
				}, [user, (round * 7 * at) % 40])));
			await wait(900);
			const { user, queries, text } = await read(tabs[0].page);
			if (user !== undefined) {
				const other = user === 'ada' ? 'bob' : 'ada';
				assert.ok(!text.includes(`${other}/`), `round ${round}: ${other}'s rows in ${user}'s copy`);
				kept += queries;
			}
			for (const { page, user: whose } of tabs) {
				const shown = await page.evaluate(() => shown());
				assert.ok(!shown.includes(whose === 'ada' ? 'bob/' : 'ada/'), 'a row of the other user on the screen');
			}
		});
	}
	console.log(`four tabs of two users at once, ${rounds} times: one owner, only their rows (${kept} queries kept)`);

	// Every tab of ada named her before ada signed out in the first one.
	const outcomes = [];
	for (let round = 0; round < rounds * 2; round += 1) {
		await inContext(async (context) => {
			const first = await open(context, { user: 'ada', session: 'ada' });
			const tabs = await Promise.all([0, 1, 2].map(async () => {
				const page = await context.newPage();
				await page.goto(url);
				return page;
			}));
			await wait(250);
			const at = Date.now() + 150;
			const times = await Promise.all([
				...tabs.map((page) => page.evaluate(async (at) => {
					while (Date.now() < at) await new Promise((r) => setTimeout(r, 0));
					start({ user: 'ada', session: 'ada' }, ['all', 'open']);
					return performance.timeOrigin + performance.now();
				}, at)),
				first.evaluate(async (at) => {
					while (Date.now() < at) await new Promise((r) => setTimeout(r, 0));
					const called = performance.timeOrigin + performance.now();
					await offline.signOut();
					return called;
				}, at + 4 + (round % 12))
			]);
			await wait(900);
			const { user, queries } = await read(first);
			const out = times.pop();
			outcomes.push({ namedBefore: times.every((time) => time < out), left: user !== undefined, queries });
		});
	}
	const fair = outcomes.filter(({ namedBefore }) => namedBefore);
	const left = fair.filter(({ left }) => left).length;
	console.log(
		`sign-out after three tabs named ada: ${fair.length} of ${outcomes.length} rounds, ` +
			`the copy was there again in ${left} (${fair.filter(({ queries }) => queries > 0).length} with rows)`
	);
	assert.ok(fair.length > 0, 'no round in which the sign-out came last');
	assert.equal(left, 0, 'a copy outlived its sign-out');
} finally {
	await browser.close();
	server.close();
}
