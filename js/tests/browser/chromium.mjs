/** A real browser (`BROWSER`, else Chromium) for the scripts beside this one, and the pages they open in it. */
import { createServer } from 'node:http';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import { build } from 'esbuild';

const kind = process.env.BROWSER ?? 'chromium';
const { [kind]: type } = createRequire(`${process.env.PLAYWRIGHT}/package.json`)('playwright-core');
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
/** Where the service, or a proxy before it, sends everybody instead of answering, how and when. */
export const moved = { to: undefined, status: 302, after: 0 };
const server = createServer((request, response) => {
	const [path, latency] = request.url.split('?');
	if (path === '/alive' && moved.to !== undefined) {
		const { to, status, after } = moved;
		return setTimeout(() => response.writeHead(status, { location: to }).end(), after);
	}
	if (path === '/alive' || path === '/v2') return setTimeout(() => response.end(), Number(latency));
	const script = path === '/page.js';
	response.setHeader('content-type', script ? 'text/javascript' : 'text/html');
	response.end(script ? outputFiles[0].text : '<script src="/page.js"></script>');
});
await new Promise((resolve) => server.listen(0, resolve));
export const url = `http://localhost:${server.address().port}/`;
const browser = await type.launch();
export const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

export async function open(context, options, queries = ['all'], prepare = () => undefined) {
	const page = await context.newPage();
	await prepare(page);
	await page.goto(url);
	await page.evaluate(([given, names]) => start(given, names), [options, queries]);
	return page;
}

/** Open a page whose requests fail as they do without a network. */
export const unconnected = (context, options, queries) =>
	open(context, options, queries, (page) =>
		page.route('**/alive*', (route) => route.abort('internetdisconnected'))
	);

export async function inContext(run) {
	const context = await browser.newContext();
	try {
		await run(context);
	} finally {
		await context.close();
	}
}

console.log(kind, browser.version());

export async function close() {
	await browser.close();
	server.close();
}
