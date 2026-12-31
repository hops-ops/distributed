/**
 * What a page shows while the browser itself takes its requests back: a slow
 * navigation has begun, or somebody pressed "stop". The network works all the
 * time, so nothing of the copy may be on the screen. Not part of `npm test`.
 *
 * It fails for now, which is finding 3 of `offline-review-6.test.mjs`: WebKit
 * rejects what is under way as the navigation begins, and every browser at
 * `stop()`, with the `TypeError` of a missing network.
 *
 *   npm run build && PLAYWRIGHT=<directory with node_modules/playwright-core> \
 *     BROWSER=webkit node tests/browser/offline-navigation.mjs
 */
import { close, inContext, open, url, wait } from './chromium.mjs';

const LATENCY = 1000;
let found = 0;
try {
	for (const [name, begin] of [
		['a navigation to a page that takes 6 s', () => void (location.href = '/alive?6000')],
		['window.stop()', () => window.stop()]
	]) {
		await inContext(async (context) => {
			const before = await open(context, { user: 'ada', session: 'ada' });
			await wait(800);
			await before.close();
			const page = await open(context, { user: 'ada', session: 'ada', latency: LATENCY });
			await page.evaluate(() => {
				// The next page cannot be asked what this one showed.
				const log = { copy: 0, errors: [] };
				let last = performance.now();
				setInterval(() => {
					const now = performance.now();
					if (offline.get().unconfirmed && shown().includes('ada/')) {
						log.copy += now - last;
						log.errors = errors();
					}
					last = now;
					localStorage.setItem('log', JSON.stringify(log));
				}, 20);
			});
			await wait(LATENCY / 4);
			await page.evaluate(begin);
			await wait(8000);
			const reader = await context.newPage();
			await reader.goto(url);
			const { copy, errors } = JSON.parse(await reader.evaluate(() => localStorage.getItem('log')));
			if (copy > 0) found += 1;
			console.log(`${name}: ${copy > 0 ? `the copy was on the screen for ${Math.round(copy)} ms (${errors})` : 'nothing of the copy'}`);
		});
	}
} finally {
	await close();
}
if (found > 0) process.exitCode = 1;
