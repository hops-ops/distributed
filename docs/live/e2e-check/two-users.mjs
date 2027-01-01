// What each of two signed-in users sees live, on a running e2e-ui stack.
// Run: node docs/live/e2e-check/two-users.mjs (see ../e2e-check.md).
import { createRequire } from 'node:module';
import { mkdirSync, writeFileSync } from 'node:fs';
import { loginAs } from '../../../tests/e2e-ui/e2e/helpers/login.ts';
// The client's own code for differences: `npm run build` in js/ makes it.
import { follow } from '../../../js/dist/difference.js';
const require = createRequire(new URL('../../../tests/e2e-ui/package.json', import.meta.url));
const { chromium } = require('@playwright/test');

const origin = process.env.E2E_UI_ORIGIN ?? 'http://localhost:8791';
const shots = new URL('../../../target/two-users/', import.meta.url).pathname;
mkdirSync(shots, { recursive: true });
const tag = process.env.TAG ?? 'branch';
const started = Date.now();
const log = (...a) => console.log(String(Date.now() - started).padStart(7), ...a);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const failures = [];
const check = (ok, what) => { log(ok ? 'PASS' : 'FAIL', what); if (!ok) failures.push(what); };

const browser = await chromium.launch();

async function user(name) {
	const context = await browser.newContext({ baseURL: origin });
	const page = await context.newPage();
	const u = { name, context, page, inits: [], chatNext: [], navigations: [], chatFetches: 0 };
	page.on('websocket', (ws) => {
		if (!ws.url().includes('/graphql')) return;
		// What the page holds of each live query once it has a frame.
		const held = new Map();
		ws.on('framesent', ({ payload }) => {
			try { const f = JSON.parse(payload); if (f.type === 'connection_init') u.inits.push(f.payload); } catch {}
		});
		ws.on('framereceived', ({ payload }) => {
			try {
				const f = JSON.parse(payload);
				if (f.type !== 'next') return;
				held.set(f.id, follow(held.get(f.id), f.payload));
				const messages = held.get(f.id)?.payload.data?.chat_messages;
				if (messages) u.chatNext.push({ ms: Date.now() - started, bodies: messages.map((m) => m.body) });
			} catch {}
		});
	});
	page.on('request', (r) => { if (r.url().endsWith('/graphql') && (r.postData() ?? '').includes('query ChatMessages')) u.chatFetches++; });
	if (name !== 'guest') await loginAs(page, name, 'Password1!', '/todos');
	log(name, 'signed in');
	await page.goto('/chat');
	await page.getByRole('heading', { name: /^lobby$/i }).waitFor();
	page.on('framenavigated', (f) => { if (f === page.mainFrame()) u.navigations.push(f.url()); });
	return u;
}

/** A raw live read in the user's own page, with the credential its app socket sent. */
async function liveRead(u, key, query) {
	await u.page.evaluate(({ key, query, init }) => {
		const state = (globalThis.__live ??= {});
		const s = (state[key] = { frames: [], events: [] });
		const url = location.origin.replace(/^http/, 'ws') + '/graphql/ws';
		const ws = new WebSocket(url, 'graphql-transport-ws');
		s.ws = ws;
		ws.onopen = () => ws.send(JSON.stringify({ type: 'connection_init', payload: init }));
		ws.onclose = (e) => s.events.push(`close ${e.code} ${e.reason}`);
		ws.onmessage = (e) => {
			const f = JSON.parse(e.data);
			if (f.type === 'connection_ack') ws.send(JSON.stringify({ id: '1', type: 'subscribe', payload: { query } }));
			else if (f.type === 'ping') ws.send(JSON.stringify({ type: 'pong' }));
			else if (f.type === 'next') s.frames.push({ at: Date.now(), payload: f.payload });
			else s.events.push(JSON.stringify(f).slice(0, 400));
		};
	}, { key, query, init: u.inits.at(-1) });
}
const frames = (u, key) => u.page.evaluate((k) => ({ frames: globalThis.__live[k].frames, events: globalThis.__live[k].events }), key);
async function until(what, predicate, timeout = 60_000) {
	const from = Date.now();
	while (Date.now() - from < timeout) {
		if (await predicate()) return Date.now() - from;
		await sleep(50);
	}
	throw new Error(`never: ${what}`);
}

const alice = await user('alice');
const bob = await user('bob');
const guest = await user('guest');
for (const u of [alice, bob, guest]) await until(`${u.name} live chat open`, () => u.chatNext.length > 0 || u.inits.length > 0);
await sleep(1500);

