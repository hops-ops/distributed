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

	// ada signs out while three more tabs of hers open: slowly, and with other clocks.
	const HOUR = 3_600_000;
	const outcomes = { answered: 0, late: 0 };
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
			await wait(250);
			assert.equal((await read(first)).user, 'ada');
			const at = Date.now() + 150;
			const shifts = [[-HOUR, 0, HOUR], [-500, 500, 0], [HOUR, -HOUR, -HOUR]][round % 3];
			const openings = [[0, 0, 0], [0, 120, 400], [400, 400, 0], [30, 60, 90]][round % 4];
			await Promise.all([
				...tabs.map((page, tab) => page.evaluate(async ([at, shift, opening]) => {
					while (Date.now() < at) await new Promise((r) => setTimeout(r, 0));
					start({ user: 'ada', shift, opening }, ['all', 'open']);
				}, [at, shifts[tab], openings[tab]])),
				first.evaluate(async (at) => {
					while (Date.now() < at) await new Promise((r) => setTimeout(r, 0));
					localStorage.removeItem('session');
					await offline.signOut();
				}, at + (round % 5 === 0 ? 200 : 4) + (round % 12))
			]);
			const answered = await Promise.all(tabs.map((page) => page.evaluate(() => shown().includes('ada/'))));
			// Longer than the store waits before it asks again.
			await wait(2_600);
			outcomes.answered += answered.filter(Boolean).length;
			outcomes.late += openings.filter((opening) => opening > 200).length;
			const { user, queries } = await read(first);
			assert.deepEqual([user, queries], [undefined, 0], `round ${round}: a copy outlived its sign-out`);
		});
	}
	console.log(
		`sign-out while three tabs of ada's open, ${rounds * 2} times, with clocks up to an hour apart: no copy left ` +
			`(${outcomes.answered} tabs had their answers, ${outcomes.late} opened the database 400 ms late)`
	);
	assert.ok(outcomes.answered > 0 && outcomes.late > 0);
} finally {
	await close();
}
