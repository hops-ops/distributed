// What each live frame of a running e2e-ui stack is (complete or difference) and
// how large, and whether every page then shows what a fresh load of it shows.
// Run: node docs/live/e2e-check/frames.mjs (see ../e2e-check-2.md).
// IDLE_SECONDS=120 watches pages that nobody touches instead.
import { createRequire } from 'node:module';
import { mkdirSync, writeFileSync } from 'node:fs';
import { isDeepStrictEqual } from 'node:util';
import { loginAs } from '../../../tests/e2e-ui/e2e/helpers/login.ts';
// The client's own code for differences: `npm run build` in js/ makes it.
import { follow } from '../../../js/dist/difference.js';
const require = createRequire(new URL('../../../tests/e2e-ui/package.json', import.meta.url));
const { chromium } = require('@playwright/test');

const origin = process.env.E2E_UI_ORIGIN ?? 'http://localhost:8791';
const out = new URL('../../../target/frames/', import.meta.url).pathname;
mkdirSync(out, { recursive: true });
const tag = process.env.TAG ?? 'branch';
const started = Date.now();
const now = () => Date.now() - started;
const log = (...a) => console.log(String(now()).padStart(7), ...a);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const failures = [];
const check = (ok, what) => { log(ok ? 'PASS' : 'FAIL', what); if (!ok) failures.push(what); return ok; };
async function until(what, predicate, timeout = 60_000) {
	const from = Date.now();
	while (Date.now() - from < timeout) {
		if (await predicate()) return Date.now() - from;
		await sleep(50);
	}
	throw new Error(`never: ${what}`);
}
const operationName = (query = '') => /(?:query|mutation|subscription)\s+(\w+)/.exec(query)?.[1] ?? query.slice(0, 40);

/** Everything a page sends and gets, with each live query followed as the client follows it. */
function observe(page, name) {
	const seen = { name, frames: [], sent: [], sockets: 0, closed: [], http: [], console: [], streams: new Map(), init: undefined };
	page.on('console', (m) => seen.console.push({ ms: now(), type: m.type(), text: m.text().slice(0, 500) }));
	page.on('pageerror', (e) => seen.console.push({ ms: now(), type: 'pageerror', text: String(e).slice(0, 500) }));
	page.on('request', (r) => {
		const entry = { ms: now(), method: r.method(), path: new URL(r.url()).pathname, type: r.resourceType() };
		if (entry.path === '/graphql') try { entry.operation = operationName(r.postDataJSON().query); } catch {}
		seen.http.push(entry);
		void r.response().then(async (response) => {
			entry.status = response?.status();
			entry.answered = now();
			entry.bytes = (await response?.body())?.length;
		}).catch(() => {});
	});
	page.on('websocket', (ws) => {
		if (!ws.url().includes('/graphql')) return;
		const socket = ++seen.sockets;
		ws.on('close', () => seen.closed.push({ ms: now(), socket }));
		ws.on('framesent', ({ payload }) => {
			const f = JSON.parse(payload);
			seen.sent.push({ ms: now(), socket, type: f.type, id: f.id });
			if (f.type === 'connection_init') seen.init = f.payload;
			if (f.type === 'subscribe')
				seen.streams.set(`${socket}/${f.id}`, { id: f.id, operation: operationName(f.payload.query), request: f.payload, frames: 0 });
		});
		ws.on('framereceived', ({ payload }) => {
			const f = JSON.parse(payload);
			const entry = { ms: now(), socket, type: f.type, id: f.id, bytes: Buffer.byteLength(payload) };
			seen.frames.push(entry);
			const stream = seen.streams.get(`${socket}/${f.id}`);
			if (stream === undefined) return;
			entry.operation = stream.operation;
			if (f.type !== 'next') { entry.payload = JSON.stringify(f.payload ?? null).slice(0, 500); return; }
			const { difference, live } = f.payload.extensions?.distributed ?? {};
			entry.kind = difference ? 'difference' : 'complete';
			entry.number = difference?.frame ?? live?.frame;
			entry.errors = f.payload.errors;
			stream.frames++;
			stream.last = entry;
			stream.followed = follow(stream.followed, f.payload);
			if (stream.followed === undefined) {
				entry.misfit = true;
				check(false, `${name}: frame ${entry.number} of ${stream.operation} fits the one before`);
			}
		});
	});
	return seen;
}
const stream = (seen, id) => [...seen.streams.values()].findLast((s) => (id === undefined ? !s.id.startsWith('raw-') : s.id === id));
const shows = (seen, id) => stream(seen, id)?.followed?.payload.data;
const live = (seen) => seen.frames.filter((f) => f.type === 'next');

