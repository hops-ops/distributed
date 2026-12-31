/**
 * Two findings of the fourth review, in a real Chromium with its own disk. Not
 * part of `npm test`.
 *
 * Finding 3. A proxy in front of the service answers a session that has ended with a
 * redirect to the sign-in page of another origin, as such proxies do. A `fetch`
 * that follows it may not read it, and rejects as it does without a network.
 * Fails if the copy is then on the screen, or stays on the disk.
 *
 * Finding 1. Bob's copy is on the disk; ada is signed in, and the application names her.
 * She turns to the tab, one of its requests is lost, and another is answered a
 * moment later. Fails if a row of bob's is ever on her screen.
 *
 *   npm run build && PLAYWRIGHT=<directory with node_modules/playwright-core> \
 *     node tests/browser/offline-review-4.mjs
 */
import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { close, inContext, moved, open, wait } from './chromium.mjs';

const ROUNDS = Number(process.env.ROUNDS ?? 5);
const shown = {};
const failed = [];
let bobs = 0;
/** Another origin, for it has another port. */
let visits = 0;
const provider = createServer((_, response) => {
	visits += 1;
	response.end('Sign in');
});
await new Promise((resolve) => provider.listen(0, resolve));
const signIn = `http://localhost:${provider.address().port}/sign-in`;
try {
	await inContext(async (context) => {
		await open(context, { user: 'ada', session: 'ada' });
		await wait(500);
		moved.to = signIn;
		const page = await open(context, { user: 'ada', session: null });
		await wait(500);
		const visited = visits;
		const [seen, state, why, disk] = await page.evaluate(async () => [
			[...window.seen],
			offline.get(),
			await fetch('/alive?0').catch(({ name, message }) => `${name}: ${message}`),
			await window.disk()
		]);
		moved.to = undefined;
		console.log('redirected to a sign-in page of another origin:', seen, state, disk);
		console.log(`a fetch that follows says: ${why}`);
		assert.ok(visits > visited, 'which gets as far as the sign-in page');
		if (visited > 0) failed.push('the client went to the sign-in page');
		if (seen.some((text) => text.includes('ada/'))) {
			failed.push('the copy is on the screen of a page with a network');
		}
		if (disk.user !== undefined || disk.queries > 0) failed.push('the copy of an ended session stays');
	});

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
					waiting[1].answer(new Response('{}'));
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
	if (bobs > 0) failed.push("a row of bob's is on ada's screen");
	assert.deepEqual(failed, []);
} finally {
	provider.close();
	await close();
}
