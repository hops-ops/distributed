/**
 * Headless SvelteKit demo (production build, real `game-demos mobpit`
 * services, real `mobpit-service`, Mob Pit's rooms on a multi-node celld):
 * dev session sign-in → the page joins the entrance room with a
 * session-minted ticket → keyboard movement → orbit and attack a mob → the
 * celld Crawler cell commits it, its domain event goes through the cell
 * outbox and celld's Queue to the services' relay, onto the bus, and is
 * projected into `player_stats` → the `@live` GraphQL queries (MyStats,
 * bound to the session; Leaderboard) update without a reload, for the
 * killer and for a second signed-in player → both players walk through
 * doorways into other rooms (one on another celld node: the live map
 * shows each room's node) → the room they left goes dormant, then asleep
 * on the live minimap (`zone_activities` @live) → walking back restores it
 * (toast, minimap active) → a player who reloads, or closes the browser and
 * signs in again, is the same player in the same room at the same place →
 * the SSR HTML after a reload has the settled
 * numbers → the network panel's latency slider raises the RTT on every room
 * (and the server ghost trails the predicted player) → no page errors. The leaderboard is the services' Redis XP board,
 * served by mobpit-service's GraphQL board roots (SSR-seeded, `@live` from
 * the board change notices on the bus). Needs REDIS_URL.
 *
 * celld: a 3-node fleet in production mode on one RustFS bucket (docker
 * compose, `client/tests/helpers/fleet.mjs`) when docker and the aws CLI
 * are available (required with MOBPIT_FLEET_REQUIRED=1); otherwise a
 * single `celld dev` and the cross-node check is skipped.
 *
 * Ports: GAME_DEMOS_PORT (default 2967), SVELTEKIT_PORT (default 5573),
 * MOBPIT_SERVICE_PORT (default GAME_DEMOS_PORT + 2). Needs the lifecycle
 * build (`distributed build examples/game/server`, which runs `vite build`
 * with the generated `$distributed` client), the binaries
 * (GAME_DEMOS_BIN / MOBPIT_SERVICE_BIN, else `cargo run`), and celld
 * (CELLD_BIN, with the built `examples/game/cells` worker).
 */
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { generateKeyPairSync, randomBytes } from 'node:crypto';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import test from 'node:test';

import { BUTTON, KIND } from '../src/lib/generated/mobpit/index.ts';
import { chromium } from 'playwright';

import { startCelld } from '../../client/tests/helpers/celld.mjs';
import { startFleet } from '../../client/tests/helpers/fleet.mjs';
import { eventually } from '../../client/tests/helpers/demo-server.mjs';
import { teeChild } from '../../client/tests/helpers/diag.mjs';

const APP = fileURLToPath(new URL('..', import.meta.url));
const SERVER_DIR = fileURLToPath(new URL('../../server/', import.meta.url));
const GAME_PORT = Number(process.env.GAME_DEMOS_PORT ?? 2967);
const UI_PORT = Number(process.env.SVELTEKIT_PORT ?? 5573);
const SERVICE_PORT = Number(process.env.MOBPIT_SERVICE_PORT ?? GAME_PORT + 2);
const ORIGIN = `http://127.0.0.1:${UI_PORT}`;
const GRAPHQL = `http://127.0.0.1:${SERVICE_PORT}/graphql`;

/** The SvelteKit server's API signing key (private) and the service's JWKS (public). */
function apiKeys() {
	const { privateKey, publicKey } = generateKeyPairSync('ec', { namedCurve: 'P-256' });
	const kid = randomBytes(8).toString('hex');
	const priv = { ...privateKey.export({ format: 'jwk' }), kid, alg: 'ES256' };
	const pub = { ...publicKey.export({ format: 'jwk' }), kid, alg: 'ES256', use: 'sig' };
	return { signingJwk: JSON.stringify(priv), jwks: JSON.stringify({ keys: [pub] }) };
}

function start(command, args, options, ready) {
	const child = spawn(command, args, { ...options, stdio: ['ignore', 'pipe', 'pipe'] });
	teeChild(child, [command, ...args.slice(0, 1)].map((a) => basename(a)).join('-'));
	let output = '';
	const up = new Promise((resolve, reject) => {
		const onData = (chunk) => {
			output += chunk;
			if (ready.test(output)) resolve();
		};
		child.stdout.on('data', onData);
		child.stderr.on('data', onData);
		child.on('exit', (code) => reject(new Error(`${command} exited with ${code}:\n${output}`)));
	});
	return {
		up,
		output: () => output,
		async stop() {
			if (child.exitCode !== null || child.signalCode !== null) return;
			const exited = new Promise((resolve) => child.on('exit', resolve));
			child.kill('SIGTERM');
			const timer = setTimeout(() => child.kill('SIGKILL'), 5000);
			await exited;
			clearTimeout(timer);
		}
	};
}

/**
 * Largest frame-to-frame move (m) of the own world position / view beyond
 * what walking explains for the time between the two frames. Ordinary
 * walking reads near 0 at any frame rate. While a handoff is in flight the
 * SDK draws each input's predicted step whole, without the step blend
 * (5 m/s × 33 ms ≈ 0.167 m at 30 Hz), so the allowance is a step with
 * room to spare, plus f32 rounding where the position crosses into the next
 * room's coordinates. A real doorway jump is a room (40 m), or the bridge
 * starting at the prediction instead of what was drawn (up to four steps
 * after a stalled frame: 0.748 m in CI). A stall (a frame over 50 ms on the
 * frame clock or the draw clock) is not measured.
 */
const MAX_JUMP = 0.26;

/**
 * Walk `page`'s player through the doorway on `side`; resolves with the new
 * room once the handoff completed. Asserts the world stays continuous: the
 * own world position (= the view centre) never moves more than a tick's
 * walk between frames, across the doorway too (room-local positions would
 * jump by a whole room).
 */
