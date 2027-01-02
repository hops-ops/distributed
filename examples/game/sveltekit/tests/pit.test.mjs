/** Authenticated WebGPU smoke on the actual Celld, Redis and GraphQL services.
 * The standalone game tests cover combat, handoffs, prediction and recovery.
 * Here we verify the SvelteKit host binds admission and queries to the session
 * across a renderer failure and a fresh browser session.
 */
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createHash, generateKeyPairSync, randomBytes } from 'node:crypto';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import test from 'node:test';

import { chromium } from 'playwright';
import { AIRFIELD_ZONE, KIND } from '../src/lib/generated/mobpit/index.ts';

import { RANGE_ZONE } from '../../client/src/mobpit/arms/yard-site.ts';
import { webGpuArgs } from '../../client/tests/helpers/webgpu-launch.mjs';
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

// Publish a tiny second release to this tab. Exercise the real watcher,
// integrity checks and document reload without replacing the shared server.
async function deploy(page, playing) {
	const meta = page.locator('meta[name="distributed-program"]');
	const before = await meta.getAttribute('content');
	const { application, contractId, sequence } = JSON.parse(decodeURIComponent(before));
	const hash = value => createHash('sha256').update(value).digest('hex');
	const path = '/release.txt';
	const sha256 = hash('ready');
	const programId = hash(JSON.stringify([1, application, contractId, [[path, sha256]]]));
	const target = { application, programId, contractId, sequence: sequence + 1 };
	const after = encodeURIComponent(JSON.stringify(target));
	let broken = playing;
	let downloads = 0;
	await page.route('**/__distributed/program', route => route.fulfill({ json: target }));
	await page.route('**/__distributed/program/assets', route => route.fulfill({
		json: { version: 1, ...target, assets: [{ path, sha256 }] }
	}));
	await page.route('**' + path, route => {
		downloads++;
		return route.fulfill({ body: broken ? 'incomplete' : 'ready' });
	});
	// Change only the next document's stamp, leaving its network origin
	// intact for Chromium's local WebSocket permission checks.
	await page.addInitScript(content => {
		const observer = new MutationObserver(() => {
			const tag = document.head?.querySelector('meta[name="distributed-program"]');
			if (tag) {
				observer.disconnect();
				tag.content = content;
			}
		});
		observer.observe(document, { childList: true, subtree: true });
	}, after);
	await page.evaluate(() => window.dispatchEvent(new Event('online')));
	if (playing) {
		const update = page.getByRole('button', { name: 'Update & rejoin' });
		await update.waitFor();
		assert.equal(downloads, 0);
		await update.press('Enter');
		const retry = page.getByRole('button', { name: 'Retry update' });
		await retry.waitFor();
		assert.equal(await meta.getAttribute('content'), before);
		broken = false;
		await retry.press('Enter');
	}
	await page.locator('meta[name="distributed-program"][content="' + after + '"]').waitFor({ state: 'attached' });
	assert.ok(downloads > 0);
}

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

test('guest names are display-only and only the signed cookie resumes a guest', async () => {
	const ui = start(process.execPath, ['build'], {
		cwd: APP,
		env: {
			...process.env,
			PORT: String(UI_PORT), HOST: '127.0.0.1', ORIGIN,
			AUTH_SECRET: randomBytes(32).toString('hex'),
			GAME_DEV_AUTH: '', GAME_TICKET_SECRET: randomBytes(32).toString('hex'),
			MOBPIT_API_SIGNING_JWK: apiKeys().signingJwk,
			DISTRIBUTED_PROGRAM_SEQUENCE: '1'
		}
	}, /Listening on/);
	try {
		await ui.up;
		const guest = async () => {
			const response = await fetch(ORIGIN, {
				method: 'POST', redirect: 'manual', headers: { origin: ORIGIN, accept: 'text/html' },
				body: new URLSearchParams({ providerId: 'guest', username: 'Scout', redirectTo: '/pit' })
			});
			assert.equal(new URL(response.headers.get('location'), ORIGIN).pathname, '/pit');
			return response.headers.getSetCookie().map(c => c.split(';')[0]).join('; ');
		};
		const subject = async cookie => {
			const response = await fetch(`${ORIGIN}/api/game/ticket`, {
				method: 'POST', headers: { cookie, origin: ORIGIN, 'content-type': 'application/json' },
				body: JSON.stringify({ zone: 'pit.0.0' })
			});
			assert.equal(response.status, 200);
			const claims = JSON.parse(Buffer.from((await response.json()).ticket.split('.')[1], 'base64url'));
			assert.equal(claims.name, 'Scout');
			assert.match(claims.sub, /^guest-/);
			return claims.sub;
		};
		const cookie = await guest();
		const first = await subject(cookie);
		assert.equal(await subject(cookie), first);
		assert.notEqual(await subject(await guest()), first);
	} finally {
		await ui.stop();
	}
});

