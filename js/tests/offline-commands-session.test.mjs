/**
 * Whose command it is. A command waits for many things on its way: the code of the page,
 * a store that opens, the disk, the queue, the network. Here the session becomes another
 * after every single turn of the event loop between its call and its answer. It must only
 * ever run in the session that it was issued in: `src/replica/command-runtime/lib/session.ts`.
 */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { macrotask } from './fixtures/fake-browser.mjs';
import { CommandWorld, commandPage, kept } from './fixtures/offline-commands.mjs';
import { SAVED, userOf } from './fixtures/offline-world.mjs';

const MINUTE = 60_000;
/** More turns than any command takes here that nothing holds up. */
const TURNS = 45;

globalThis.reportError = () => undefined;

const loaded = (world, options) => {
	const page = commandPage(world, { user: 'ada', ...options });
	page.render('tasks');
	return page;
};
const begins = (world) => loaded(world, { offline: false });
/** The server has named her to it. */
const named = async (world, options) => {
	const page = loaded(world, options);
	await world.advance(SAVED);
	assert.equal(page.replica.scope.user, 'ada');
	return page;
};
const opens = (page) => {
	page.openOffline('ada');
	return page;
};
const hangs = (page) => {
	page.tab.told = () => false;
	return page;
};

/** Each yields a page on which a command is issued next. */
const PAGES = {
	'without a store': (world) => named(world, { offline: false }),
	'whose store is open': (world) => named(world),
	'whose store opens': async (world) => opens(await named(world, { offline: false })),
	'whose disk hangs': async (world) => opens(hangs(await named(world, { offline: false }))),
	'whose store is replaced': async (world) => opens(await named(world)),
	'whose store has ended': async (world) => {
		const page = await named(world);
		page.offline.destroy();
		return page;
	},
	'that shows the copy': async (world) => {
		await (await named(world)).close();
		world.online = false;
		const page = loaded(world);
		await world.advance(SAVED);
		assert.ok(page.shown('tasks').data.todos.length > 0);
		return page;
	},
	'that has just begun, without a store': begins,
	'that has just begun, whose store opens': async (world) => opens(begins(world)),
	'that has just begun, whose disk hangs': async (world) => opens(hangs(begins(world)))
};

/**
 * The session becomes that `to` after so many `turns`, and the page is `told` of it, `asks`
 * for its query once more, or hears nothing. The code of the page is that `late`.
 */
async function changes(kind, { to, hears, late, turns }) {
	const world = new CommandWorld();
	world.loads = () =>
		world.profile.work(async () => {
			for (let turn = 0; turn < late; turn += 1) await macrotask();
			return true;
		});
	const page = await PAGES[kind](world);
	const known = page.replica.scope !== undefined || kind === 'that shows the copy';
	const { commandId } = page.issue('todo.rename', { id: '1', title: 'words' });
	world.online = true;
	page.tab.dispatch('online');
	// Time passes meanwhile, as much as the command waits for.
	const passes = world.advance(2 * MINUTE);
	for (let turn = 0; turn < turns; turn += 1) await macrotask();
	world.session = to;
	if (hears === 'told') page.client.invalidateAuthorization();
	if (hears === 'asks') void page.refresh('tasks');
	await passes;
	await world.advance(2 * MINUTE);

	const outcome = page.outcomes.get(commandId);
	const { ran } = world.service;
	// As long as nobody was named to the page it was for her, in whichever organization.
	const own = ({ user }) => (known ? user === 'ada' : userOf(user) === 'ada');
	assert.ok(ran.every(own), `it ran for ${ran[0]?.user}`);
	assert.notEqual(outcome, 'pending', 'its caller hears nothing');
	assert.ok(ran.length <= 1, 'it ran twice');
	if (typeof outcome === 'object') assert.equal(ran.length, 1, 'it did not run');
	if (/ABORTED|UNAVAILABLE/.test(outcome)) assert.equal(ran.length, 0, `it ran, but: ${outcome}`);

	// As she is back what was kept runs, and nothing else does.
	const before = ran.length;
	const waits = kept(world).length > 0;
	await page.close();
	world.session = 'ada';
	loaded(world);
	await world.advance(MINUTE);
	assert.deepEqual(kept(world), [], 'it is kept for ever');
	assert.deepEqual(ran.slice(before).map(({ user }) => user), waits && before === 0 ? ['ada'] : []);
	return before === 1;
}

for (const kind of Object.keys(PAGES)) {
	test(`a command of a page ${kind} runs in its own session, whenever that changes`, async () => {
		/** The last turn on which the session was another in time, and whether it ever was not. */
		let early = -1;
		let answered = false;
		for (const to of ['bob', 'ada@south']) {
			for (const hears of ['told', 'asks', 'nothing']) {
				for (const late of [0, 8]) {
					for (let turns = 0; turns < TURNS; turns += 1) {
						const how = { to, hears, late, turns };
						try {
							if (await changes(kind, how)) answered = true;
							else early = Math.max(early, turns);
						} catch (error) {
							throw new Error(`${JSON.stringify(how)}: ${error.message}`, { cause: error });
						}
					}
				}
			}
		}
		// A page without a store takes no command before it knows somebody.
		const never = kind === 'that has just begun, without a store';
		assert.deepEqual([answered, early < TURNS - 1], [!never, !never]);
	});
}