async function walkThrough(page, side) {
	const goal = { east: [21, 1.7], west: [-21, 1.7], north: [1.7, 21], south: [1.7, -21] }[side];
	const room = () => page.evaluate(() => window.mobpit.pit.room());
	const world = () => page.evaluate(() => Object.values(window.mobpit.pit.position()));
	const deaths = () => page.evaluate(() => Number(window.pitTest.deaths ?? 0));
	const from = await room();
	for (let attempt = 1; ; attempt += 1) {
		// Measured only on a walk you survive: a death respawns you at a
		// spawn point (a cut by design, not a doorway jump).
		await page.waitForFunction(() => window.mobpit.pit.me()?.fields.dead === false, null, { timeout: 15_000 });
		const died = await deaths();
		await page.evaluate(() => (window.pitTest.jump = 0));
		const before = await world();
		const arrived = await walkInto(page, goal, room, from);
		// The new room's first snapshot, then the held prediction resumes there.
		await page.waitForSelector(`[data-testid=zone]:text-is("${arrived}")`, { state: 'attached', timeout: 10_000 });
		await page.waitForTimeout(500);
		if ((await deaths()) !== died) {
			assert.ok(attempt < 3, `died on every walk ${side} out of ${from}`);
			console.error(`walk ${side} out of ${from}: died on the way (attempt ${attempt}); walking again`);
			if (arrived !== from) {
				// Back (unmeasured), then the measured walk again.
				const back = { east: [-21, 1.7], west: [21, 1.7], north: [1.7, -21], south: [1.7, 21] }[side];
				await page.waitForFunction(() => window.mobpit.pit.me()?.fields.dead === false, null, { timeout: 15_000 });
				assert.equal(await walkInto(page, back, room, arrived), from);
				await page.waitForSelector(`[data-testid=zone]:text-is("${from}")`, { state: 'attached', timeout: 10_000 });
			}
			continue;
		}
		const jump = Number(await page.evaluate(() => window.pitTest.jump));
		const after = await world();
		const [dx, dy] = { east: [1, 0], west: [-1, 0], north: [0, 1], south: [0, -1] }[side];
		console.error(`doorway ${from} → ${arrived}: largest unexplained frame move ${jump} m, world ${before} → ${after}`);
		assert.ok(jump <= MAX_JUMP, `${from} → ${arrived}: the view jumped ${jump} m in one frame`);
		// Moved on in the doorway's direction, a few metres, not a room.
		const along = (after[0] - before[0]) * dx + (after[1] - before[1]) * dy;
		assert.ok(along > 0 && Math.hypot(after[0] - before[0], after[1] - before[1]) < 40, `${before} → ${after}`);
		return arrived;
	}
}

async function walkInto(page, goal, room, from) {
	const held = new Set();
	const hold = async (keys) => {
		for (const k of [...held]) if (!keys.includes(k)) (await page.keyboard.up(k), held.delete(k));
		for (const k of keys) if (!held.has(k)) (await page.keyboard.down(k), held.add(k));
	};
	let me;
	try {
		for (const start = Date.now(); Date.now() - start < 60_000; ) {
			const now = await room();
			if (now !== from) return now;
			me = await position(page);
			const [x, y] = me ?? [0, 0];
			const keys = [];
			if (goal[0] - x > 0.3) keys.push('KeyD');
			if (goal[0] - x < -0.3) keys.push('KeyA');
			if (goal[1] - y > 0.3) keys.push('KeyW');
			if (goal[1] - y < -0.3) keys.push('KeyS');
			await hold(keys);
			await page.waitForTimeout(80);
		}
		throw new Error(`walking to ${goal} out of ${from} timed out at ${me}`);
	} finally {
		await hold([]);
	}
}

/** Walk `page`'s player to room-local `goal` in its room (keyboard). */
async function walkTo(page, goal) {
	const held = new Set();
	const hold = async (keys) => {
		for (const k of [...held]) if (!keys.includes(k)) (await page.keyboard.up(k), held.delete(k));
		for (const k of keys) if (!held.has(k)) (await page.keyboard.down(k), held.add(k));
	};
	try {
		for (const start = Date.now(); Date.now() - start < 30_000; ) {
			const me = await position(page);
			const [x, y] = me ?? [0, 0];
			if (Math.hypot(goal[0] - x, goal[1] - y) < 0.6) return;
			const keys = [];
			if (goal[0] - x > 0.3) keys.push('KeyD');
			if (goal[0] - x < -0.3) keys.push('KeyA');
			if (goal[1] - y > 0.3) keys.push('KeyW');
			if (goal[1] - y < -0.3) keys.push('KeyS');
			await hold(keys);
			await page.waitForTimeout(60);
		}
		throw new Error(`walking to ${goal} timed out`);
	} finally {
		await hold([]);
	}
}