// 1. The shared lobby: a message by one user shows for the others, no reload.
async function post(from, to) {
	const body = `two-user ${from.name} ${Date.now()}`;
	const before = to.map((u) => ({ nav: u.navigations.length, fetch: u.chatFetches }));
	await from.page.locator('#chat-body').fill(body);
	const send = from.page.getByRole('button', { name: /send/i });
	await until('send enabled', () => send.isEnabled());
	const at = Date.now();
	await send.click();
	for (const [i, u] of to.entries()) {
		await u.page.locator('.ch-msg', { hasText: body }).waitFor({ timeout: 60_000 });
		const seen = Date.now() - at;
		check(u.navigations.length === before[i].nav, `${u.name} saw ${from.name}'s message live after ${seen} ms, no navigation`);
		check(u.chatFetches === before[i].fetch, `${u.name} got it from the socket (HTTP chat queries ${before[i].fetch} -> ${u.chatFetches})`);
		check(u.chatNext.some((f) => f.bodies.includes(body)), `${u.name}'s live query holds the message after a frame`);
	}
	await from.page.locator('.ch-msg-block', { has: from.page.locator('.ch-msg', { hasText: body }) })
		.locator('.ch-status-footer').filter({ hasText: 'Delivered' }).waitFor({ timeout: 60_000 });
	log(`${from.name}'s own message reads Delivered after ${Date.now() - at} ms`);
	return body;
}
await post(alice, [bob, guest]);
await post(bob, [alice, guest]);
for (const u of [alice, bob, guest]) await u.page.screenshot({ path: `${shots}${tag}-chat-${u.name}.png` });

// 2. Private rows: each user's live read of their todos and games.
const TODOS = 'subscription { todos(order_by: [{ todo_id: asc }]) { todo_id owner_id title status } }';
const GAMES = 'subscription { blob_games(order_by: [{ game_id: asc }]) { game_id owner_id score player_dead current_level_completed status } }';
for (const u of [alice, bob]) {
	await liveRead(u, 'todos', TODOS);
	await liveRead(u, 'games', GAMES);
}
for (const u of [alice, bob]) for (const k of ['todos', 'games']) {
	try { await until(`${u.name} ${k} first frame`, async () => (await frames(u, k)).frames.length > 0, 30_000); }
	catch (e) { check(false, `${e.message} ${JSON.stringify((await frames(u, k)).events)}`); }
}
const rows = (f, k) => f.payload.data?.[k === 'todos' ? 'todos' : 'blob_games'] ?? [];
const owners = async (u, k) => new Set((await frames(u, k)).frames.flatMap((f) => rows(f, k).map((r) => r.owner_id)));

async function addTodo(by, other) {
	const tab = await by.context.newPage();
	const otherTab = await other.context.newPage();
	await Promise.all([tab.goto('/todos'), otherTab.goto('/todos')]);
	await tab.getByRole('heading', { name: /todos/i }).first().waitFor();
	await otherTab.getByRole('heading', { name: /todos/i }).first().waitFor();
	await tab.waitForLoadState('networkidle').catch(() => {});
	const otherBefore = (await frames(other, 'todos')).frames.length;
	const title = `private ${by.name} ${Date.now()}`;
	await tab.locator('#todo-title').fill(title);
	const at = Date.now();
	await tab.getByRole('button', { name: /^add$/i }).click();
	await until(`${by.name}'s live read shows it`, async () => (await frames(by, 'todos')).frames.some((f) => rows(f, 'todos').some((r) => r.title === title)));
	const got = (await frames(by, 'todos')).frames.find((f) => rows(f, 'todos').some((r) => r.title === title));
	log(`${by.name}'s live todos showed the new row ${got.at - at} ms after the click`);
	const item = tab.locator('.item', { hasText: title });
	await item.getByRole('button', { name: /^done$/i }).click();
	await until(`${by.name}'s live read shows completed`, async () => (await frames(by, 'todos')).frames.some((f) => rows(f, 'todos').some((r) => r.title === title && r.status === 'completed')));
	log(`${by.name}'s live todos showed it completed`);
	await sleep(8000);
	const seen = await frames(other, 'todos');
	check(!JSON.stringify(seen.frames).includes(title), `${other.name}'s live todos never carried ${by.name}'s todo`);
	check(seen.frames.length === otherBefore, `${other.name}'s socket got no frame for ${by.name}'s private change (${otherBefore} -> ${seen.frames.length})`);
	check((await otherTab.locator('.item', { hasText: title }).count()) === 0, `${other.name}'s /todos page does not show it`);
	await tab.screenshot({ path: `${shots}${tag}-todos-${by.name}-writer.png` });
	await otherTab.screenshot({ path: `${shots}${tag}-todos-${other.name}-other.png` });
	await tab.close(); await otherTab.close();
}
await addTodo(alice, bob);
await addTodo(bob, alice);

