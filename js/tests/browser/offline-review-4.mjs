/**
 * The first finding of the fourth review, in a real Chromium with its own disk.
 * Bob's copy is on the disk; ada is signed in, and the application names her.
 * She turns to the tab, one of its requests is lost, and another is answered a
 * moment later. Fails if a row of bob's is ever on her screen.
 *
 *   npm run build && PLAYWRIGHT=<directory with node_modules/playwright-core> \
 *     node tests/browser/offline-review-4.mjs
 */
import assert from 'node:assert/strict';
import { close, inContext, open, wait } from './chromium.mjs';

const ROUNDS = Number(process.env.ROUNDS ?? 5);
const shown = {};
let bobs = 0;
try {
	for (const later of [0, 1, 2, 5, 10]) {
		for (let round = 0; round < ROUNDS; round += 1) {
			await inContext(async (context) => {
				await open(context, { user: 'bob', session: 'bob' }, ['count', 'all']);
				await wait(500);
				const page = await open(context, { user: 'ada', session: 'ada' }, ['count', 'all'], (page) =>
					page.addInitScript(() => {
						window.waiting = [];
						window.fetch = () =>
							new Promise((answer, lose) =>
								waiting.push({ answer, lose: () => lose(new TypeError('Failed to fetch')) })
							);
					})
				);
				await page.waitForFunction(() => window.waiting.length === 2);
				await page.evaluate(async (later) => {
					document.dispatchEvent(new Event('visibilitychange', { bubbles: true }));
					waiting[0].lose();
					await new Promise((resolve) => setTimeout(resolve, later));
					waiting[1].answer();
				}, later);
				await wait(500);
				const [screen, seen, state, disk] = await page.evaluate(async () => [
					shown(),
					[...window.seen],
					offline.get(),
					(await window.disk()).user
				]);
				assert.match(screen, /ada\/todos/, "ada's own rows are there");
				assert.equal(disk, 'ada');
				if (!seen.some((text) => text.includes('bob/'))) return;
				bobs += 1;
				shown[later] = (shown[later] ?? 0) + 1;
				if (bobs === 1) console.log('half a second later ada still sees', screen, state);
			});
		}
	}
	console.log(`bob's rows on ada's screen, of ${ROUNDS} rounds each, by ms between the two:`, shown);
	assert.equal(bobs, 0);
} finally {
	await close();
}