const browser = await chromium.launch();
async function open(name, path, options = {}) {
	const context = options.context ?? (await browser.newContext({ baseURL: origin, ...options }));
	if (options.context === undefined) await context.addInitScript(() => { globalThis.__captureReplicaDiagnostics = true; });
	const page = await context.newPage();
	const seen = observe(page, name);
	if (options.login) await loginAs(page, options.login, 'Password1!', '/todos');
	await page.goto(path);
	return { name, context, page, seen };
}
const refusals = (page) => page.evaluate(() => globalThis.__replicaDiagnosticSnapshot?.().events.filter((e) => ['differences-refused', 'response-fenced'].includes(e.kind)) ?? 'no diagnostics');
const admin = new URL('../../../tests/e2e-ui/e2e/.auth/admin.json', import.meta.url).pathname;

const seconds = Number(process.env.IDLE_SECONDS ?? 0);
if (seconds > 0) {
	const chat = await open('alice /chat', '/chat', { login: 'alice' });
	const todos = await open('alice /todos', '/todos', { context: chat.context });
	const guest = await open('guest /chat', '/chat');
	const pages = [chat, todos, guest];
	for (const p of pages) await p.page.waitForLoadState('networkidle');
	await sleep(5000);
	const from = now();
	log(`watching ${pages.length} pages for ${seconds} s`);
	await sleep(seconds * 1000);
	const report = [];
	for (const { name, page, seen } of pages) {
		const after = (list) => list.filter((e) => e.ms >= from);
		const requests = {};
		for (const r of after(seen.http)) { const k = `${r.method} ${r.path}${r.operation ? ` ${r.operation}` : ''}`; requests[k] = (requests[k] ?? 0) + 1; }
		const count = (list) => { const n = {}; for (const f of after(list)) n[f.type] = (n[f.type] ?? 0) + 1; return n; };
		const entry = { name, requests, received: count(seen.frames), sent: count(seen.sent), sockets: seen.sockets, closed: after(seen.closed).length, console: after(seen.console), refusals: await refusals(page) };
		report.push(entry);
		log(JSON.stringify(entry));
	}
	writeFileSync(`${out}${tag}-idle.json`, JSON.stringify(report, null, 1));
	await browser.close();
	process.exit(0);
}

/** A live read of our own in the page, with the credential the application's socket sent. */
async function subscribe(u, id, payload) {
	await u.page.evaluate(({ id, payload, init }) => {
		const ws = new WebSocket(location.origin.replace(/^http/, 'ws') + '/graphql/ws', 'graphql-transport-ws');
		(globalThis.__raw ??= []).push(ws);
		ws.onopen = () => ws.send(JSON.stringify({ type: 'connection_init', payload: init }));
		ws.onmessage = (e) => {
			const f = JSON.parse(e.data);
			if (f.type === 'connection_ack') ws.send(JSON.stringify({ id, type: 'subscribe', payload }));
			else if (f.type === 'ping') ws.send(JSON.stringify({ type: 'pong' }));
		};
	}, { id, payload, init: u.seen.init });
	await until(`${u.name} ${id} opens`, () => shows(u.seen, id) !== undefined);
}
const TODOS = 'subscription RawTodos { todos(order_by: [{ status: asc }, { todo_id: asc }]) { todo_id owner_id title status } }';
const GAMES = 'subscription RawGames { blob_games(order_by: [{ game_id: asc }]) { game_id owner_id score player_dead current_level current_level_completed map moves status owner { user_id display_name email status } } }';
const asking = { extensions: { distributed: { differences: true } } };

/** What a page shows, as text. The live chat window is its newest 25 messages. */
const shown = {
	'/chat': (page) => page.locator('.ch-msg-block').evaluateAll((all) => all.slice(-25).map((e) => [e.querySelector('.ch-author').textContent, e.querySelector('.ch-body').textContent, e.querySelector('time').dateTime, e.querySelector('.ch-status-footer')?.textContent.trim() ?? ''].join(' | '))),
	'/todos': (page) => page.locator('[data-todo-id]').evaluateAll((all) => all.map((e) => [e.dataset.todoId, e.className.replace(/ ?s-\S+/g, ''), e.querySelector('.item-title').textContent].join(' | '))),
	'/admin': (page) => page.locator('tr[data-todo-id]').evaluateAll((all) => all.map((e) => [e.dataset.todoId, ...[...e.cells].map((c) => c.textContent.trim())].join(' | '))),
	'/blob': (page) => page.locator('.hud-value, .blob-board .cell, .history-item').evaluateAll((all) => all.map((e) => `${e.className.replace(/ ?s-\S+/g, '')} ${e.getAttribute('aria-label') ?? e.textContent.replace(/\s+/g, ' ').trim()}`))
};
async function sameAsFresh(u, page, path, what) {
	const read = shown[Object.keys(shown).find((k) => path.startsWith(k))];
	const fresh = await u.context.newPage();
	await fresh.goto(path);
	await fresh.waitForLoadState('networkidle');
	const [here, there] = [await read(page), await read(fresh)];
	const same = here.length > 0 && isDeepStrictEqual(here, there);
	check(same, `${u.name} ${path} after ${what}: shows what a fresh load shows (${here.length} rows)`);
	if (!same) {
		// The fresh load may be the one that is wrong: keep what it says of itself.
		const alerts = await fresh.locator('[role=alert], .inline-alert').allTextContents();
		const file = `${out}${tag}-unlike-${u.name}-${now()}`;
		await fresh.screenshot({ path: `${file}.png` });
		await sleep(10_000);
		writeFileSync(`${file}.json`, JSON.stringify({ path, what, here, there, alerts, tenSecondsLater: await read(fresh) }, null, 1));
		log(`  the fresh load says ${JSON.stringify(alerts)}; see ${file}.json`);
	}
	await fresh.close();
}

