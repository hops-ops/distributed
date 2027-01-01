/**
 * How often does a page ask, and does the copy come and go, if
 *
 * - a proxy sends the status of every answer and breaks its body off, or
 * - every request is lost while a WebSocket goes on answering a live query?
 *
 * With 2, 5 and 50 queries on the page, with and without a store. It fails if
 * a query is asked for more often than its schedule says, six times in a minute
 * with the most jitter, or the live query more than twice, or if the copy comes
 * more than once. Not part of `npm test`.
 *
 *   npm run build && PLAYWRIGHT=<directory with node_modules/playwright-core> \
 *     [BROWSER=webkit] [HOW_LONG=<seconds>] node tests/browser/offline-cut.mjs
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
/** What the address of the page ends in whose requests are lost. */
const LOST = '?lost';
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
	entryPoints: [fileURLToPath(new URL('./offline-cut-page.mjs', import.meta.url))],
	bundle: true, format: 'iife', platform: 'browser', write: false, plugins: [none]
});
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const named = (document) => /^\w+ (\w+)/.exec(document)[1];

/** One page of `many` queries on one server, and what came of it. */
async function visit(browser, { live, many, offline }) {
	const queries = Array.from({ length: many }, (_, at) => `open${at + 1}`);
	const service = new Service();
	let requests = 0;
	/** For the live query. */
	let besides = 0;
	const server = await startGraphqlServer({
		get: ({ url }) =>
			url === '/page.js'
				? ['text/javascript', outputFiles[0].text]
				: ['text/html', '<script src="/page.js"></script>'],
		http: async ({ query }, response) => {
			// A browser sends once more what it lost on a connection that it had used before.
			response.shouldKeepAlive = false;
			const name = named(query);
			const answer = service.answer('ada', name);
			// The page before this one may still ask as it is closed: that is not counted.
			if (!response.req.headers.referer.endsWith(LOST)) return answer;
			if (name === 'count') besides += 1;
			else requests += 1;
			if (live) throw new Error('lost');
			const text = JSON.stringify(answer);
			response.writeHead(200, { 'content-length': Buffer.byteLength(text) });
			response.write(text.slice(0, text.length / 2));
			// No two break off at the same moment.
			await wait(20 + 7 * (requests % 13));
			throw new Error('cut');
		}
	});
	// Elsewhere, for WebKit loses a socket that is opening with every request that is
	// lost on the way to the same server.
	let number = 0;
	const push = (socket, { id, payload }) => {
		const next = liveFrame(service.answer('ada', named(payload.query)), (number += 1));
		socket.send({ type: 'next', id, payload: next });
	};
	const streams = await startGraphqlServer({
		notify: () => {
			for (const socket of streams?.sockets ?? []) {
				if (socket.closed || socket.received.length === 0) continue;
				if (socket.begun === undefined) socket.send({ type: 'connection_ack' });
				socket.begun ??= new Set();
				// Each stream begins with a frame, at once.
				for (const one of socket.subscriptions) {
					if (socket.begun.has(one.id)) continue;
					socket.begun.add(one.id);
					push(socket, one);
				}
			}
		}
	});
	const frames = setInterval(() => {
		for (const socket of streams.sockets) {
			if (!socket.closed) for (const one of socket.subscriptions) push(socket, one);
		}
	}, 1_000);
	const context = await browser.newContext();
	try {
		const url = `http://127.0.0.1:${server.port}/`;
		const before = await context.newPage();
		await before.goto(url);
		await before.evaluate((names) => start(names), queries);
		await before.waitForFunction(() => window.watches.every((watch) => watch.get().complete));
		// Not `waitForFunction`, which takes a promise for a yes.
		const stored = () =>
			new Promise((resolve) => {
				const open = indexedDB.open('distributed-offline:');
				open.onsuccess = () => {
					const rows = open.result.transaction('queries').objectStore('queries').count();
					rows.onsuccess = () => resolve(rows.result);
					open.result.close();
				};
			});
		while ((await before.evaluate(stored)) < many) await wait(50);
		await before.close();
		const page = await context.newPage();
		await page.goto(url + LOST);
		await page.evaluate(([names, options]) => start(names, options), [
			queries,
			{ offline, live, socketPort: streams.port }
		]);
		await wait(SECONDS * 1_000);
		const { changes, answered } = await page.evaluate(() => ({
			changes: window.changes,
			answered: window.count?.get().complete
		}));
		return { requests, besides, changes, answered };
	} finally {
		clearInterval(frames);
		await context.close();
		await Promise.all([server.stop(), streams.stop()]);
	}
}

const browser = await type.launch();
console.log(kind, browser.version());
try {
	const cases = [false, true].flatMap((live) =>
		[2, 5, 50].flatMap((many) => [false, true].map((offline) => ({ live, many, offline })))
	);
	await Promise.all(
		cases.map(async (each) => {
			const { live, many, offline } = each;
			const { requests, besides, changes, answered } = await visit(browser, each);
			const network = live ? 'requests lost, a socket answers' : 'every answer cut off';
			const fine =
				requests >= many &&
				requests <= many * (offline ? ALLOWED : 1) &&
				besides <= (offline ? 2 : 1) &&
				changes <= 2 &&
				(!live || answered === true);
			if (!fine) process.exitCode = 1;
			console.log(
				`${fine ? 'ok    ' : 'FAILED'} ${network}, ${many} queries, ${offline ? 'with' : 'without'} a store: ` +
					`${requests} requests${live ? ` and ${besides} for the live query` : ''} in ${SECONDS} s, the copy came or went ${changes} times`
			);
		})
	);
} finally {
	await browser.close();
}