async function play(by, other) {
	const tab = await by.context.newPage();
	await tab.goto('/blob');
	const otherBefore = (await frames(other, 'games')).frames.length;
	const byBefore = (await frames(by, 'games')).frames.length;
	const start = tab.getByTestId('blob-start-game');
	const fresh = tab.getByTestId('blob-new-game');
	await until('blob ready', async () => (await start.isVisible()) || (await fresh.isVisible()));
	await sleep(1000);
	await ((await start.isVisible()) ? start : fresh).click();
	await tab.locator('.blob-board').waitFor();
	await until(`${by.name}'s live games frame`, async () => (await frames(by, 'games')).frames.length > byBefore);
	const f = (await frames(by, 'games')).frames.at(-1);
	const g = rows(f, 'games');
	log(`${by.name}'s live games: ${JSON.stringify(g.at(-1))}`);
	check(g.every((r) => typeof r.player_dead === 'boolean' && typeof r.current_level_completed === 'boolean'), 'booleans arrive as true/false');
	await sleep(5000);
	const seen = await frames(other, 'games');
	check(seen.frames.length === otherBefore, `${other.name}'s live games got no frame for ${by.name}'s game (${otherBefore} -> ${seen.frames.length})`);
	await tab.close();
}
await play(alice, bob);
await play(bob, alice);

// 3. Another user's command that alters alice's private row: admin archives it.
{
	// The suite's own admin session, so Zitadel's speed does not decide this.
	const storageState = new URL('../../../tests/e2e-ui/e2e/.auth/admin.json', import.meta.url).pathname;
	const adminContext = await browser.newContext({ baseURL: origin, storageState });
	const admin = await adminContext.newPage();
	const mine = rows((await frames(alice, 'todos')).frames.at(-1), 'todos').find((r) => r.status !== 'archived' && r.title.startsWith('private alice'));
	const bobBefore = (await frames(bob, 'todos')).frames.length;
	await admin.goto('/admin');
	await admin.waitForLoadState('networkidle').catch(() => {});
	const row = admin.locator(`tr[data-todo-id="${mine.todo_id}"]`);
	const at = Date.now();
	await row.getByRole('button', { name: /force archive/i }).click();
	await until("alice sees admin's archive", async () => rows((await frames(alice, 'todos')).frames.at(-1), 'todos').some((r) => r.todo_id === mine.todo_id && r.status === 'archived'));
	const got = (await frames(alice, 'todos')).frames.at(-1);
	check(true, `alice's live todos showed admin's change to her row ${got.at - at} ms after the click`);
	await sleep(5000);
	const seen = await frames(bob, 'todos');
	check(seen.frames.length === bobBefore, `bob's live todos got no frame for it (${bobBefore} -> ${seen.frames.length})`);
	await adminContext.close();
}

const [aT, bT, aG, bG] = [await owners(alice, 'todos'), await owners(bob, 'todos'), await owners(alice, 'games'), await owners(bob, 'games')];
log('owners seen: alice todos', [...aT], 'bob todos', [...bT], 'alice games', [...aG], 'bob games', [...bG]);
check(aT.size === 1 && bT.size === 1 && [...aT][0] !== [...bT][0], 'each live todos read only ever carried its own owner');
check(aG.size === 1 && bG.size === 1 && [...aG][0] === [...aT][0] && [...bG][0] === [...bT][0], 'each live games read only ever carried its own owner');
for (const u of [alice, bob]) for (const k of ['todos', 'games']) {
	const s = await frames(u, k);
	log(`${u.name} ${k}: ${s.frames.length} frames, other messages ${JSON.stringify(s.events)}`);
	check(s.frames.every((f) => !f.payload.errors), `${u.name} ${k}: no frame has errors`);
	// The live gate: consecutive frames always differ.
	check(s.frames.every((f, i) => i === 0 || JSON.stringify(f.payload) !== JSON.stringify(s.frames[i - 1].payload)), `${u.name} ${k}: no frame repeats the one before`);
	writeFileSync(`${shots}${tag}-${u.name}-${k}.json`, JSON.stringify(s, null, 1));
}
await browser.close();
log(failures.length ? `FAILURES: ${failures.length}` : 'ALL PASSED');
process.exit(failures.length ? 1 : 0);
