/**
 * Commands that are issued without a network, in a real browser against the real Rust
 * origin, whose start `origin.mjs` explains. First what another version of the
 * application leaves on the disk, a user who changes the organization, a page that was
 * loaded for somebody else than is signed in, and one that opens its store twice before
 * it has the code of its commands, then random sequences as in
 * `../fixtures/offline-commands-walk.mjs`, with what a model of the server may have
 * wrong: numbers and times as the server spells them, projections that come after the
 * answer, its own ledger, and the locks, databases and tabs of a browser.
 *
 *   SEEDS=1,2,3 STEPS=40 [CLIENT=lazy] node tests/browser/offline-commands.mjs
 *
 * A seed fixes what is done, and not how the time of it falls.
 */
import assert from 'node:assert/strict';
import { random } from '../fixtures/offline-commands-walk.mjs';
import { until, wait, withOrigin } from './origin.mjs';

const SEEDS = (process.env.SEEDS ?? '1,2,3').split(',').map(Number);
const STEPS = Number(process.env.STEPS ?? 40);
const MINUTE = 60_000;
/** They had no effect. */
const DID_NOT_RUN = ['REPLICA_COMMAND_REJECTED', 'REPLICA_COMMAND_ABORTED'];
const TOLD = [...DID_NOT_RUN, 'REPLICA_COMMAND_TRANSPORT_AMBIGUOUS', 'REPLICA_COMMAND_AUTHORITY_UNAVAILABLE'];