test('authenticated WebGPU room and live read models for two players', { timeout: 1_200_000 }, async () => {
	// A software renderer translates every shader again on each of the five pages
	// here, for minutes in all. A timeout should say where they went.
	const began = performance.now();
	const step = (name) => console.log(`${((performance.now() - began) / 1000).toFixed(1).padStart(6)} s  ${name}`);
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
	// Park the disconnected player promptly while a software renderer starts.
	// A live body is vulnerable to mobs during the reconnect grace period.
	const roomVars = { ZONE_HIBERNATE_AFTER_MS: '2500', ZONE_RECONNECT_GRACE_MS: '250' };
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
		step('servers listen');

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

		const gpuArgs = ['--mute-audio', ...webGpuArgs(process.platform === 'linux' || process.env.MOBPIT_WEBGPU_SWIFTSHADER === '1')];
		browser = await chromium.launch({ channel: 'chromium', args: gpuArgs });
		const probe = await browser.newPage();
		// Preserve only the two named trips through sign-in, including behind OIDC.
		for (const [city, query] of [['1', '?city=1'], ['0', '?city=0'], ['other', '']]) {
			await probe.goto(`${ORIGIN}/pit?city=${city}&zone=pit.9.9&name=guest`);
			await probe.waitForURL(`${ORIGIN}/${query}`);
			assert.equal(await probe.locator('input[name=redirectTo]').first().inputValue(), '/pit' + query);
		}
		await probe.goto(`${ORIGIN}/pit?fight=street&zone=pit.9.9&name=guest`);
		await probe.waitForURL(`${ORIGIN}/?city=1`);
		assert.equal(await probe.locator('input[name=redirectTo]').first().inputValue(), '/pit?city=1');
		await probe.getByText('Game files ready').waitFor();
		await probe.fill('#name', 'River');
		await deploy(probe, false);
		await probe.waitForFunction(() => document.querySelector('#name')?.value === 'River');
		const gpu = await probe.evaluate(async () => {
			const adapter = await navigator.gpu?.requestAdapter().catch(() => null);
			if (!adapter) return null;
			const { isFallbackAdapter, vendor, architecture, description } = adapter.info;
			return { fallback: isFallbackAdapter || /swiftshader|llvmpipe|software/i.test([vendor, architecture, description].join(' ')), vendor, architecture, description };
		});
		await probe.close();
		assert.ok(gpu, 'WebGPU adapter required');
		const errors = [];
		const rendererWarnings = [];
		const rendererAssets = new Set();
		const signIn = async (username) => {
			// Keep the CSS layout intact and use the same SwiftShader pixel
			// budget as the WebGPU doorway checks.
			const context = await browser.newContext(gpu?.fallback ? {
				viewport: { width: 800, height: 540 }, deviceScaleFactor: 0.25
			} : {});
			const p = await context.newPage();
			if (gpu?.fallback) p.setDefaultNavigationTimeout(90_000);
			p.on('pageerror', (error) => errors.push(`${username} pageerror: ${error.message}`));
			p.on('console', (message) => {
				if (message.type() === 'warning' && /Mob Pit WebGPU renderer failed|Fitting room (unavailable|draw failed)/.test(message.text())) {
					rendererWarnings.push(`${username}: ${message.text()}`);
				}
				// A failed resource is reported with its URL below.
				if (message.type() === 'error' && !message.text().startsWith('Failed to load resource') &&
					!message.text().includes('simulated renderer failure')) {
					errors.push(`${username} console: ${message.text()}`);
				}
			});
			p.on('response', (response) => {
				if (response.url().startsWith(`${ORIGIN}/mobpit-renderer/mobpit_renderer`)) rendererAssets.add(response.url());
				// The framework's browser reload lifecycle polls this `distributed
				// dev` side channel in every build; a production server answers 404
				// ("no lifecycle"), which the client treats as such.
				if (response.status() === 404 && new URL(response.url()).pathname === '/__distributed/lifecycle') return;
				if (response.status() >= 400) errors.push(`${username} ${response.status()} ${response.url()}`);
			});
			// Keep one download pending across the name form. The loading
			// screen must pick it up without a second request.
			const wardrobe = Promise.withResolvers();
			const started = p.waitForRequest('**/vesper/vesper-v3.zst');
			let requests = 0;
			await p.route('**/vesper/vesper-v3.zst', async route => {
				requests++;
				await wardrobe.promise;
				await route.continue();
			});
			await p.goto(ORIGIN, { waitUntil: 'domcontentloaded' });
			await p.locator('input[name=username]').waitFor();
			await p.fill('input[name=username]', username);
			const progress = p.getByRole('progressbar', { name: 'Game files' });
			await progress.waitFor();
			assert.ok(Number(await progress.getAttribute('max')) > 0);
			try {
				await started;
				await p.waitForFunction(() => document.querySelector('progress[aria-label="Game files"]')?.value > 0);
				assert.equal(requests, 1);
				await p.click('[data-testid=signin]');
				await p.waitForURL(`${ORIGIN}/pit`, { waitUntil: 'commit' });
				await p.getByText('Downloading characters & outfits', { exact: true }).waitFor();
				await p.getByText(/^0\.0 \/ [1-9]\d*\.\d MB$/).first().waitFor();
				assert.equal(requests, 1);
			} finally {
				wardrobe.resolve();
			}
			// Wait for consumption before the test follows a different bookmark.
			// Leaving at redirect time would cancel the just-released body.
			await p.waitForFunction(() => {
				const bar = document.querySelector('progress[aria-label="Game files"]');
				return !bar || bar.value === bar.max;
			});
			assert.equal(requests, 1);
			await p.unroute('**/vesper/vesper-v3.zst');
			assert.equal(await p.textContent('[data-testid=user]'), username);
			step(`${username} signed in`);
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

		// SwiftShader can keep processing input and network events while
		// Chromium withholds animation callbacks. Use real keyboard controls
		// and poll on the simulation clock there. Hardware keeps pointer tests.
		const tick = gpu?.fallback ? { polling: 50 } : {};
		// A picture counts once all its shaders are translated. Without a graphics card
		// that takes minutes.
		const ready = { ...tick, timeout: gpu?.fallback ? 300_000 : 45_000 };
		const activate = async control => {
			if (!gpu?.fallback) return control.click();
			await control.waitFor();
			assert.ok(await control.isEnabled());
			// Pressing a link also waits for the navigation to commit.
			await control.press('Enter', { timeout: ready.timeout });
		};
		const characters = new Map();
		const waitForGame = async (p, room = 'pit.0.0') => {
			const report = (step) => (error) => {
				throw new Error(`${step} at ${p.url()}: ${[...rendererWarnings, ...errors].join(' | ')}`, { cause: error });
			};
			// On software adapters the private canvas owns the first frame.
			// Wait for the player before editing and the world after saving.
			await p.waitForFunction(() => window.mobpit?.pit.hello() && window.mobpit.pit.me()?.predicted,
				null, ready).catch(report('Player did not initialize'));
			step(`player in ${room}`);
			const backend = await p.evaluate(() => window.mobpit.renderer.info());
			assert.match(backend, /three-rs-wasm.*WebGPU/i);
			assert.equal(await p.evaluate(() => window.mobpit.pit.room()), room);
			assert.equal(await p.evaluate(() => window.mobpit.api.last), undefined, 'no guest ticket');
			{
				const username = await p.textContent('[data-testid=user]');
				const panel = p.getByRole('dialog', { name: 'Your character' });
				await p.waitForSelector('.vr-launch:enabled', { state: 'attached' });
				if (!characters.has(username)) {
					await panel.locator('canvas[data-rendered]').waitFor({ timeout: ready.timeout })
						.catch(report('Character preview did not render'));
					step('character preview');
					const body = username === 'ana' ? 'Woman' : 'Man';
					await activate(panel.getByRole('button', { name: 'Body · ' + body, exact: true }));
					const shape = username === 'ana' ? 'Lean' : 'Broad';
					await activate(panel.getByRole('button', { name: shape, exact: true }));
					const seat = panel.locator('[data-field=seat] input');
					const seatSetting = username === 'ana' ? -7 : -3;
					assert.equal(await seat.inputValue(), String(seatSetting));
					await activate(panel.getByRole('button', { name: 'Equipment', exact: true }));
					await activate(panel.getByRole('button', { name: 'Training', exact: true }));
					await activate(panel.getByRole('button', { name: 'Create character' }));
					await panel.waitFor({ state: 'hidden', timeout: ready.timeout })
						.catch(report('Character save did not finish'));
					await p.waitForFunction(() => window.mobpit.pit.me()?.fields.gear === 22, null, ready);
					const { look, physique } = await p.evaluate(() => window.mobpit.pit.me().fields);
					assert.equal(look & 1, Number(body === 'Woman'));
					// A confirmed account retains its own shape across sign-in and room changes.
					assert.equal((physique >>> 20) & 15, seatSetting & 15);
					characters.set(username, { look, physique });
					step('character saved');
				} else {
					await p.waitForFunction(({ look, physique }) => {
						const me = window.mobpit.pit.me()?.fields;
						return me?.gear === 22 && me.look === look && me.physique === physique;
					}, characters.get(username), tick);
					assert.equal(await panel.isVisible(), false, 'the account already has a saved character');
				}
			}
			await p.waitForFunction(() => {
				const game = window.mobpit;
				if (!game?.pit.hello() || !game.pit.me()?.predicted) return false;
				// Geometry can be ready before the player and room reach the screen.
				return game.pit.arrival.snapshot()?.status === 'playable' &&
					game.renderer.triangles() > 0;
			}, null, ready).catch(report('World did not render'));
			step(`world drawn by ${backend.split(' ')[0]}`);
			// A software renderer still works on that picture, for longer than the next
			// click may take.
			if (gpu?.fallback) {
				await p.evaluate(() => document.querySelector('canvas#stage').getContext('webgpu')
					.getConfiguration().device.queue.onSubmittedWorkDone());
				step('picture finished');
			}
		};
		const checkShoulder = async p => {
			assert.deepEqual(await p.evaluate(() => {
				const { renderer: r, pit } = window.mobpit;
				const [bearing, , radius] = r.cameraState();
				const behind = Math.cos(bearing - pit.me().fields.face) < -0.999;
				return [r.view(), r.cameraPreset(), radius, behind];
			}), ['third', 'exploration', 1.95, true]);
		};
		await waitForGame(page);
		await checkShoulder(page);
		{
			// Preloads, imports and wasm-bindgen must agree on one build.
			const files = [...rendererAssets].map(url => new URL(url));
			assert.deepEqual(files.map(url => basename(url.pathname)).sort(), ['mobpit_renderer.js', 'mobpit_renderer_bg.wasm']);
			assert.match(files[0].search, /^\?v=[a-f0-9]+$/);
			assert.equal(files[0].search, files[1].search);

			await page.waitForFunction(() => window.mobpit.renderer.habitatRooms() > 0, null, ready);
			await activate(page.getByRole('button', { name: 'World controls', exact: true }));
			await page.locator('#habitat-controls').waitFor();
			await activate(page.getByRole('button', { name: 'Close world controls' }));
			await page.locator('#habitat-controls').waitFor({ state: 'hidden' });
			await activate(page.getByRole('button', { name: 'Choose companion' }));
			await activate(page.getByRole('button', { name: /Bramble · Dog/ }));
			await page.locator('.pit-companion[data-pet="3"]').waitFor();
			await page.keyboard.press('Minus');
			await page.waitForFunction(() => window.mobpit.pit.me()?.fields.pet === 11, null, tick);
		}
		// The SvelteKit player stats use the signed-in GraphQL identity.
		await activate(page.locator('.player-data summary'));
		await page.getByTestId('xp').waitFor();
		assert.ok(Number.isFinite(Number(await page.getByTestId('xp').textContent())));
		const cityLink = page.getByRole('link', { name: 'Visit Coppercross' });
		assert.equal(await cityLink.getAttribute('href'), '/pit?city=1');
		// Exercise the signed route even on the slow software adapter.
		const market = await fetch(`${ORIGIN}/pit?city=1&zone=pit.9.9`, { headers: { cookie }, redirect: 'manual' });
		assert.equal(market.status, 200);
		assert.ok((await market.text()).includes('href="/pit?city=0"'), 'the signed market has a return link');
		if (!gpu?.fallback) {
			await activate(page.locator('.player-data summary'));
			await page.keyboard.press('KeyM');
			const mapTrip = page.locator('.chart-visit');
			await mapTrip.waitFor();
			assert.equal(await mapTrip.getAttribute('href'), '/pit?city=1');
			await activate(mapTrip);
			await waitForGame(page, 'pit.20.-60');
			await page.waitForFunction(() => window.mobpit.renderer.streetStats()[6] > 4, null, ready);
			await activate(page.locator('.player-data summary'));
			await activate(page.getByRole('link', { name: 'Return to entrance' }));
			await waitForGame(page);
			await activate(page.locator('.player-data summary'));
		}
		{
			// Enter the airfield in the same account, on foot, and leave
			// through its HUD. The signed character must travel both ways.
			await activate(page.getByRole('link', { name: 'Fly at Kestrel Sound' }));
			await page.waitForURL(`${ORIGIN}/pit?airfield=1`);
			await waitForGame(page, AIRFIELD_ZONE);
			await page.waitForFunction(kind => {
				const { pit, client, renderer } = window.mobpit;
				return pit.arrival.snapshot()?.status === 'playable' && renderer.avatarStats()[0] > 0 &&
					client.render().filter(e => e.kind === kind).length === 4;
			}, KIND.aircraft, { ...tick, timeout: 90_000 });
			assert.equal(await page.evaluate(() => window.mobpit.pit.me().fields.motor & 15), 0);
			assert.equal(await page.evaluate(() => window.mobpit.pit.me().fields.pet), 0, 'Bramble waits at home');
			assert.equal(await page.locator('.pit-companion').isVisible(), false);
			assert.equal(await page.textContent('[data-testid=user]'), 'ana');
			// The renderer lives for the whole document. A speculative fetch
			// for this route can race the reload and fail as the field unloads.
			const exits = [];
			const recordExit = request => {
				const url = new URL(request.url());
				if (url.origin === ORIGIN && url.searchParams.get('airfield') === '0') exits.push(request.resourceType());
			};
			page.on('request', recordExit);
			await activate(page.getByRole('link', { name: /Leave field/ }));
			await page.waitForURL(`${ORIGIN}/pit?airfield=0`);
			page.off('request', recordExit);
			assert.deepEqual(exits, ['document'], 'leave the field in a single navigation');
			await waitForGame(page);
			await page.waitForFunction(() => window.mobpit.renderer.habitatRooms() > 0, null, ready);
			// Restored from the account on a new page without a guest identity.
			await page.waitForFunction(() => window.mobpit.pit.me()?.fields.pet === 11, null, tick);
			await page.locator('.pit-companion[data-pet="3"][data-appearance="11"]').waitFor();
			await page.keyboard.press('Digit7');
			await page.waitForFunction(() => window.mobpit.pit.me()?.fields.pet === 4, null, tick);
			await page.keyboard.press('Digit9');
			await activate(page.getByRole('button', { name: 'Recall companion' }));
			await page.waitForFunction(() => window.mobpit.pit.me()?.fields.pet === 0, null, tick);
			await activate(page.locator('.player-data summary'));
		}
		// SwiftShader shares a GPU process across contexts. Even after
		// closing Ana's page, queued draws can stall the compositor
		// on Bob's sign-in page. Give him a fresh software renderer.
		if (gpu?.fallback) {
			await browser.close();
			browser = await chromium.launch({ channel: 'chromium', args: gpuArgs });
		}
		let bob = await signIn('bob');
		// Stale bookmarks cannot select a different renderer or terrain.
		await bob.goto(`${ORIGIN}/pit?world=grid&renderer=babylon&zone=pit.9.9&quality=legacy`, { waitUntil: 'commit' });
		await waitForGame(bob);
		assert.ok(await bob.evaluate(() => window.mobpit.renderer.habitatRooms() > 0));
		// The second session receives a different verified principal.
		const bobCookie = (await bob.context().cookies()).map((c) => `${c.name}=${c.value}`).join('; ');
		const bobTicket = await fetch(`${ORIGIN}/api/game/ticket`, {
			method: 'POST', headers: { cookie: bobCookie, origin: ORIGIN, 'content-type': 'application/json' },
			body: JSON.stringify({ zone: 'pit.0.0' })
		});
		assert.equal(bobTicket.status, 200);
		const bobClaims = JSON.parse(Buffer.from((await bobTicket.json()).ticket.split('.')[1], 'base64url').toString());
		assert.equal(bobClaims.sub, 'dev-bob');
		// Capture a settled, acknowledged position away from the spawn point.
		// A client-side predicted walk can otherwise race the reconnect.
		const settled = async (p) => {
			await p.waitForFunction(() => {
				const { pit, client } = window.mobpit;
				const me = pit.me()?.fields;
				const server = client.predictor?.authoritative();
				return me && server && !me.dead && server.vx === 0 && server.vy === 0
					&& Math.hypot(me.x - server.x, me.y - server.y) < 0.1;
			}, null, { ...tick, timeout: 15_000 });
			return p.evaluate(() => {
				const { x, y } = window.mobpit.pit.me().fields;
				return [x, y];
			});
		};
		const start = await settled(bob);
		await bob.keyboard.down('KeyA');
		try {
			await bob.waitForFunction(([x, y]) => {
				const me = window.mobpit.pit.me()?.fields;
				return me && Math.hypot(me.x - x, me.y - y) > 1;
			}, start, { ...tick, timeout: 10_000 });
		} finally {
			await bob.keyboard.up('KeyA');
		}
		const at = await settled(bob);
		const checkBob = async () => {
			const now = await settled(bob);
			assert.ok(Math.hypot(now[0] - at[0], now[1] - at[1]) < 0.3, `Bob rejoined at ${now}, expected ${at}`);
			assert.equal(await bob.textContent('[data-testid=user]'), 'bob');
		};
		// A broken module must leave the session on the same page.
		await bob.route('**/mobpit-renderer/mobpit_renderer.js*', route => route.fulfill({
			contentType: 'text/javascript', body: 'throw new Error("simulated renderer failure")'
		}));
		await bob.goto(`${ORIGIN}/pit?name=guest&zone=pit.9.9&old=1`, { waitUntil: 'commit' });
		await bob.getByRole('alert').filter({ hasText: 'WebGPU' }).waitFor();
		assert.equal(bob.url(), `${ORIGIN}/pit?name=guest&zone=pit.9.9&old=1`);
		assert.equal(await bob.textContent('[data-testid=user]'), 'bob');
		await bob.context().close();
		bob = await signIn('bob');
		{
			// Signed-in practice visits keep the session, ignore guest zone
			// overrides and resume the field on leaving the range.
			await bob.goto(`${ORIGIN}/pit?range=1&zone=pit.9.9&name=guest`, { waitUntil: 'commit' });
			await bob.waitForFunction(() => window.mobpit?.firearms?.().training.place === 'range' &&
				window.mobpit?.renderer?.firearmStats()[3] > 1, null, { ...tick, timeout: 90_000 });
			assert.equal(await bob.evaluate(() => window.mobpit.pit.room()), RANGE_ZONE);
			assert.equal(await bob.evaluate(() => window.mobpit.renderer.habitatRooms()), 0);
			const primary = await bob.evaluate(() => window.mobpit.firearms().weapon);
			assert.equal(await bob.evaluate(() => window.mobpit.api.last), undefined);
			assert.equal(await bob.textContent('[data-testid=user]'), 'bob');
			await bob.keyboard.press('KeyL');
			await activate(bob.locator('nav [data-act=travel]'));
			// Reproduce a slow first draw without a wall-clock sleep. The field
			// must send its exploration preference before rendering resumes.
			await bob.addInitScript(() => {
				const raf = window.requestAnimationFrame.bind(window);
				window.requestAnimationFrame = callback => raf(function frame(time) {
					const game = window.mobpit;
					if (game?.renderer && !game.client.authority?.connection.lastSeq) raf(frame);
					else callback(time);
				});
			});
			await activate(bob.locator('[data-place=field]'));
			await bob.waitForURL(`${ORIGIN}/pit`, { waitUntil: 'commit' });
			await bob.waitForFunction(() => window.mobpit?.client.authority?.connection.lastSeq > 0,
				null, { polling: 50, timeout: ready.timeout });
			await waitForGame(bob);
			await checkBob();
			await bob.waitForFunction((weapon) => {
				const { renderer, firearms } = window.mobpit;
				const arm = firearms();
				return renderer.habitatRooms() > 0 && renderer.firearmStats()[3] > 1 &&
					arm.training.place === 'field' && arm.weapon === weapon && (arm.arms & 15) !== 0;
			}, primary, { ...tick, timeout: 90_000 });

			// Verify the update restores Bob's field position before travelling
			// to Coppercross, which has a different spawn.
			await deploy(bob, true);
			await waitForGame(bob);
			await checkBob();

			// A street visit is a trip to the city as the authenticated
			// character. A guest name and an arbitrary zone cannot override it.
			await bob.goto(`${ORIGIN}/pit?fight=street&zone=pit.9.9&name=guest`, { waitUntil: 'commit' });
			// A new page translates the world shaders again on SwiftShader.
			// Let the signed character and first picture finish before waiting
			// for the pedestrians and their motion bank on the next frame.
			await waitForGame(bob, 'pit.20.-60');
			await bob.waitForFunction(() => {
				const street = window.mobpit.fight();
				return street.loaded && street.people.length > 0;
			}, null, ready);
			step('street ready');
			assert.equal(await bob.textContent('[data-testid=user]'), 'bob');
			assert.equal(await bob.evaluate(() => window.mobpit.fight().locked), 0);
			assert.equal(await bob.evaluate(() => window.mobpit.fight().status), undefined);
			await checkShoulder(bob);
			const start = await bob.evaluate(() => window.mobpit.pit.me().fields);
			await bob.keyboard.down('w');
			try {
				await bob.waitForFunction(({ x, y }) => {
					const p = window.mobpit.pit.me().fields;
					return Math.hypot(x - p.x, y - p.y) > 0.2;
				}, { x: start.x, y: start.y }, tick);
			} finally {
				await bob.keyboard.up('w');
			}
			// The previous destination equipped a firearm. Make sure the
			// signed street visit really accepts hand-to-hand inputs.
			await bob.waitForFunction(() => {
				const m = window.mobpit, s = m.fight(), me = m.pit.me().fields;
				// Meet a walker coming into range. A departing pedestrian can
				// legitimately escape the jab between focus and contact.
				const p = s.people.find(p => p.available && p.distance < 1.25 &&
					Math.abs(p.z - me.z) < 0.2 && (p.x - me.x) * p.vx + (p.y - me.y) * p.vy <= 0);
				if (!p) return false;
				m.renderer.setCameraBearing(Math.atan2(me.y - p.y, me.x - p.x) + 0.42);
				return s.near === p.id && p.visible;
			}, null, ready);
			await bob.keyboard.press('Tab');
			const target = await bob.evaluate(() => window.mobpit.fight().locked);
			assert.ok(target > 0);
			await bob.keyboard.press('j');
			await bob.waitForFunction(id => {
				const s = window.mobpit.fight();
				return s.locked === id && s.people.some(p => p.id === id && p.hostile && p.hp < 100);
			}, target, ready);
			assert.equal(await bob.textContent('[data-testid=user]'), 'bob');
		}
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
