/** Authenticated WebGPU smoke on the actual Celld, Redis and GraphQL services.
 * The standalone game tests cover combat, handoffs, prediction and recovery.
 * Here we verify the SvelteKit host binds admission and queries to the session
 * while using the same three-rs-wasm renderer as the standalone demo.
 */
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { generateKeyPairSync, randomBytes } from 'node:crypto';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import test from 'node:test';

import { chromium } from 'playwright';

import { startCelld } from '../../client/tests/helpers/celld.mjs';
import { startFleet } from '../../client/tests/helpers/fleet.mjs';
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

test('authenticated WebGPU room and live read models for two players', { timeout: 600_000 }, async () => {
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
	const roomVars = { ZONE_HIBERNATE_AFTER_MS: '2500' };
	const fleet = await startFleet({ relayPort: GAME_PORT, vars: roomVars });
	const celld = fleet ?? (await startCelld({ relayPort: GAME_PORT, vars: { ...roomVars, CELLD_ZONE_NODE: 'celld-dev' } }));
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
			DISTRIBUTED_PROGRAM_SEQUENCE: '1',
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

		const gpuArgs = ["--mute-audio", "--enable-unsafe-webgpu"];
		if (process.platform === 'linux') gpuArgs.push('--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--enable-features=Vulkan', '--disable-vulkan-surface');
		browser = await chromium.launch({ channel: 'chromium', args: gpuArgs });
		const probe = await browser.newPage();
		await probe.goto(ORIGIN);
		const gpu = await probe.evaluate(async () => {
			const adapter = await navigator.gpu?.requestAdapter().catch(() => null);
			if (!adapter) return null;
			const { isFallbackAdapter, vendor, architecture, description } = adapter.info;
			return { fallback: isFallbackAdapter || /swiftshader|llvmpipe|software/i.test([vendor, architecture, description].join(' ')), vendor, architecture, description };
		});
		await probe.close();
		const requireGpu = process.env.MOBPIT_WEBGPU_REQUIRED === '1';
		if (requireGpu) assert.ok(gpu, 'WebGPU adapter required');
		const errors = [];
		const rendererWarnings = [];
		const signIn = async (username) => {
			const context = await browser.newContext();
			const p = await context.newPage();
			p.on('pageerror', (error) => errors.push(`${username} pageerror: ${error.message}`));
			p.on('console', (message) => {
				if (message.type() === 'warning' && message.text().includes('Mob Pit WebGPU renderer failed')) {
					rendererWarnings.push(`${username}: ${message.text()}`);
				}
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
			await p.goto(ORIGIN);
			await p.locator('input[name=username]').waitFor();
			await p.fill('input[name=username]', username);
			await p.click('[data-testid=signin]');
			await p.waitForURL(`${ORIGIN}/pit`);
			assert.equal(await p.textContent('[data-testid=user]'), username);
			return p;
		};
		const page = await signIn('ana');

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

		const waitForWebGpu = async (p) => {
			await p.waitForFunction(() => {
				const game = window.mobpit;
				return Boolean(game?.renderer && game.pit?.hello() && game.pit.me()?.predicted) ||
					document.querySelector('#webgpu-status')?.hidden === false;
			}, null, { timeout: 45_000 }).catch(async (error) => {
				throw new Error(`WebGPU did not initialize: ${await p.locator('#webgpu-status').textContent().catch(() => '')}; browser: ${errors.join(' | ')}`, { cause: error });
			});
			if (!(await p.locator('#webgpu-status').isHidden())) {
				const status = await p.locator('#webgpu-status').textContent();
				assert.match(status, /WebGPU.*failed/i);
				// Software adapters on headless CI can expose WebGPU but fail to
				// initialize or sustain the renderer. Keep authenticated ticket and
				// read-model coverage in that environment. GPU-required runs must render.
				assert.ok(!requireGpu && (!gpu || gpu.fallback), `${status}; adapter: ${JSON.stringify(gpu)}; ${rendererWarnings.join(' | ')}`);
				assert.match(rendererWarnings.at(-1) ?? '', /WebGPU mount failed|WebGPU adapter unavailable|Device lost:/);
				console.log(`WebGPU unavailable on CI adapter ${JSON.stringify(gpu)}: ${rendererWarnings.join(' | ')}`);
				return;
			}
			assert.match(await p.evaluate(() => window.mobpit.renderer.info()), /three-rs-wasm.*WebGPU/);
			assert.equal(await p.evaluate(() => window.mobpit.pit.room()), 'pit.0.0');
		};
		await waitForWebGpu(page);
		const bob = await signIn('bob');
		await waitForWebGpu(bob);
		// The second session receives a different verified principal.
		const bobCookie = (await bob.context().cookies()).map((c) => `${c.name}=${c.value}`).join('; ');
		const bobTicket = await fetch(`${ORIGIN}/api/game/ticket`, {
			method: 'POST', headers: { cookie: bobCookie, origin: ORIGIN, 'content-type': 'application/json' },
			body: JSON.stringify({ zone: 'pit.0.0' })
		});
		assert.equal(bobTicket.status, 200);
		const bobClaims = JSON.parse(Buffer.from((await bobTicket.json()).ticket.split('.')[1], 'base64url').toString());
		assert.equal(bobClaims.sub, 'dev-bob');
		await page.reload();
		await waitForWebGpu(page);
		// The SvelteKit player stats use the signed-in GraphQL identity.
		await page.locator('.player-data summary').click();
		await page.getByTestId('xp').waitFor();
		assert.ok(Number.isFinite(Number(await page.getByTestId('xp').textContent())));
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
