/**
 * The offline copy in a real Chromium, for what the fake browser cannot show:
 * what a page that ends still writes, and tabs that do not respond. Not part of
 * `npm test`, for it needs a Playwright. Fails if a rule does not hold.
 *
 *   npm run build && PLAYWRIGHT=<directory with node_modules/playwright-core> \
 *     node tests/browser/offline-review.mjs
 */
import assert from 'node:assert/strict';
import { close, inContext, open, unconnected, url, wait } from './chromium.mjs';

try {
	await inContext(async (context) => {
		const page = await open(context, { user: 'ada', session: 'ada' });
		await wait(800);
		assert.equal((await page.evaluate(() => disk())).user, 'ada');
		await page.evaluate(async () => {
			await offline.signOut();
			open_('bob');
		});
		await wait(800);
		const { user, text } = await page.evaluate(() => disk());
		assert.equal(user, undefined);
		assert.doesNotMatch(text, /ada/);
		await page.close();
		const bob = await unconnected(context, { user: 'bob', session: 'bob' });
		await wait(300);
		assert.equal(await bob.evaluate(() => shown()), '[{}]');
	});
	console.log("ada signs out and bob is named, while the page has ada's session: nothing is stored");

	await inContext(async (context) => {
		const page = await open(context, { user: 'ada', session: 'ada' });
		await wait(500);
		await page.close();
		const again = await unconnected(context, { user: 'ada', session: 'ada' });
		await wait(300);
		assert.match(await again.evaluate(() => shown()), /ada\/todos/);
		assert.equal(await again.evaluate(() => offline.get().unconfirmed), true);
		const other = await unconnected(context, { user: 'ada', session: 'ada' }, []);
		await wait(300);
		await other.evaluate(() => offline.signOut());
		await wait(200);
		assert.equal(await again.evaluate(() => shown()), '[{}]');
	});
	console.log('a page opened again shows the copy, until ada signs out in another tab');

	// The second finding of the third review: bob is signed in, and the page names ada.
	for (const latency of [0, 300]) {
		await inContext(async (context) => {
			const page = await open(context, { user: 'ada', session: 'ada' });
			await wait(500);
			assert.equal((await page.evaluate(() => disk())).queries, 1);
			await page.close();
			const wrong = await open(context, { user: 'ada', session: 'bob', latency });
			await wait(latency + 700);
			const seen = await wrong.evaluate(() => [...window.seen]);
			assert.match(seen.at(-1), /bob\//);
			assert.deepEqual(seen.filter((text) => text.includes('ada/')), [], `latency ${latency} ms`);
			assert.equal(await wrong.evaluate(() => offline.get().reason), 'user-mismatch');
			assert.equal((await wrong.evaluate(() => disk())).user, 'bob');
		});
	}
	console.log('a page that names ada while bob is signed in shows nothing of hers, at 0 and 300 ms latency');

	// The browser knows by itself that there is no network, and that it is back.
	await inContext(async (context) => {
		await (await open(context, { user: 'ada', session: 'ada' })).waitForTimeout(500);
		const page = await context.newPage();
		await page.goto(url);
		await context.setOffline(true);
		await page.evaluate(() => start({ user: 'ada', session: 'ada', latency: 300 }, ['all']));
		await wait(300);
		assert.match(await page.evaluate(() => shown()), /ada\/todos/);
		assert.equal(await page.evaluate(() => offline.get().unconfirmed), true);
		await context.setOffline(false);
		await wait(3_000);
		assert.deepEqual(await page.evaluate(() => offline.get()), { status: 'on', unconfirmed: false });
	});
	console.log('without a network the copy is shown, and with it the answer');

	// A page that ends while it still writes may lose what it wrote, which takes a busy
	// machine longer now and then, but not three times.
	for (const after of [150, 300]) {
		let stored = 0;
		for (let visit = 0; visit < 3 && stored !== 1; visit += 1) await inContext(async (context) => {
			const page = await open(context, { user: 'ada', session: 'ada' });
			await page.waitForFunction(() => shown().includes('ada/todos'), null, { polling: 5 });
			await wait(after);
			await page.goto(`${url}other`);
			await wait(500);
			stored = (await page.evaluate(() => disk())).queries;
		});
		assert.equal(stored, 1, `left ${after} ms after`);
	}
	console.log('a page left 150 ms and 300 ms after its answer has stored it');

	await inContext(async (context) => {
		const stuck = await open(context, { user: 'ada', session: 'ada' }, []);
		await wait(300);
		const session = await context.newCDPSession(stuck);
		await session.send('Debugger.enable');
		await stuck.evaluate(() => void setInterval(() => undefined, 50));
		await session.send('Debugger.pause');
		await wait(200);
		const page = await open(context, { user: 'ada', session: 'ada' });
		await wait(1000);
		assert.equal((await page.evaluate(() => disk())).queries, 1);
		assert.equal((await page.evaluate(() => offline.get())).status, 'on');
	});
	console.log('a tab whose main thread is paused keeps no other from storing');
} finally {
	await close();
}