const alice = await open('alice', '/chat', { login: 'alice' });
const bob = await open('bob', '/chat', { login: 'bob' });
const guest = await open('guest', '/chat');
const clients = [alice, bob, guest];
for (const u of clients) await until(`${u.name}'s live chat`, () => shows(u.seen) !== undefined);
// Beside the application's live chat, the same read without differences: what a complete frame costs.
for (const u of clients) await subscribe(u, 'raw-chat', { ...stream(u.seen).request, extensions: undefined });
for (const u of [alice, bob]) {
	await subscribe(u, 'raw-todos', { query: TODOS });
	await subscribe(u, 'raw-todos-differences', { query: TODOS, ...asking });
	await subscribe(u, 'raw-games', { query: GAMES });
	await subscribe(u, 'raw-games-differences', { query: GAMES, ...asking });
}
const pairs = [[undefined, 'raw-chat'], ['raw-todos-differences', 'raw-todos'], ['raw-games-differences', 'raw-games']];

const steps = [];
/** Does one thing, waits for the frames to end, and says what each client got. */
async function step(what, act, only) {
	const marks = clients.map((u) => live(u.seen).length);
	await act();
	let last;
	do { last = clients.map((u) => live(u.seen).length).join(); await sleep(2500); } while (clients.map((u) => live(u.seen).length).join() !== last);
	const got = {};
	for (const [i, u] of clients.entries()) {
		const frames = live(u.seen).slice(marks[i]);
		got[u.name] = frames.map((f) => ({ stream: f.id.startsWith('raw-') ? f.id : 'app', kind: f.kind, bytes: f.bytes, number: f.number, ms: f.ms }));
		check(frames.every((f) => !f.errors), `${what}: no frame of ${u.name} has errors`);
		if (only !== undefined && !only.includes(u)) check(frames.length === 0, `${what}: ${u.name} got no frame (${frames.length})`);
		for (const [differing, whole] of pairs) {
			if (stream(u.seen, whole) === undefined) continue;
			check(isDeepStrictEqual(shows(u.seen, differing), shows(u.seen, whole)), `${what}: ${u.name}'s ${whole} by differences equals the complete one`);
		}
	}
	steps.push({ what, got });
	for (const [name, frames] of Object.entries(got)) log(`  ${what}: ${name}: ${frames.map((f) => `${f.stream} ${f.kind} ${f.bytes}`).join(', ') || 'nothing'}`);
}

for (const u of clients) log(`${u.name} first frames: ${live(u.seen).map((f) => `${f.id.startsWith('raw-') ? f.id : 'app'} ${f.kind} ${f.bytes}`).join(', ')}`);

// 1. The lobby, which the application keeps live for everyone.
for (const [from, others] of [[alice, [bob, guest]], [bob, [alice, guest]], [alice, [bob, guest]]]) {
	const body = `frames ${from.name} ${Date.now()}`;
	const what = `${from.name} posts`;
	await step(what, async () => {
		await from.page.locator('#chat-body').fill(body);
		const send = from.page.getByRole('button', { name: /send/i });
		await until('send enabled', () => send.isEnabled());
		await send.click();
		await from.page.locator('.ch-msg-block', { hasText: body }).locator('.ch-status-footer', { hasText: 'Delivered' }).waitFor({ timeout: 60_000 });
		for (const u of others) await u.page.locator('.ch-msg', { hasText: body }).waitFor({ timeout: 60_000 });
	});
	for (const u of clients) await sameAsFresh(u, u.page, '/chat', what);
}