// Observe the actual 3D client. Keep test counters, camera setup and combat
// automation in Playwright, outside the player-facing render loop.
function observeGame(quiet) {
	let previous;
	const metrics = { deaths: 0, jump: 0, swings: 0, saves: 0, corrections: 0 };
	window.pitTest = metrics;
	function sample(now) {
		requestAnimationFrame(sample);
		const game = window.mobpit;
		const p = game?.pit.me()?.fields;
		if (!p) return;
		if (!metrics.ready) {
			// Bob watches the fight and tests admission. Give him the real
			// quiet-exploration input on every page, including after reload.
			// A mob can otherwise kill him in the doorway before the new
			// page paints, correctly sending him back to spawn. Ana fights
			// with the normal controls throughout.
			if (quiet) {
				const sendInput = game.client.sendInput.bind(game.client);
				game.client.sendInput = (input, dt) => sendInput({ ...input, buttons: input.buttons | quiet }, dt);
			}
			metrics.ready = true;
			game.setCamera(-Math.PI / 2, ...game.cameraState().slice(1, 3));
			game.pit.on('died', () => metrics.deaths++);
			game.pit.on('saved', (s) => { if (s.ok) metrics.saves++; });
			game.client.on('correction', () => metrics.corrections++);
		}
		const pos = game.pit.position();
		const speed = Math.hypot(p.vx, p.vy);
		const drawn = performance.now();
		if (previous && pos) {
			const dt = Math.max(now - previous.now, drawn - previous.drawn);
			if (dt <= 50) {
				const moved = Math.hypot(pos.x - previous.x, pos.y - previous.y);
				metrics.jump = Math.max(metrics.jump, moved - Math.max(previous.speed, speed) * dt / 1000);
			}
		}
		previous = pos && { ...pos, now, drawn, speed };
		if (p.swing > 0) metrics.swings++;
		const server = game.client.predictor?.authoritative();
		if (server) metrics.ghostGap = Math.hypot(server.x - p.x, server.y - p.y);
	}
	requestAnimationFrame(sample);
}

// Follow the nearest live mob with the real orbit camera. W moves toward
// it, Space swings the sword, and R fires along the camera heading.
async function hunt(page, goal, ranged = false) {
	const deadline = Date.now() + 90_000;
	try {
		while (!(await goal())) {
			assert.ok(Date.now() < deadline, 'combat goal timed out');
			const distance = await page.evaluate((kind) => {
				const game = window.mobpit;
				const me = game.pit.me()?.fields;
				if (!me || me.dead) return;
				const targets = game.client.render().filter(e => e.zoneId === game.pit.room() && e.kind === kind && !e.stale)
					.map(({ fields: m }) => ({ dx: m.x - me.x, dy: m.y - me.y, d: Math.hypot(m.x - me.x, m.y - me.y) }));
				const target = targets.sort((a, b) => a.d - b.d)[0];
				if (!target) return;
				game.setCamera(Math.atan2(-target.dy, -target.dx), ...game.cameraState().slice(1, 3));
				return target.d;
			}, KIND.mob);
			if (distance > (ranged ? 3 : 1.25)) await page.keyboard.down('KeyW');
			else await page.keyboard.up('KeyW');
			if (ranged) await page.keyboard.press('KeyR');
			else if (distance < 2) await page.keyboard.down('Space');
			else await page.keyboard.up('Space');
			await page.waitForTimeout(100);
		}
	} finally {
		await page.keyboard.up('KeyW');
		await page.keyboard.up('Space');
		await page.evaluate(() => window.mobpit.setCamera(-Math.PI / 2, ...window.mobpit.cameraState().slice(1, 3)));
	}
}

// The HUD smooths each pong into its previous RTT (gain 1/8). Polling
// that value on a timer can count a pong twice and carry startup stalls
// into the baseline. Compare fresh round trips and the displayed value
// separately. Each ping must have started after the change of settings.
async function networkRtt(page, phase, baseline) {
	const since = await page.evaluate(() => performance.now());
	const reading = await page.waitForFunction(({ since, phase, baseline }) => {
		const samples = window.mobpit.client.authority?.connection.clock.samples ?? [];
		const recent = samples.filter(s => s.at - s.rtt >= since).slice(-7);
		const hud = Number(document.querySelector('[data-testid=rtt]')?.textContent || NaN);
		if (recent.length < 7 || !Number.isFinite(hud)) return false;
		const median = Math.round(recent.map(s => s.rtt).sort((a, b) => a - b)[3]);
		if (phase === 'delayed' && (hud <= baseline.hud + 120 || median <= baseline.median + 120)) return false;
		if (phase === 'restored' && (hud >= baseline.hud + 60 || median >= baseline.median + 60)) return false;
		return { median, hud };
	}, { since, phase, baseline }, { timeout: phase === 'delayed' ? 20_000 : 15_000 }).catch(async (cause) => {
		if (cause.name !== 'TimeoutError') throw cause;
		const last = await page.evaluate(() => ({
			hud: document.querySelector('[data-testid=rtt]')?.textContent,
			pongs: window.mobpit.client.authority?.connection.clock.samples.slice(-7).map(s => Math.round(s.rtt))
		}));
		throw new Error(`RTT ${phase} timed out: ${JSON.stringify({ baseline, last })}`, { cause });
	});
	return reading.jsonValue();
}

const position = (page) => page.evaluate(() => {
	const me = window.mobpit?.pit.me()?.fields;
	return me && [me.x, me.y];
});
const wakesRooms = (page) => page.evaluate(() => window.mobpit.pit.wakeRooms());
const nearRooms = (page) => page.evaluate(() => Array.from(window.mobpit.pit.near()));

const roomStatus = (page, zone) => page.getAttribute(`[data-testid="room-${zone}"]`, 'data-status');

