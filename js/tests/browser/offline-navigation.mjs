/**
 * What a page shows while the browser itself takes its requests back: a slow
 * navigation has begun, or somebody pressed "stop". The network works all the
 * time. Not part of `npm test`.
 *
 * WebKit rejects what is under way, and whatever is sent then, as a navigation
 * begins, and every browser what is under way at `stop()`, with the `TypeError` of
 * a missing network. Nothing of the copy may be on the screen for a navigation,
 * also if it comes to nothing. Of `stop()` a page is not told, so there the copy
 * is on the screen until the next answer: a limit that the README states. It is
 * reported, and fails if it lasts longer than that.
 *
 *   npm run build && PLAYWRIGHT=<directory with node_modules/playwright-core> \
 *     BROWSER=webkit node tests/browser/offline-navigation.mjs
 */
import { close, inContext, open, url, wait } from './chromium.mjs';

const LATENCY = 1000;
/** When a page asks for the first time for what it lost. */
const ASKED = 2000;
const away = () => void (location.href = '/alive?6000');
const failures = [];
try {
	for (const { name, begin, limit = 0, stays = true } of [
		{ name: 'a navigation to a page that takes 6 s', begin: away, stays: false },
		{
			name: 'one that is stopped after a second',
			begin: () => {
				location.href = '/alive?6000';
				setTimeout(() => window.stop(), 1000);
			}
		},
		{ name: 'window.stop()', begin: () => window.stop(), limit: ASKED + 1.5 * LATENCY }
	]) {
		await inContext(async (context) => {
			const before = await open(context, { user: 'ada', session: 'ada' });
			await wait(800);
			await before.close();
			const page = await open(context, { user: 'ada', session: 'ada', latency: LATENCY });
			await page.evaluate(() => {
				// The next page cannot be asked what this one showed.
				const log = { copy: 0, errors: [], answered: false };
				let last = performance.now();
				setInterval(() => {
					const now = performance.now();
					const rows = shown().includes('ada/');
					if (offline.get().unconfirmed && rows) {
						log.copy += now - last;
						log.errors = errors();
					}
					log.answered = rows && !offline.get().unconfirmed;
					last = now;
					localStorage.setItem('log', JSON.stringify(log));
				}, 20);
			});
			await wait(LATENCY / 4);
			await page.evaluate(begin);
			await wait(8000);
			const reader = await context.newPage();
			await reader.goto(url);
			const { copy, errors, answered } = JSON.parse(
				await reader.evaluate(() => localStorage.getItem('log'))
			);
			const said =
				copy > 0
					? `the copy was on the screen for ${Math.round(copy)} ms (${errors})`
					: 'nothing of the copy';
			console.log(`${name}: ${said}${limit > 0 && copy <= limit ? ', a stated limit' : ''}`);
			if (copy > limit) failures.push(`${name}: ${said}`);
			if (stays && !answered) failures.push(`${name}: the answer of the server never came`);
		});
	}
} finally {
	await close();
}
if (failures.length > 0) {
	console.error(`FAILED\n${failures.join('\n')}`);
	process.exitCode = 1;
}
