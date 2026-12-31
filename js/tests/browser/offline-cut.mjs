/**
 * A service that can be reached, behind a proxy that sends the status of every
 * answer and breaks its body off. How often does a page ask, and does the copy
 * come and go? Not part of `npm test`.
 *
 * It fails for now, which is finding 1 of `offline-review-7.test.mjs`: with two
 * queries on the page it asks some thirty times a second.
 *
 *   npm run build && PLAYWRIGHT=<directory with node_modules/playwright-core> \
 *     [BROWSER=webkit] [HOW_LONG=<seconds>] node tests/browser/offline-cut.mjs
 */
import { createServer } from 'node:http';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import { build } from 'esbuild';
import { Service } from '../fixtures/offline-world.mjs';

const SECONDS = Number(process.env.HOW_LONG ?? 20);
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
const service = new Service();
let cutting = false;
let requests = 0;
const server = createServer(async (request, response) => {
	if (request.url !== '/graphql') {
		const script = request.url === '/page.js';
		response.setHeader('content-type', script ? 'text/javascript' : 'text/html');
		return response.end(script ? outputFiles[0].text : '<script src="/page.js"></script>');
	}
	let text = '';
	for await (const chunk of request) text += chunk;
	requests += 1;
	const query = /^\w+ (\w+)/.exec(JSON.parse(text).query)[1];
	const answer = JSON.stringify(service.answer('ada', query));
	response.writeHead(200, { 'content-type': 'application/json', 'content-length': Buffer.byteLength(answer) });
	if (!cutting) return response.end(answer);
	response.write(answer.slice(0, answer.length / 2));
	// The larger the answer, the later: no two break off at the same moment.
	await wait(20 + answer.length / 40);
	response.destroy();
});
await new Promise((resolve) => server.listen(0, resolve));
const url = `http://localhost:${server.address().port}/`;
const browser = await type.launch();
console.log(kind, browser.version());
let failed = false;
try {
	for (const queries of [['all'], ['all', 'notes'], ['all', 'notes', 'count']]) {
		for (const offline of [false, true]) {
			const context = await browser.newContext();
			cutting = false;
			const before = await context.newPage();
			await before.goto(url);
			await before.evaluate((names) => start(names), queries);
			await wait(800);
			await before.close();
			[cutting, requests] = [true, 0];
			const page = await context.newPage();
			await page.goto(url);
			await page.evaluate(([names, store]) => start(names, store), [queries, offline]);
			await wait(SECONDS * 1000);
			const changes = await page.evaluate(() => window.changes);
			console.log(`${queries}, ${offline ? 'with' : 'without'} a store: ${requests} requests in ${SECONDS} s, the copy came or went ${changes} times`);
			// After 2 s, 4 s and 8 s, and once as the copy comes.
			if (requests > 6 * queries.length) failed = true;
			await context.close();
		}
	}
} finally {
	await browser.close();
	server.close();
}
if (failed) process.exitCode = 1;