test('3D Mob Pit signs in, moves, fights, crosses celld rooms and streams live scores to two players', { timeout: 600_000 }, async () => {
	// The leaderboard is the Redis board the services write and
	// mobpit-service serves through its GraphQL board roots.
	const redisUrl = process.env.REDIS_URL;
	assert.ok(redisUrl, 'REDIS_URL is required: the SvelteKit leaderboard is the Redis board (docker compose up -d redis)');
	const redisPrefix = `mobpit-sveltekit-${randomBytes(6).toString('hex')}`;
	const dataDir = mkdtempSync(join(tmpdir(), 'mobpit-sveltekit-'));
	const busUrl = `sqlite:${join(dataDir, 'bus.db')}`;
	const keys = apiKeys();
	const bin = process.env.GAME_DEMOS_BIN;
	// The rooms and the Crawler cells run on celld; its outbox Queue relays
	// the domain events to the services, which publish them onto the bus.
	// Use the headless game's short idle grace. A lightning strike can
	// start a fire during the production 10 s grace and restart that
	// countdown. The room must still finish its work and actually sleep.
	const roomVars = { ZONE_DORMANT_AFTER_MS: '1000', ZONE_HIBERNATE_AFTER_MS: '2500' };
	const fleet = await startFleet({ relayPort: GAME_PORT, vars: roomVars });
	const celld = fleet ?? (await startCelld({ relayPort: GAME_PORT, vars: { ...roomVars, CELLD_ZONE_NODE: 'celld-dev' } }));
	const roomInfo = (zone) => fetch(`${celld.url}/zones/${zone}/info`).then(r => r.json());
	const roomsUrls = (fleet?.urls ?? [celld.url]).map((u) => u.replace(/^http/, 'ws')).join(',');
	const secret = celld.ticketSecret;
	const gameEnv = { ...process.env, ...celld.env, REDIS_URL: redisUrl, MOBPIT_REDIS_PREFIX: redisPrefix };
	const gameArgs = ['mobpit', '--port', String(GAME_PORT), '--data-dir', join(dataDir, 'local'), '--projection-bus', busUrl];
	const game = bin
		? start(bin, gameArgs, { env: gameEnv }, /LISTENING/)
		: start('cargo', ['run', '-q', '--', ...gameArgs], { cwd: SERVER_DIR, env: gameEnv }, /LISTENING/);
	const serviceEnv = {
		...process.env,
		BIND: `127.0.0.1:${SERVICE_PORT}`,
		DATABASE_URL: `sqlite:${join(dataDir, 'service.db')}?mode=rwc`,
		MOBPIT_BUS_URL: busUrl,
		REDIS_URL: redisUrl,
		MOBPIT_REDIS_PREFIX: redisPrefix,
		MOBPIT_API_ISSUER: 'mobpit-sveltekit',
		MOBPIT_API_AUDIENCE: 'mobpit-service',
		MOBPIT_API_JWKS: keys.jwks,
		MOBPIT_PROTOCOL_KEY: randomBytes(32).toString('hex'),
		MOBPIT_UI_ORIGINS: ORIGIN
	};
	const serviceBin = process.env.MOBPIT_SERVICE_BIN;
	const service = serviceBin
		? start(serviceBin, [], { env: serviceEnv }, /LISTENING/)
		: start('cargo', ['run', '-q', '-p', 'mobpit_service', '--bin', 'mobpit-service'], { cwd: SERVER_DIR, env: serviceEnv }, /LISTENING/);
	const ui = start(process.execPath, ['build'], {
		cwd: APP,
		env: {
			...process.env,
			PORT: String(UI_PORT),
			HOST: '127.0.0.1',
			ORIGIN,
			AUTH_SECRET: randomBytes(32).toString('hex'),
			GAME_DEV_AUTH: '1',
			GAME_TICKET_SECRET: secret,
			GAME_ZONES_URL: roomsUrls,
			// The ticket handler reads the player's last room (presence cell).
			CELLD_URL: celld.env.CELLD_URL,
			DISTRIBUTED_INTERNAL_SECRET: celld.env.DISTRIBUTED_INTERNAL_SECRET,
			MOBPIT_API_SIGNING_JWK: keys.signingJwk,
			MOBPIT_GRAPHQL_URL: GRAPHQL
		}
	}, /Listening on/);
	let browser;
	try {
		await Promise.all([game.up, service.up, ui.up]);

		// The read model refuses requests without a verified Bearer (no
		// identity headers are trusted).
		const forged = await fetch(GRAPHQL, {
			method: 'POST',
			headers: { 'content-type': 'application/json', 'x-user-id': 'dev-ana', 'x-roles': 'user' },
			body: JSON.stringify({ query: '{ player_stats { player_id xp } }' })
		});
		assert.equal(forged.status, 401);

		// No session → no ticket; a body cannot name the principal.
		const anonymous = await fetch(`${ORIGIN}/api/game/ticket`, {
			method: 'POST', headers: { origin: ORIGIN, 'content-type': 'application/json' }, body: '{"zone":"pit.0.0"}'
		});
		assert.equal(anonymous.status, 401);
		assert.equal(anonymous.headers.get('cache-control'), 'no-store');

		browser = await chromium.launch({
			args: ['--mute-audio'],
			...(process.env.MOBPIT_WEBGPU === '1' ? { channel: 'chromium', args: ['--mute-audio', '--enable-unsafe-webgpu'] } : {})
		});
		const errors = [];
		const signIn = async (username) => {
			const context = await browser.newContext({ viewport: { width: 920, height: 620 } });
			const p = await context.newPage();
			p.on('pageerror', (error) => errors.push(`${username} pageerror: ${error.message}`));
			p.on('console', (message) => {
				// A failed resource is reported with its URL below.
				if (message.type() === 'error' && !message.text().startsWith('Failed to load resource')) {
					errors.push(`${username} console: ${message.text()}`);
				}
			});
			p.on('response', (response) => {
				// The framework's browser reload lifecycle polls this `distributed
				// dev` side channel in every build; a production server answers 404
				// ("no lifecycle"), which the client treats as such.
				if (response.status() === 404 && new URL(response.url()).pathname === '/__distributed/lifecycle') return;
				if (response.status() >= 400) errors.push(`${username} ${response.status()} ${response.url()}`);
			});
			await p.addInitScript(observeGame, username === 'bob' ? BUTTON.explore : 0);
			await p.goto(ORIGIN);
			await p.fill('input[name=username]', username);
			await p.click('[data-testid=signin]');
			await p.waitForURL(`${ORIGIN}/pit`);
			await p.waitForFunction(() => window.pitTest?.ready || document.querySelector('[role="alert"]'), null, { timeout: 60_000 });
			assert.deepEqual(await p.locator('[role="alert"]').allTextContents(), []);
			console.error('rendered', username, await p.locator('#stage').getAttribute('data-renderer'));
			const scene = await p.evaluate(() => {
				const g = window.mobpit;
				return g.renderer ? g.renderer.triangles() : g.scene.getActiveMeshes().length;
			});
			assert.ok(scene > 0, 'the 3D renderer drew geometry');
			assert.equal(await p.textContent('[data-testid=user]'), username);
			return p;
		};
		const page = await signIn('ana');
		console.error('session established');
		const openMenu = async (p, panel) => {
			await p.getByTestId('menu').click();
			await p.getByRole('button', { name: panel, exact: true }).click();
		};
		const resume = async (p) => {
			await p.getByRole('button', { name: 'Return to game' }).click();
			await p.waitForFunction(() => document.activeElement === document.getElementById('stage'));
		};
		// With the session cookie: a ticket for the entrance (or a room the
		// player rejoins); a smuggled principal, something that is not a room
		// or a cross-site origin is refused.
		const cookie = (await page.context().cookies()).map((c) => `${c.name}=${c.value}`).join('; ');
		const ticket = (body, origin = ORIGIN) =>
			fetch(`${ORIGIN}/api/game/ticket`, { method: 'POST', headers: { cookie, origin, 'content-type': 'application/json' }, body: JSON.stringify(body) });
		const minted = await ticket({ zone: 'pit.0.0' });
		assert.equal(minted.status, 200);
		const claims = JSON.parse(Buffer.from((await minted.json()).ticket.split('.')[1], 'base64url').toString());
		assert.equal(claims.sub, 'dev-ana');
		assert.equal((await ticket({ zone: 'pit.0.0', principal: 'admin' })).status, 400);
		assert.equal((await ticket({ zone: 'pit-2' })).status, 409);
		assert.equal((await ticket({ zone: 'pit.3.-1' })).status, 200, 'rejoining a room');
		assert.equal((await ticket({ zone: 'pit.0.0' }, 'http://evil.example')).status, 403);

		// HUD: connected to the entrance room, RTT measured, WASM prediction loaded.
		await page.waitForSelector('[data-testid=status]:text-is("open")', { state: 'attached', timeout: 30_000 });
		assert.equal(await page.textContent('[data-testid=zone]'), 'pit.0.0');
		await page.waitForFunction(() => /^\d+$/.test(document.querySelector('[data-testid=rtt]')?.textContent ?? ''), null, { timeout: 10_000 });
		await page.waitForFunction(() => window.mobpit.client.predictor?.active);

		// The arena fills the viewport even when a menu is open. Demo UI
		// is opt-in and the menu never fires a shot or changes game settings.
		const viewport = page.viewportSize();
		const arena = page.locator('#stage');
		assert.deepEqual(await arena.boundingBox(), { x: 0, y: 0, ...viewport });
		assert.equal(await page.getByTestId('community').isVisible(), false);
		await openMenu(page, 'Inventory');
		assert.equal(await page.getByRole('region', { name: 'Inventory' }).isVisible(), true);
		assert.deepEqual(await arena.boundingBox(), { x: 0, y: 0, ...viewport });
		await page.keyboard.press('KeyN');
		assert.equal(await wakesRooms(page), true);
		await page.keyboard.press('Escape');
		await page.waitForSelector('dialog', { state: 'hidden' });
		await page.waitForFunction(() => document.activeElement === document.getElementById('stage'));

		// Movement (keyboard → predicted + authoritative position).
		await page.waitForFunction(() => window.pitTest.ready, null, { timeout: 10_000 });
		const start = await position(page);
		await page.keyboard.down('KeyD');
		await page.waitForFunction(([x, y]) => {
			const me = window.mobpit.pit.me()?.fields;
			return me && Math.hypot(me.x - x, me.y - y) > 0.5;
		}, start, { timeout: 10_000 });
		await page.keyboard.up('KeyD');
		const moved = await position(page);
		assert.ok(moved[0] > start[0] + 0.5 || Math.hypot(moved[0] - start[0], moved[1] - start[1]) > 0.5, `moved ${start} → ${moved}`);

		// The entrance has relief. Measure the jump from takeoff and check
		// the settled player against the actual floor at the landing point.
		const takeoff = await page.evaluate(() => window.mobpit.client.predictor.predicted().z);
		await page.keyboard.down('KeyQ');
		await page.waitForFunction((z) => window.mobpit.client.predictor.predicted().z > z + 0.5, takeoff, { timeout: 5_000 });
		await page.keyboard.up('KeyQ');
		await page.waitForFunction(() => {
			const { pit, client } = window.mobpit;
			const { x, y, z, vz } = client.predictor.predicted();
			if (vz !== 0) return false;
			const { seed, roomX, roomY } = pit.hello();
			const floor = pit.pures.floorPatch({ seed, roomX, roomY, x, y, radius: 0, rings: 1, segments: 4 })[0];
			return Math.abs(z - floor) < 0.001;
		}, null, { timeout: 5_000 });

		// Network panel: the latency slider sets the rooms' simulated network
		// (dev route → the cells worker's dev settings → every room on celld
		// delays its sockets); the RTT rises, the server ghost trails the
		// predicted player while walking, and it all drops back.
		const baseline = await networkRtt(page, 'baseline');
		assert.equal((await fetch(`${ORIGIN}/api/dev/netsim`)).status, 401, 'signed-out: no network control');
		await openMenu(page, 'Network');
		await page.locator('[data-testid=latency]').fill('100');
		await resume(page);
		await page.waitForSelector('[data-testid=netsim-status]:text-is("applied to every room")', { state: 'attached', timeout: 5_000 });
		const delayed = await networkRtt(page, 'delayed', baseline);
		await page.keyboard.down('KeyA');
		await page.waitForFunction(() => Number(window.pitTest.ghostGap ?? 0) > 0.3, null, { timeout: 5_000 });
		await page.keyboard.up('KeyA');
		await openMenu(page, 'Network');
		await page.locator('[data-testid=latency]').fill('0');
		await resume(page);
		const restored = await networkRtt(page, 'restored', baseline);
		console.error('Network panel with 100 ms one way, ghost gap > 0.3 m', { baseline, delayed, restored });
		assert.ok(await page.evaluate(() => window.pitTest.corrections) >= 0);

		// The world above the room (its hood's cell, the borough's weather):
		// nobody felled a boss yet, so the storm darkens the view.
		await page.waitForFunction(() => window.mobpit.pit.world()?.weather === 0);
		assert.equal(await page.textContent('[data-testid=hood-tier]'), '0');
		await page.waitForFunction(() => window.mobpit.renderer || window.mobpit.scene.fogEnd > window.mobpit.scene.fogStart, null, { timeout: 5_000 });

		// Attack: the server's swing reaches the client and the cone is drawn.
		await page.keyboard.down('Space');
		await page.waitForFunction(() => Number(window.pitTest.swings ?? 0) > 0, null, { timeout: 5_000 });
		await page.keyboard.up('Space');

		// A second signed-in player watches the same leaderboard.
		let bob = await signIn('bob');
		await bob.waitForSelector('[data-testid=leaderboard]', { state: 'attached' });
		assert.equal(await bob.locator('[data-testid=leaderboard] li', { hasText: 'ana' }).count(), 0);

		// Settled fact: orbit and attack a mob; the cell commits it (XP decided
		// by the cell); the domain event is projected into player_stats and the
		// @live queries push it — no reload, no zone profile/board events.
		assert.equal(await page.textContent('[data-testid=xp]'), '0');
		const navigations = [];
		page.on('framenavigated', (frame) => frame === page.mainFrame() && navigations.push(frame.url()));
		await hunt(page, async () => Number(await page.textContent('[data-testid=xp]')) > 0);
		await page.waitForFunction(() => window.pitTest.saves > 0);
		await page.waitForSelector('[data-testid=leaderboard] li.me', { state: 'attached', timeout: 15_000 });
		await page.waitForFunction(() => document.querySelector('[data-testid=unsaved]')?.textContent === '0', null, { timeout: 15_000 });
		// Every kill is saved; let the projection and the (debounced) live
		// push catch up: the shown numbers stop changing.
		let xp = -1;
		let kills = -1;
		for (let stable = 0, start = Date.now(); stable < 3; ) {
			assert.ok(Date.now() - start < 20_000, 'read model settles');
			await page.waitForTimeout(500);
			const now = [Number(await page.textContent('[data-testid=xp]')), Number(await page.textContent('[data-testid=kills]'))];
			stable = now[0] === xp && now[1] === kills ? stable + 1 : 0;
			[xp, kills] = now;
		}
		assert.ok([10, 25, 60].some((tier) => xp >= tier) && kills >= 1, `xp ${xp} kills ${kills}`);
		assert.deepEqual(navigations, [], 'the read model updated without a reload');

		// The other player's leaderboard (the Redis board via the GraphQL
		// board roots) updated live too: the zone server's board change
		// notice crossed the bus to mobpit-service, which pushed it.
		assert.equal(await bob.getAttribute('[data-testid=leaderboard]', 'data-live'), 'active');
		await bob.waitForFunction(
			(expected) => [...document.querySelectorAll('[data-testid=leaderboard] li')].some((li) => li.textContent === expected),
			`ana — ${xp} XP`,
			{ timeout: 15_000 }
		);

		// Aim the camera at the nearest mob and fire the laser. The
		// room rewinds the mobs to what she saw (lag compensation) and its
		// verdicts come back (green markers). First person turns the view.
		await hunt(page, () => page.evaluate(() => window.mobpit.pit.rangedStats.confirmedHits > 0), true);
		const shots = await page.evaluate(() => window.mobpit.pit.rangedStats);
		console.error(`laser: ${shots.shots} shots, ${shots.confirmedHits} confirmed hits`);
		await page.keyboard.press('KeyV');
		await page.waitForSelector('.pit-crosshair', { state: 'visible' });
		await page.keyboard.press('KeyV');
		await page.waitForSelector('.pit-crosshair', { state: 'hidden' });

		await page.waitForSelector('[data-testid=room-pit\\.0\\.0][data-status=active]', { state: 'attached', timeout: 15_000 });
		const nodeOf = async (p, zone) => {
			const room = p.getByTestId('room-' + zone);
			await p.waitForFunction(z => document.querySelector(`[data-testid="room-${z}"]`)?.dataset.node, zone);
			return room.getAttribute('data-node');
		};
		const entranceNode = await nodeOf(page, 'pit.0.0');
		// Ana walks east, Bob north: the entrance empties.
		assert.equal(await walkThrough(page, 'east'), 'pit.1.0');
		await page.waitForSelector('[data-testid=zone]:text-is("pit.1.0")', { state: 'attached', timeout: 10_000 });
		const eastNode = await nodeOf(page, 'pit.1.0');
		assert.equal(await walkThrough(bob, 'north'), 'pit.0.1');
		const northNode = await nodeOf(bob, 'pit.0.1');
		// Next door: Bob watches the 8 rooms around pit.0.1 (passively) and
		// sees the mobs of the awake ones — pit.1.0, where Ana is.
		await bob.waitForFunction(kind => window.mobpit.client.render().some(e => e.kind === kind && e.zoneId !== window.mobpit.pit.room()), KIND.mob, { timeout: 15_000 });
		await bob.waitForFunction(() => [...window.mobpit.pit.neighbours().values()].includes('watching'), null, { timeout: 15_000 });
		// Bob reloads, then closes the browser and signs in again: the same
		// player, back in pit.0.1 where he stood (the room kept his body
		// through the reload; the ticket handler chose his last room).
		const here = position;
		const sameSpot = async (p, what, at) => {
			await p.waitForSelector('[data-testid=zone]:text-is("pit.0.1")', { state: 'attached', timeout: 20_000 });
			await p.waitForSelector('[data-testid=status]:text-is("open")', { state: 'attached', timeout: 20_000 });
			await p.waitForFunction(() => window.pitTest.ready, null, { timeout: 10_000 });
			await p.waitForTimeout(300);
			const now = await here(p);
			console.error(`${what}: ${at} → ${now}`);
			assert.ok(Math.hypot(now[0] - at[0], now[1] - at[1]) < 0.3, `${what}: same place ${at} → ${now}`);
			assert.equal(await p.textContent('[data-testid=user]'), 'bob');
		};
		// Record a live, settled position. An unacknowledged walk frame
		// can be visible to the old page before it reaches the room.
		await bob.waitForFunction(() => {
			const { pit, client } = window.mobpit;
			const me = pit.me()?.fields;
			const server = client.predictor?.authoritative();
			return me && server && !me.dead && server.vx === 0 && server.vy === 0
				&& Math.hypot(me.x - server.x, me.y - server.y) < 0.1;
		}, null, { timeout: 10_000 });
		const bobAt = await here(bob);
		await bob.reload();
		await sameSpot(bob, 'bob reloads', bobAt);
		await bob.context().close();
		bob = await signIn('bob');
		await sameSpot(bob, 'bob signs in again in a new browser', bobAt);
		console.error(`rooms: pit.0.0 on ${entranceNode}, pit.1.0 on ${eastNode}, pit.0.1 on ${northNode}`);
		if (fleet !== null) {
			assert.ok(fleet.nodes.includes(entranceNode) && fleet.nodes.includes(eastNode), `${entranceNode} ${eastNode}`);
			assert.notEqual(eastNode, entranceNode, 'the doorway led into a room on another celld node');
		}
		// Both step away from the doorways they came through (standing in one
		// keeps the room behind it awake: "wake rooms in reach").
		// Ana stood next door while Bob reloaded: a mob may have killed her,
		// and a respawn puts her mid-room, out of reach of the doorway.
		await page.waitForFunction(() => window.mobpit.pit.me()?.fields.dead === false, null, { timeout: 15_000 });
		const anaAt = await here(page);
		if (Math.hypot(anaAt[0] + 17, anaAt[1]) > 4) {
			console.error(`ana at ${anaAt}, away from the doorway (died?): back to it`);
			await walkTo(page, [-17, 0]);
		}
		await page.waitForFunction(() => window.mobpit.pit.near().has('pit.0.0'), null, { timeout: 5_000 }).catch(() => {});
		assert.deepEqual(await nearRooms(page), ['pit.0.0'], `Ana at the doorway keeps the entrance awake (at ${await here(page)})`);
		await walkTo(page, [3, 3]);
		await walkTo(bob, [2, 1]);
		await page.waitForFunction(() => window.mobpit.pit.near().size === 0, null, { timeout: 10_000 });
		// The left room goes dormant, then asleep, live on both minimaps —
		// although Bob, next door, watches it (a passive watcher keeps no
		// room awake).
		await page.waitForSelector('[data-testid=room-pit\\.0\\.0][data-status=hibernated]', { state: 'attached', timeout: 30_000 }).catch(async (error) => {
			// Say who could be holding the room awake before failing.
			for (const [who, p] of [['ana', page], ['bob', bob]]) {
				const dead = await p.evaluate(() => window.mobpit.pit.me()?.fields.dead);
				console.error(`${who}: at ${await here(p)}, dead ${dead}, near [${await nearRooms(p)}], sees pit.0.0 ${await roomStatus(p, 'pit.0.0')}`);
			}
			// Each room's own account of what keeps it awake: the entrance and
			// the rooms next door (a mob of one visiting another keeps both
			// awake; `pendingWork` says which mob, where, after whom).
			for (const zone of ['pit.0.0', 'pit.1.0', 'pit.0.1']) {
				const info = await roomInfo(zone).catch((e) => ({ error: String(e) }));
				const { status, ticking, tick, activation, node, restored, droppedTicks, players, near, observers, pendingWork, factsInFlight, error: failed } = info;
				console.error(`${zone}: ${JSON.stringify({ status, ticking, tick, activation, node, restored, droppedTicks, players, near, observers, pendingWork, factsInFlight, failed })}`);
			}
			throw error;
		});
		await bob.waitForSelector('[data-testid=room-pit\\.0\\.0][data-status=hibernated]', { state: 'attached', timeout: 10_000 });
		assert.equal(await roomStatus(page, 'pit.1.0'), 'active');
		// Ana walks back: the entrance wakes from its snapshot.
		assert.equal(await walkThrough(page, 'west'), 'pit.0.0');
		await page.waitForSelector('.pit-toast:has-text("restored from hibernation")', { timeout: 15_000 });
		await page.waitForSelector('[data-testid=room-pit\\.0\\.0][data-status=active]', { state: 'attached', timeout: 15_000 });
		await bob.waitForSelector('[data-testid=room-pit\\.0\\.0][data-status=active]', { state: 'attached', timeout: 15_000 });
		// Proximity wake (on by default): walking up to the west doorway wakes
		// the room behind it, which never ran, before Ana gets there; N turns
		// it off and the room is let go.
		assert.equal(await wakesRooms(page), true, 'wake rooms in reach: on by default');
		await walkTo(page, [-3, 3]);
		await walkTo(page, [-13, 1.7]);
		await page.waitForFunction(() => window.mobpit.pit.near().has('pit.-1.0'), null, { timeout: 10_000 });
		await page.waitForSelector('[data-testid="room-pit.-1.0"][data-status=active]', { state: 'attached', timeout: 20_000 });
		assert.equal(await page.textContent('[data-testid=zone]'), 'pit.0.0', 'woken before the doorway');
		// An active map tile alone could also be a fire. Check that the
		// server sees this observer arrive and leave with no player inside.
		const westNear = (count) => eventually(async () => {
			const info = await roomInfo('pit.-1.0');
			return info.near === count && info.players === 0;
		}, 5_000, `pit.-1.0 with ${count} near observers and no players`);
		await westNear(1);
		console.error(`proximity wake: pit.-1.0 woke with Ana 7 m from its doorway (kept awake: ${await nearRooms(page)})`);
		await page.keyboard.press('KeyN');
		assert.equal(await wakesRooms(page), false);
		await page.waitForFunction(() => window.mobpit.pit.near().size === 0);
		await westNear(0);
		await page.waitForSelector('[data-testid="room-pit.-1.0"][data-status=hibernated]', { state: 'attached', timeout: 30_000 }).catch(async (error) => {
			const { status, ticking, near, players, pendingWork } = await roomInfo('pit.-1.0');
			console.error('pit.-1.0 after proximity release', { status, ticking, near, players, pendingWork });
			throw error;
		});
		await page.keyboard.press('KeyN');
		assert.equal(await wakesRooms(page), true);
		// A kill in the restored room settles and the read model follows live.
		const before = Number(await page.textContent('[data-testid=kills]'));
		await hunt(page, async () => Number(await page.textContent('[data-testid=kills]')) > before);
		await page.waitForFunction(() => document.querySelector('[data-testid=unsaved]')?.textContent === '0', null, { timeout: 15_000 });
		xp = -1;
		kills = -1;
		for (let stable = 0, start = Date.now(); stable < 3; ) {
			assert.ok(Date.now() - start < 20_000, 'read model settles again');
			await page.waitForTimeout(500);
			const now = [Number(await page.textContent('[data-testid=xp]')), Number(await page.textContent('[data-testid=kills]'))];
			stable = now[0] === xp && now[1] === kills ? stable + 1 : 0;
			[xp, kills] = now;
		}
		await bob.waitForFunction(
			(expected) => [...document.querySelectorAll('[data-testid=leaderboard] li')].some((li) => li.textContent === expected),
			`ana — ${xp} XP`,
			{ timeout: 15_000 }
		);

		// World events: the entrance's borough runs its own (scheduled by its
		// cell); the boroughs read model lists the running one live, and the
		// room shows it to its players.
		// (One with time to spare, so the room's view is checked while it runs.)
		await page.waitForFunction(
			() => Number(/(\d+) s left/.exec(document.querySelector('[data-testid=events] li[data-borough="0.0"]')?.textContent ?? '')?.[1] ?? 0) >= 8,
			null,
			{ timeout: 90_000 }
		);
		assert.equal(await page.getAttribute('[data-testid=events]', 'data-live'), 'active');
		console.error(`world event (read model, @live): ${await page.textContent('[data-testid=events] li[data-borough="0.0"]')}`);
		await page.waitForSelector('.pit-event', { state: 'attached', timeout: 10_000 });

		// Live content update (dev admin): every room freezes with the change
		// notes, switches to the pack and resumes; the page patches live.
		assert.equal(await page.getAttribute('[data-testid=content]', 'data-version'), '');
		const notes = 'Frostfall: slower, tougher mobs.';
		const started = await page.evaluate(
			(n) => fetch('/api/dev/rollout', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ version: 'frostfall', notes: n }) }).then((r) => r.status),
			notes
		);
		assert.equal(started, 200);
		await page.waitForSelector('.pit-freeze', { timeout: 10_000 });
		assert.match(await page.textContent('.pit-freeze'), /Frostfall: slower, tougher mobs\./);
		await page.waitForSelector('.pit-freeze', { state: 'hidden', timeout: 15_000 });
		await page.waitForFunction(() => document.querySelector('[data-testid=content]')?.getAttribute('data-version') === 'frostfall', null, { timeout: 5_000 });
		assert.equal(await page.textContent('[data-testid=world-content]'), 'Frostfall');
		assert.equal(await page.locator('.pit-stale').isVisible(), false, 'patched live');
		console.error(`content: rolled out ${await page.textContent('[data-testid=content]')} (froze with the notes, resumed)`);

		// SSR after a reload: the settled numbers are in the server HTML.
		const html = await page.evaluate(() => fetch('/pit', { headers: { accept: 'text/html' } }).then((r) => r.text()));
		assert.match(html, new RegExp(`data-testid="kills"[^>]*>${kills}<`));
		assert.match(html, new RegExp(`data-testid="xp"[^>]*>${xp}<`));
		assert.match(html, /ana — \d+ XP/);
		await page.reload();
		assert.equal(Number(await page.textContent('[data-testid=xp]')), xp, 'hydrated from the SSR seed');

		// Navigation away disposes the client (no errors, socket closed).
		await page.getByTestId('menu').click();
		await page.click('header a');
		await page.waitForURL(`${ORIGIN}/`);
		await page.waitForTimeout(300);
		assert.deepEqual(errors, []);
	} finally {
		await browser?.close();
		await ui.stop();
		await service.stop();
		await game.stop();
		await celld.stop();
		rmSync(dataDir, { recursive: true, force: true });
	}
});