// 2. Todos: the page of the demo is not live, its owner's raw reads are.
let archived;
for (const u of [alice, bob]) {
	const todos = await open(`${u.name} /todos`, '/todos', { context: u.context });
	await todos.page.waitForLoadState('networkidle');
	const title = `frames ${u.name} ${Date.now()}`;
	const item = todos.page.locator('.item', { hasText: title });
	const status = (s) => until(`${u.name}'s todo is ${s}`, () => ['raw-todos', 'raw-todos-differences'].every((id) => shows(u.seen, id).todos.some((t) => t.title === title && t.status === s)));
	const requests = async (what, act) => {
		const mark = todos.seen.http.length;
		await step(`${u.name} ${what}`, act, [u]);
		const http = todos.seen.http.slice(mark).filter((r) => r.type !== 'image');
		steps.at(-1).page = { http, frames: live(todos.seen).length };
		log(`  ${what}: the page itself: ${http.map((r) => `${r.operation ?? r.path} ${r.bytes}`).join(', ')}; live frames ${live(todos.seen).length}`);
		await sameAsFresh(u, todos.page, '/todos', what);
	};
	await requests('adds a todo', async () => {
		await todos.page.locator('#todo-title').fill(title);
		await todos.page.getByRole('button', { name: /^add$/i }).click();
		await status('open');
		await until('the row is confirmed', async () => (await item.locator('.pending-state').count()) === 0);
	});
	await requests('completes it', async () => { await item.getByRole('button', { name: /^done$/i }).click(); await status('completed'); });
	await requests('reopens it', async () => { await item.getByRole('button', { name: 'Reopen', exact: true }).last().click(); await status('open'); });
	archived ??= shows(u.seen, 'raw-todos').todos.find((t) => t.title === title).todo_id;
	await todos.page.close();
}

// 3. A game: a command that answers with its own row.
{
	const game = await open('alice /blob', '/blob', { context: alice.context });
	const button = game.page.locator('[data-testid=blob-start-game], [data-testid=blob-new-game]').first();
	await game.page.locator('[data-blob-hydrated="1"]').waitFor();
	const before = shows(alice.seen, 'raw-games').blob_games.length;
	await step('alice starts a game', async () => {
		await button.click();
		await game.page.locator('.blob-board').waitFor();
		await until('her live games show it', () => ['raw-games', 'raw-games-differences'].every((id) => shows(alice.seen, id).blob_games.length === before + 1));
	}, [alice]);
	const id = game.page.url().split('/').at(-1);
	await step('alice moves', async () => {
		await game.page.keyboard.press('ArrowRight');
		await until('her live games show the move', () => ['raw-games', 'raw-games-differences'].every((s) => shows(alice.seen, s).blob_games.find((g) => g.game_id === id).moves !== '[]' && live(alice.seen).at(-1).id.startsWith('raw-games')));
	}, [alice]);
	await sameAsFresh(alice, game.page, `/blob/${id}`, 'a move');
	await game.page.close();
}

// 4. Somebody else's command that changes alice's row.
{
	const a = await open('admin', '/admin', { storageState: admin });
	await a.page.waitForLoadState('networkidle');
	const row = a.page.locator(`tr[data-todo-id="${archived}"]`);
	await step("admin archives alice's todo", async () => {
		await row.getByRole('button', { name: /force archive/i }).click();
		await until("alice's live todos show it", () => ['raw-todos', 'raw-todos-differences'].every((id) => shows(alice.seen, id).todos.some((t) => t.todo_id === archived && t.status === 'archived')));
	}, [alice]);
	await sameAsFresh(a, a.page, '/admin', 'the archive');
}

for (const u of clients) {
	check(live(u.seen).every((f) => !f.misfit), `${u.name}: every difference fitted`);
	const streams = [...u.seen.streams.values()].map((s) => `${s.operation} ${s.id}: ${s.frames}`);
	const ends = u.seen.frames.filter((f) => f.type === 'error' || f.type === 'complete');
	check(ends.length === 0 && u.seen.closed.length === 0 && u.seen.streams.size === (u === guest ? 2 : 6), `${u.name}: no live query ended or was opened again (${streams.join('; ')}; ended ${JSON.stringify(ends)}; sockets closed ${u.seen.closed.length})`);
	const found = await refusals(u.page);
	check(Array.isArray(found) && !found.some((e) => e.kind === 'differences-refused'), `${u.name}: the client refused no difference (${JSON.stringify(found).slice(0, 300)})`);
	log(`${u.name} console: ${JSON.stringify(u.seen.console.filter((c) => c.type !== 'debug').slice(0, 10))}`);
	await u.page.screenshot({ path: `${out}${tag}-${u.name}.png` });
}
writeFileSync(`${out}${tag}-frames.json`, JSON.stringify({ started, steps, clients: clients.map((u) => ({ name: u.name, frames: u.seen.frames, sent: u.seen.sent, console: u.seen.console })) }, null, 1));
await browser.close();
log(failures.length ? `FAILURES: ${failures.length}` : 'ALL PASSED');
process.exit(failures.length ? 1 : 0);
