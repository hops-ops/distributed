/**
 * How often a page asks, if
 *
 * - its queries are live, their stream answers at once, and each HTTP request is lost
 *   some time after that (finding 1 of `offline-review-8.test.mjs`), or
 * - there is no network, and the page shows another view while `unconfirmed` (finding 2),
 *   or opens its store anew (finding 1 of `offline-review-9.test.mjs`), or
 * - one query gets a 503 and the others are lost (finding 3 there)?
 *
 * It did in rounds eight and nine: every two seconds, and without a pause. Not part of
 * `npm test`.
 *
 *   npm run build && PLAYWRIGHT=<directory with node_modules/playwright-core> \
 *     [BROWSER=webkit] [HOW_LONG=<seconds>] node tests/browser/offline-review-8.mjs
 */
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import { build } from 'esbuild';
import { startGraphqlServer } from '../fixtures/graphql-ws-server.mjs';
import { liveFrame } from '../fixtures/offline-client.mjs';
import { Service } from '../fixtures/offline-world.mjs';

const SECONDS = Number(process.env.HOW_LONG ?? 60);
/** When a query that is lost is asked for, if jitter takes from each pause all it can. */
const ALLOWED = [0, 1, 3, 7, 15, 31, 61].filter((at) => at <= SECONDS).length;
/** How long a request is on its way before it is lost. */
const LATE = [150, 1_000, 10_000, 30_000];
const QUERIES = ['all', 'notes', 'count'];
const kind = process.env.BROWSER ?? 'chromium';
const { [kind]: type } = createRequire(`${process.env.PLAYWRIGHT}/package.json`)('playwright-core');
const none = {
	name: 'no-node',
	setup(within) {
		within.onResolve({ filter: /^node:/ }, () => ({ path: 'node', namespace: 'none' }));
		within.onLoad({ filter: /.*/, namespace: 'none' }, () => ({ contents: 'module.exports = {}' }));
	}
};
const { outputFiles } = await build({
	entryPoints: [fileURLToPath(new URL('./offline-review-8-page.mjs', import.meta.url))],
	bundle: true, format: 'iife', platform: 'browser', write: false, plugins: [none]
});
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const named = (document) => /^\w+ (\w+)/.exec(document)[1];
const service = new Service();
const get = ({ url }) =>
	url === '/page.js'
		? ['text/javascript', outputFiles[0].text]
		: ['text/html', '<script src="/page.js"></script>'];
const report = (fine, what) => {
	if (!fine) process.exitCode = 1;
	console.log(fine ? 'ok    ' : 'FAILED', what);
};

async function streams(browser, late, offline) {
	const server = await startGraphqlServer({
		get,
		http: async () => {
			await wait(late);
			throw new Error('lost');
		}
	});
	let subscriptions = 0;
	const live = await startGraphqlServer({
		notify: () => {
			for (const socket of live?.sockets ?? []) {
				if (socket.closed || socket.received.length === 0) continue;
				if (socket.answered === undefined) socket.send({ type: 'connection_ack' });
				socket.answered ??= new Set();
				for (const { id, payload } of socket.subscriptions) {
					if (socket.answered.has(id)) continue;
					socket.answered.add(id);
					subscriptions += 1;
					const next = liveFrame(service.answer('ada', named(payload.query)), 1);
					socket.send({ type: 'next', id, payload: next });
				}
			}
		}
	});
	const context = await browser.newContext();
	const page = await context.newPage();
	await page.goto(`http://127.0.0.1:${server.port}/`);
	await page.evaluate(([names, options]) => start(names, options), [
		QUERIES,
		{ offline, live: true, socketPort: live.port }
	]);
	await wait(SECONDS * 1_000);
	const asked = await page.evaluate(() => window.asked);
	await context.close();
	await Promise.all([server.stop(), live.stop()]);
	// Once more, if the first frame was later than the first turn, or than the requests were lost.
	const most = QUERIES.length * 2;
	report(
		asked <= most && subscriptions >= QUERIES.length && subscriptions <= (offline ? most : QUERIES.length),
		`${QUERIES.length} live queries, requests lost after ${late} ms, ${offline ? 'with' : 'without'} a store: ` +
			`${asked} requests and ${subscriptions} subscriptions in ${SECONDS} s`
	);
}

/** What the page shows while `unconfirmed`. */
const VIEWS = {
	none: 'one view',
	same: 'another view of the same queries beside the copy',
	away: 'a view without a query beside the copy',
	anew: 'an effect that opens the store and reads `unconfirmed`'
};

/** `some`: there is a network, and the server has a 503 for one query, and loses the others. */
async function views(browser, swaps, some = false) {
	let losing = false;
	const server = await startGraphqlServer({
		get,
		http: ({ query }, response) => {
			if (!losing) return service.answer('ada', named(query));
			if (named(query) !== 'external') throw new Error('lost');
			response.writeHead(503).end();
			return new Promise(() => undefined);
		}
	});
	const context = await browser.newContext();
	const before = await context.newPage();
	await before.goto(`http://127.0.0.1:${server.port}/`);
	await before.evaluate((names) => start(names), QUERIES);
	const stored = () =>
		new Promise((resolve) => {
			const open = indexedDB.open('distributed-offline:');
			open.onsuccess = () => {
				const rows = open.result.transaction('queries').objectStore('queries').count();
				rows.onsuccess = () => resolve(rows.result);
				open.result.close();
			};
		});
	while ((await before.evaluate(stored)) < QUERIES.length) await wait(50);
	await before.close();
	const page = await context.newPage();
	await page.goto(`http://127.0.0.1:${server.port}/`);
	losing = some;
	if (!some) await context.setOffline(true);
	const names = some ? [...QUERIES, 'external'] : QUERIES;
	await page.evaluate(([names, options]) => start(names, options), [names, { swaps }]);
	await wait(SECONDS * 1_000);
	const { each, stores, copied } = await page.evaluate(() => ({ each, stores, copied }));
	await context.close();
	await server.stop();
	const asked = QUERIES.map((query) => each[query]);
	// What is under way as a store is opened anew is sent once more.
	const most = ALLOWED + Number(swaps === 'anew');
	report(
		Math.max(...asked) <= most && copied,
		`${some ? `a 503 for one query (asked for ${each.external} times) and no answer for the others` : 'no network'}, ` +
			`${VIEWS[swaps]}: ${asked} requests in ${SECONDS} s${swaps === 'anew' ? `, and ${stores} stores` : ''}`
	);
}

const browser = await type.launch();
console.log(kind, browser.version());
try {
	await Promise.all([
		...LATE.flatMap((late) => [false, true].map((offline) => streams(browser, late, offline))),
		...[false, true].flatMap((some) => Object.keys(VIEWS).map((swaps) => views(browser, swaps, some)))
	]);
} finally {
	await browser.close();
}