await withOrigin(async (world) => {
	const { browser, tokenOf, url } = world;
	const clients = [];
	const of = ({ headers }) => clients[Number(/client=(\d+)/.exec(headers.cookie)?.[1])];
	world.cuts = (request) => of(request)?.online === false;
	world.loses = (request) => of(request)?.loses() === true;

	/** One browser with its own disk. */
	const newClient = async (user) => {
		const client = {
			user, online: true, signedIn: true, pages: [], loses: () => false,
			/** What was issued, by id, and all that was heard of each. */
			issued: new Map(), heard: new Map(),
			/** Those whose caller heard of it when there was no store any more. */
			ended: new Set(),
			/** Those whose page was still there as the code of the commands was. */
			loaded: new Set()
		};
		client.context = await browser.newContext();
		await client.context.addCookies([{ name: 'client', value: `${clients.push(client) - 1}`, url }]);
		await client.context.exposeBinding('note', ({ page }, { commandId, outcome, loaded, ...command }) => {
			if (loaded) return void client.loaded.add(commandId);
			if (outcome === undefined) {
				client.issued.set(commandId, { ...command, page, at: client.issued.size });
				return;
			}
			client.heard.set(commandId, [...(client.heard.get(commandId) ?? []), outcome]);
			if (command.store?.status === 'off') client.ended.add(commandId);
		});
		return client;
	};
	const start = (client, page) => page.evaluate((given) => start(given), {
		user: client.user, token: tokenOf(client.user, client.signedIn ? 3600 : -4000, client.organization)
	});
	const open = async (client) => {
		const page = await client.context.newPage();
		await page.goto(url);
		client.pages.push(page);
		await start(client, page);
		return page;
	};
	const close = async (client, page) => {
		client.pages = client.pages.filter((other) => other !== page);
		await page.close();
	};
	const connect = async (client, online) => {
		client.online = online;
		if (!online) return world.drop();
		for (const page of client.pages) await page.evaluate(() => void dispatchEvent(new Event('online')));
	};
	const signIn = async (client, signedIn) => {
		client.signedIn = signedIn;
		const token = tokenOf(client.user, signedIn ? 3600 : -4000);
		for (const page of client.pages) {
			await page.evaluate(([given, user]) => {
				window.token = given;
				// As an application does for whoever has signed in again.
				if (user !== undefined && offline.get().status === 'off') open_(user);
			}, [token, signedIn ? client.user : undefined]);
		}
	};
	const kept = async (page) => (await page.evaluate(() => disk())).commands ?? [];
	/** What the ledger has of a command. */
	const stateOf = async (page, commandId) => {
		const { data, errors } = await page.evaluate((id) => ask(
			'query Of($commandId: ID!) { commandStatus(commandId: $commandId) { state } }', { commandId: id }
		), commandId);
		assert.equal(errors, undefined, JSON.stringify(errors));
		return data.commandStatus.state.toLowerCase();
	};
	/** Change what is on the disk of a client that has no page open. */
	const rewrite = async (client, change) => {
		const page = await client.context.newPage();
		await page.goto(url);
		await page.evaluate(async (changed) => {
			const [{ name }] = await indexedDB.databases();
			const settled = (request) => new Promise((done) => (request.onsuccess = () => done(request.result)));
			const database = await settled(indexedDB.open(name));
			const store = database.transaction('commands', 'readwrite').objectStore('commands');
			const [command] = await settled(store.getAll());
			await settled(store.put({ ...command, ...changed }));
			database.close();
		}, change);
		await page.close();
	};
	/** Both of its queries are on the disk. */
	const stored = (page) => until('it is stored', async () =>
		(await page.evaluate(() => disk())).queries?.length === 2);
	const settled = (client, page) => until('nothing is kept, predicted or different', async () => {
		if ((await kept(page)).some(({ refused }) => refused === undefined)) return false;
		if ((await page.evaluate((ids) => predicted(ids), [...client.issued.keys()])).length > 0) return false;
		const [shown, fresh] = await page.evaluate(async () => [canonical(), await window.fresh()]);
		return JSON.stringify(shown) === JSON.stringify(fresh);
	}, 2 * MINUTE).catch(async (error) => {
		console.error(client.user, await kept(page), await page.evaluate(async () => [canonical(), await window.fresh(), state()]));
		throw error;
	});

	/* What another version left. */

	const ada = await newClient('ada');
	let page = await open(ada);
	await until('the server names her', async () => (await page.evaluate(() => state())).user === 'ada');
	await page.evaluate(() => issue('todo.create', { title: 'of before' }));
	await until('it is done', () => ada.heard.size === 1);
	const [[done, { input }]] = ada.issued;
	for (const [change, refused] of [[{ name: 'todo.retitle' }, true], [{ commandId: done }, false]]) {
		await settled(ada, page);
		await connect(ada, false);
		await page.evaluate((todo_id) => issue('todo.rename', { todo_id, title: 'never' }), input.todo_id);
		await until('it is kept', async () => (await kept(page)).some((command) => command.refused === undefined));
		await close(ada, page);
		await rewrite(ada, change);
		ada.heard.clear();
		await connect(ada, true);
		page = await open(ada);
		await until('the page tells of it', () => ada.heard.size > 0);
		assert.deepEqual([...ada.heard.values()], [['REPLICA_COMMAND_TRANSPORT_AMBIGUOUS']]);
		// It leaves the disk once its effect is saved, which is after it was told.
		await until(`${Number(refused)} is left`, async () => (await kept(page)).length === Number(refused));
		// The user decides: here, to forget it.
		if (refused) {
			await close(ada, page);
			await rewrite(ada, { name: 'todo.rename', refused: undefined, commandId: done, input });
			page = await open(ada);
			await until('it has left', async () => (await kept(page)).length === 0);
		}
	}
	await settled(ada, page);
	assert.doesNotMatch(JSON.stringify(await page.evaluate(() => canonical())), /never/);
	await ada.context.close();
	console.log('a command that is gone stays for its user; an id that was used for another leaves, and is told of');

	/* The same user in another organization. */

	const eve = Object.assign(await newClient('eve'), { organization: 'north' });
	page = await open(eve);
	await until('the server names her', async () => (await page.evaluate(() => state())).user === 'eve');
	await page.evaluate(() => issue('todo.create', { title: 'of before' }));
	await until('it is done', () => eve.heard.size === 1);
	await settled(eve, page);
	await stored(page);
	await connect(eve, false);
	const [[, { input: { todo_id } }]] = eve.issued;
	await page.evaluate((todo_id) => issue('todo.rename', { todo_id, title: 'of the north' }), todo_id);
	await until('it is kept', async () => (await kept(page)).length === 1);
	const [{ commandId: northern, tenant: north }] = await kept(page);
	assert.match(north, /^v1\.tenant\./);
	await close(eve, page);
	await connect(eve, true);
	eve.organization = 'south';
	page = await open(eve);
	// What she issues here is sent, and so the queue has passed the other one.
	await until('the server names her', async () => (await page.evaluate(() => state())).user === 'eve');
	await page.evaluate(() => issue('todo.create', { title: 'of the south' }));
	await until('it is done', () => eve.heard.size === 2 && [...eve.heard.values()].every(([one]) => !TOLD.includes(one)));
	await until('only the other is kept', async () => (await kept(page)).length === 1);
	assert.deepEqual((await kept(page)).map(({ commandId, tenant }) => [commandId, tenant]), [[northern, north]]);
	assert.equal(await stateOf(page, northern), 'unknown');
	assert.doesNotMatch(JSON.stringify(await page.evaluate(() => canonical())), /of the north/);
	await close(eve, page);
	eve.organization = 'north';
	page = await open(eve);
	await settled(eve, page);
	assert.match(JSON.stringify(await page.evaluate(() => canonical())), /of the north/);
	await eve.context.close();
	console.log('what was issued in one organization waits there for its user');

	/* A command that waits for its store, in a page for her whose credential is his by now. */

	const grace = await newClient('grace');
	page = await open(grace);
	await stored(page);
	const ended = new Map();
	/** After how many visits he had what she wrote. */
	let written = 0;
	for (let visit = 0; visit < 12; visit += 1) {
		// Another tab keeps the disk busy, and the page asks before it opens its store: so the
		// answer, which names him, comes while the command waits for that.
		await page.evaluate(async (ms) => {
			const settled = (request) => new Promise((done) => (request.onsuccess = () => done(request.result)));
			const [{ name }] = await indexedDB.databases();
			const database = await settled(indexedDB.open(name));
			const until = Date.now() + ms;
			const store = database.transaction('copy', 'readwrite').objectStore('copy');
			const again = () => (store.count().onsuccess = () => (Date.now() < until ? again() : database.close()));
			again();
		}, 50 + visit * 50);
		const other = await grace.context.newPage();
		await other.goto(url);
		await other.evaluate(([token]) => {
			start({ token });
			open_('grace');
			issue('todo.create', { title: "grace's words" });
		}, [tokenOf('heidi')]);
		await until('its caller hears of it', () => grace.heard.size > visit);
		const outcome = [...grace.heard.values()].at(-1).join();
		ended.set(outcome, (ended.get(outcome) ?? 0) + 1);
		await until('the store is off', async () => (await other.evaluate(() => state())).reason === 'user-mismatch');
				written += /grace/.test(JSON.stringify(await other.evaluate(() => fresh())));
		await other.close();
	}
	assert.deepEqual([written, Object.fromEntries(ended)], [0, { REPLICA_COMMAND_AUTHORITY_UNAVAILABLE: 12 }]);
	await grace.context.close();
	console.log('a command does not run for who is signed in by now');

	/* A store that is opened in place of another, as the code of the commands loads. */

	const ivan = await newClient('ivan');
	page = await open(ivan);
	await stored(page);
	await page.evaluate(() => issue('todo.create', { title: 'done already' }));
	await until('it is done', () => ivan.heard.size === 1);
	await settled(ivan, page);
	const [[, { input: { todo_id: finished } }]] = ivan.issued;
	await page.evaluate((todo_id) => issue('todo.complete', { todo_id }), finished);
	await until('it is done', () => ivan.heard.size === 2);
	world.late = () => 1_000;
	for (let visit = 0; visit < 8; visit += 1) {
		// One is left on the disk by the page before, and one is issued now that is rejected.
		await settled(ivan, page);
		await connect(ivan, false);
		await page.evaluate((title) => issue('todo.create', { title }), `left ${visit}`);
		await until('it is kept', async () => (await kept(page)).length === 1);
		await close(ivan, page);
		await connect(ivan, true);
		page = await open(ivan);
		await until('the server names him', async () => (await page.evaluate(() => state())).user === 'ivan');
		await page.evaluate((todo_id) => issue('todo.complete', { todo_id }), finished);
		await wait(visit * 50);
		await page.evaluate(() => open_('ivan'));
		const rejected = [...ivan.issued.keys()].at(-1);
		const heard = () => ivan.heard.get(rejected) ?? [];
		await until('somebody hears of it', () => heard().includes('REPLICA_COMMAND_REJECTED'));
		await settled(ivan, page);
		assert.ok((await page.evaluate(() => canonical()))[0].includes(`left ${visit}`));
	}
	world.late = () => 0;
	await ivan.context.close();
	console.log('what waits for the code of the commands is the next store\'s, and somebody hears of it');

	/* Anything, in any order. */

	for (const seed of SEEDS) {
		const begun = Date.now();
		const dice = random(seed);
		const met = {};
		world.late = () => dice.pick([0, 100, 1_000]);
		// Each seed has users of its own.
		const walkers = [];
		for (const user of ['ada', 'ada', 'bob']) walkers.push(await newClient(`${user}-${seed}`));
		for (const client of walkers) {
			client.trouble = 0;
			client.givenUp = new Set();
			client.loses = () => dice.chance(client.trouble);
			// Without a copy a page that has no network knows nobody, and takes no command.
			await stored(await open(client));
		}
		let number = 0;
		const does = {
			async edit(client, page) {
				if (page === undefined) return;
				number += 1;
				const text = `${client.user}:${number}`;
				const rows = JSON.parse((await page.evaluate(() => canonical()))[0])?.todos ?? [];
				const todo_id = rows.length > 0 ? dice.pick(rows).todo_id : undefined;
				const [name, input] = dice.pick([
					['todo.create', { title: text }],
					['chat.post', { room_id: 'lobby', body: text }],
					...(todo_id === undefined ? [] : [
						['todo.rename', { todo_id, title: text }],
						// The second time it is rejected.
						['todo.complete', { todo_id }]
					])
				]);
				await page.evaluate(([command, given]) => issue(command, given), [name, input]);
			},
			disconnect: (client) => connect(client, false),
			connect: (client) => connect(client, true),
			trouble: async (client) => void (client.trouble = client.trouble > 0 ? 0 : 0.3),
			async reload(client, page) {
				if (page === undefined) return void (await open(client));
				await page.reload();
				await start(client, page);
			},
			/** It may use its commands before their code is there. */
			async begin(client, page) {
				await does.reload(client, page);
				await wait(dice.pick([0, 100, 400]));
				await does.edit(client, client.pages.at(-1));
				if (dice.chance(0.5)) await does.replace(client, client.pages.at(-1));
				await does.edit(client, client.pages.at(-1));
			},
			replace: (client, page) => page?.evaluate((user) => open_(user), client.user),
			async close(client, page) {
				if (page !== undefined) await close(client, page);
			},
			open: async (client) => void (client.pages.length < 2 && (await open(client))),
			expire: (client) => signIn(client, false),
			signIn: (client) => signIn(client, true),
			async giveUp(client, page) {
				client.givenUp.add(await page?.evaluate(() => giveUp()));
			},
			sleep: () => wait(dice.pick([50, 500, 2_500]))
		};
		const often = { edit: 12, sleep: 3, connect: 3, disconnect: 3, trouble: 2, reload: 1, begin: 2, replace: 1, signIn: 2, giveUp: 2, open: 1, close: 1, expire: 1 };
		const bag = Object.entries(often).flatMap(([name, weight]) => Array(weight).fill(name));
		for (let step = 0; step < STEPS; step += 1) {
			const client = dice.pick(walkers);
			const what = dice.pick(bag);
			met[what] = (met[what] ?? 0) + 1;
			await does[what](client, client.pages.length > 0 ? dice.pick(client.pages) : undefined);
			if (dice.chance(0.3)) await wait(dice.below(300));
			for (const { user, pages } of walkers) {
				for (const page of pages) {
					// The lobby is everybody's.
					const [todos] = await page.evaluate(() => canonical());
					for (const { owner_id } of JSON.parse(todos)?.todos ?? []) assert.equal(owner_id, user);
				}
			}
		}
		// How many await their answer as the end begins.
		const waiting = [];
		for (const client of walkers) {
			client.trouble = 0;
			await connect(client, true);
			await signIn(client, true);
			// The pages that are there send all there is, and then another one shows the same.
			const [page = await open(client)] = client.pages;
			waiting.push((await kept(page)).length);
			await until('nothing waits', async () =>
				(await kept(page)).every(({ refused }) => refused !== undefined), 2 * MINUTE);
			for (const page of client.pages) await close(client, page);
			await open(client);
		}
		// What one has issued all see, and the server may project it after it has answered,
		// which the page that is open now has not heard of.
		for (const client of walkers) {
			await until('the server has projected all', async () => {
				const states = await Promise.all([...client.issued.keys()].map((id) => stateOf(client.pages[0], id)));
				return !states.some((state) => ['in_progress', 'succeeded_pending_projection'].includes(state));
			}, 2 * MINUTE);
		}
		for (const client of walkers) await settled(client, client.pages[0]);

		const counts = { issued: 0, ran: 0, didNotRun: 0 };
		const told = {};
		for (const client of walkers) {
			const [page] = client.pages;
			const ran = new Map();
			for (const [commandId, { name, store }] of client.issued) {
				const state = await stateOf(page, commandId);
				const heard = client.heard.get(commandId) ?? [];
				counts.issued += 1;
				for (const code of heard) {
					const what = store.status === 'off' ? `${code}, issued as the store was off (${store.reason})` : code;
					told[what] = (told[what] ?? 0) + 1;
				}
				if (['rejected', 'unknown'].includes(state)) {
					counts.didNotRun += 1;
					// Who gives up, and leaves the page, has nobody to tell. Nor does a page that is
					// left before it has the code of the command, which is on no disk then.
					const gone =
						state === 'unknown' &&
						(client.givenUp.has(commandId) || (heard.length === 0 && !client.loaded.has(commandId)));
					// As without a store: whoever had issued it, the page is somebody else's or nobody's.
					// So it is for one that waits for its code as the session is refused.
					const ended =
						(store.status === 'off' || client.ended.has(commandId)) &&
						heard.includes('REPLICA_COMMAND_SCOPE_INVALIDATED');
					assert.ok(
						gone || ended || heard.some((code) => TOLD.includes(code)),
						`nobody heard of ${name} ${commandId}, ${state}: ${heard}; ${JSON.stringify(store)}`
					);
				} else {
					ran.set(commandId, state);
					counts.ran += 1;
					assert.ok(!heard.some((code) => DID_NOT_RUN.includes(code)), `${name} ${commandId} did run: ${heard}`);
				}
			}
			// The server gives a message its time as it runs the command, so they tell the order.
			const messages = (await page.evaluate(() => ask(
				'query All { chat_messages(where: { room_id: { _eq: "lobby" } }, limit: 200) { message_id body created_at } }', {}
			))).data.chat_messages;
			assert.equal(new Set(messages.map(({ body }) => body)).size, messages.length, 'once each');
			const posts = [...client.issued]
				.filter(([commandId, { name }]) => name === 'chat.post' && ran.has(commandId))
				.map(([, { input, at, page: issuer }]) => ({
					at, issuer, time: BigInt(messages.find(({ message_id }) => message_id === input.message_id).created_at)
				}));
			for (const one of posts) {
				for (const other of posts) {
					if (one.issuer === other.issuer && one.at < other.at) assert.ok(one.time <= other.time, 'in order');
				}
			}
			// The same from the disk.
			const answer = await page.evaluate(() => canonical());
			await stored(page);
			// It is saved within half a second, or as soon as the machine gets to it.
			let before;
			await until('the disk is at rest', async () => {
				const last = before;
				before = JSON.stringify(await page.evaluate(() => disk()));
				await wait(1_500);
				return before === last;
			});
			await close(client, page);
			await connect(client, false);
			const copy = await open(client);
			// One query comes before the other.
			let shown;
			await until('the copy shows what the server answered', async () => {
				shown = await copy.evaluate(() => canonical());
				return JSON.stringify(shown) === JSON.stringify(answer);
			}).catch((error) => {
				assert.deepEqual(shown, answer);
				throw error;
			});
			assert.equal((await copy.evaluate(() => state())).unconfirmed, true);
			await client.context.close();
		}
		console.log(`seed ${seed}:`, counts, told, `waiting at the end: ${waiting}`, met, `${Date.now() - begun} ms`);
	}
});
