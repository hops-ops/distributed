/**
 * The offline store in a real browser against the real Rust origin, whose start
 * `origin.mjs` explains. Fails if a rule does not hold.
 */
import assert from 'node:assert/strict';
import { until, wait, withOrigin } from './origin.mjs';

await withOrigin(async (world) => {
	const { browser, counts, sockets, tokenOf, url } = world;
	Object.assign(counts, { frames: 0, deltas: 0 });
	const network = (there) => {
		world.cuts = () => !there;
		world.drop();
	};
	const context = await browser.newContext();
	const visit = async (options) => {
		const page = await context.newPage();
		page.on('websocket', (socket) => socket.on('framereceived', ({ payload }) => {
			const { type, payload: frame } = JSON.parse(String(payload));
			if (type !== 'next') return;
			counts.frames += 1;
			if (!/"mode":"snapshot"/.test(JSON.stringify(frame))) counts.deltas += 1;
		}));
		await page.goto(url);
		await page.evaluate((given) => start(given), options);
		return page;
	};
	const shows = (page, text) => until(`the page shows ${text}`, async () => (await page.evaluate(() => shown())).includes(text));
	/** Commands need a session that the server has named. */
	const run = async (page, name, input) => {
		await until('the server names the user', async () => (await page.evaluate(() => state())).user !== undefined);
		await page.evaluate(([[model, verb], given]) => client.commands[model][verb](given), [name.split('.'), input]);
	};
	const disk = async (page) => JSON.stringify(await page.evaluate(() => disk()));

	const ada = await visit({ user: 'ada', token: tokenOf('ada') });
	await run(ada, 'todo.create', { title: 'ada private one' });
	await shows(ada, 'ada private one');
	await run(ada, 'chat.post', { room_id: 'lobby', body: 'ada says one' });
	await shows(ada, 'ada says one');
	for (const at of [2, 3]) await run(ada, 'todo.create', { title: `ada private ${at}` });
	await shows(ada, 'ada private 3');
	await until('the rows are on the disk', async () => /ada private 3/.test(await disk(ada)));
	console.log('ada, with a network:', await ada.evaluate(() => state()), counts);

	network(false);
	const away = await visit({ user: 'ada', token: tokenOf('ada') });
	await shows(away, 'ada private 3');
	assert.equal((await away.evaluate(() => state())).unconfirmed, true);
	const other = await visit({ user: 'bob', token: tokenOf('bob') });
	await wait(1500);
	assert.equal(await other.evaluate(() => shown()), '[{},{}]');
	assert.doesNotMatch(await other.evaluate(() => seen.join()), /private/);
	console.log('without one: ada sees her copy, bob nothing');

	network(true);
	await until("bob is answered, and ada's copy is gone", async () => !/private/.test(await disk(other)));
	await until('the page that was away is confirmed', async () => !(await away.evaluate(() => state())).unconfirmed);
	assert.doesNotMatch(await other.evaluate(() => seen.join()), /ada private/);
	console.log('with one again:', await away.evaluate(() => state()), await other.evaluate(() => state()));
	// Tabs of two users side by side do not take the copy from one another for ever.
	// A stream that lost its socket waits the longer the longer there was no network.
	await until('every page has its socket again', () => sockets.size === 3, 60_000);
	await wait(3000);
	const calm = { ...counts };
	await wait(10_000);
	assert.deepEqual([counts.posts, counts.sockets], [calm.posts, calm.sockets]);
	for (const page of [ada, away, other]) await page.close();
	const plain = await visit({ token: tokenOf('ada') });
	await shows(plain, 'ada private 3');
	await wait(3000);
	console.log('10 s with tabs of two users: no request, no socket; a page without a store:',
		counts.posts - calm.posts, 'requests,', counts.sockets - calm.sockets, 'sockets');
	await plain.close();

	// The token of a page is refused, and it is renewed for as long as a person takes to sign in.
	const again = await visit({ user: 'ada', token: tokenOf('ada') });
	await until('her rows are stored again', async () => /ada private 3/.test(await disk(again)));
	await again.close();
	network(false);
	const refused = await visit({ user: 'ada', token: tokenOf('ada', -4000), renews: true });
	await shows(refused, 'ada private 3');
	network(true);
	counts.statuses.length = 0;
	await refused.evaluate(() => void refresh());
	await until('the origin refuses the token', () => counts.statuses.includes(401));
	await wait(200);
	assert.doesNotMatch(await refused.evaluate(() => shown()), /ada private/, 'a refusal is an answer');
	await wait(5000);
	assert.doesNotMatch(await refused.evaluate(() => shown()), /ada private/, 'also while the token is renewed');
	console.log('after a 401, while the token is renewed:', await refused.evaluate(() => state()));
	await refused.evaluate((token) => ((window.token = token), window.renewed?.()), tokenOf('ada'));
	await until('the page is confirmed', async () => !(await refused.evaluate(() => state())).unconfirmed);

	// Sign-out, with a second tab open, and what is on the disk then.
	const second = await visit({ user: 'ada', token: tokenOf('ada') });
	await shows(second, 'ada private 3');
	await until('her rows are stored', async () => /ada private 3/.test(await disk(second)));
	await refused.evaluate(() => offline.signOut());
	await wait(1500);
	const left = await disk(refused);
	assert.doesNotMatch(left, /ada/);
	console.log('after signOut():', left, await second.evaluate(() => state()));
	await second.close();
	await refused.close();
	const bob = await visit({ user: 'bob', token: tokenOf('bob') });
	await run(bob, 'todo.create', { title: 'bob private one' });
	await until("bob's rows are stored", async () => /bob private one/.test(await disk(bob)));
	assert.doesNotMatch(await disk(bob), /ada private/);
	assert.doesNotMatch(await bob.evaluate(() => seen.join()), /ada private/);
	network(false);
	const late = await visit({ user: 'ada', token: tokenOf('ada') });
	await wait(1500);
	assert.equal(await late.evaluate(() => shown()), '[{},{}]');
	console.log('then bob:', await bob.evaluate(() => state()), 'and ada without a network sees nothing', counts);
});
