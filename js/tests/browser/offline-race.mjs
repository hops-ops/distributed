/**
 * Pages of a real Chromium that open, save and sign out at the same moment, in
 * whatever order it lets them, with a slow disk and clocks that disagree. Fails
 * if two users' rows meet, or if a copy outlives its sign-out.
 *
 *   npm run build && PLAYWRIGHT=<directory with node_modules/playwright-core> \
 *     ROUNDS=12 node tests/browser/offline-race.mjs
 */
import assert from 'node:assert/strict';
import { close, inContext, open, url, wait } from './chromium.mjs';

const rounds = Number(process.env.ROUNDS ?? 15);
const read = (page) => page.evaluate(() => disk());
let kept = 0;
try {
	// ada and bob open tabs at the same moment, over and over.
	for (let round = 0; round < rounds; round += 1) {
		await inContext(async (context) => {
			const tabs = await Promise.all(['ada', 'bob', 'ada', 'bob'].map(async (user, at) => {
				const page = await context.newPage();
				await page.goto(url);
				return { page, user, at };
			}));
			await Promise.all(tabs.map(({ page, user, at }) =>
				page.evaluate(async ([user, wait]) => {
					await new Promise((r) => setTimeout(r, wait));
					start({ user, session: user }, ['all', 'open', 'count']);
				}, [user, (round * 7 * at) % 40])));
			await wait(900);
			const { user, queries, text } = await read(tabs[0].page);
			if (user !== undefined) {
				const other = user === 'ada' ? 'bob' : 'ada';
				assert.ok(!text.includes(`${other}/`), `round ${round}: ${other}'s rows in ${user}'s copy`);
				kept += queries;
			}
			for (const { page, user: whose } of tabs) {
				const shown = await page.evaluate(() => shown());
				assert.ok(!shown.includes(whose === 'ada' ? 'bob/' : 'ada/'), 'a row of the other user on the screen');
			}
		});
	}
	console.log(`four tabs of two users at once, ${rounds} times: one owner, only their rows (${kept} queries kept)`);

	// ada signs out while three more tabs of hers open, with a slow disk, a slow
	// network and other clocks. The server has answered some of them before.
	const HOUR = 3_600_000;
	const pick = (values) => values[Math.floor(Math.random() * values.length)];
	const outcomes = { answered: 0, late: 0, underway: 0 };
	for (let round = 0; round < rounds * 2; round += 1) {
		await inContext(async (context) => {
			const first = await context.newPage();
			await first.goto(url);
			await first.evaluate(() => {
				localStorage.setItem('session', 'ada');
				start({ user: 'ada' }, ['all']);
			});
			const tabs = await Promise.all([0, 1, 2].map(async () => {
				const page = await context.newPage();
				await page.goto(url);
				return page;
			}));
			// The first one has stored it, which takes a busy machine a second now and then.
			for (let waited = 0; waited < 10_000 && (await read(first)).user !== 'ada'; waited += 50) await wait(50);
			assert.equal((await read(first)).user, 'ada');
			const at = Date.now() + 150;
			const each = tabs.map(() => ({
				shift: pick([-HOUR, -500, 0, 500, HOUR]),
				opening: pick([0, 0, 30, 120, 400]),
				latency: pick([0, 0, 40, 150, 300])
			}));
			const signOut = pick([4, 20, 40, 90, 200]) + (round % 12);
			await Promise.all([
				...tabs.map((page, tab) => page.evaluate(async ([at, given]) => {
					while (Date.now() < at) await new Promise((r) => setTimeout(r, 0));
					start({ user: 'ada', ...given }, ['all', 'open']);
				}, [at, each[tab]])),
				first.evaluate(async (at) => {
					while (Date.now() < at) await new Promise((r) => setTimeout(r, 0));
					localStorage.removeItem('session');
					await offline.signOut();
				}, at + signOut)
			]);
			const hers = (page) => page.evaluate(() => shown().includes('ada/'));
			const answered = await Promise.all(tabs.map(hers));
			// Longer than the store waits before it asks again.
			await wait(2_600);
			const heard = await Promise.all(tabs.map(hers));
			outcomes.answered += answered.filter(Boolean).length;
			outcomes.underway += heard.filter((has, tab) => has && !answered[tab]).length;
			outcomes.late += each.filter(({ opening }) => opening > 200).length;
			const { user, queries } = await read(first);
			assert.deepEqual(
				[user, queries],
				[undefined, 0],
				`round ${round}: a copy outlived its sign-out after ${signOut} ms, ${JSON.stringify(each)}`
			);
		});
	}
	console.log(
		`sign-out while three tabs of ada's open, ${rounds * 2} times, with clocks up to an hour apart: no copy left ` +
			`(${outcomes.answered} tabs had their answers, ${outcomes.underway} got them afterwards, ` +
			`${outcomes.late} opened the database 400 ms late)`
	);
	for (const [what, times] of Object.entries(outcomes)) assert.ok(times > 0, what);
} finally {
	await close();
}
