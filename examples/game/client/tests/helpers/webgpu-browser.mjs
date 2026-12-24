/** Browser-only renderer checks share the real Mob Pit test services and a Vite proxy. */
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { mkdtemp, rm } from 'node:fs/promises';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { freePort } from './celld.mjs';
import { startPit } from './mobpit.mjs';

const CLIENT = fileURLToPath(new URL('../../', import.meta.url));

export async function startBrowserPit() {
	const server = await startPit('mobpit');
	let vite;
	let browser;
	let cacheDir;
	async function stop() {
		try {
			await browser?.close();
		} finally {
			try {
				// Closing Vite awaits its dependency optimizer and pending requests.
				await vite?.close();
			} finally {
				try {
					if (cacheDir) await rm(cacheDir, { recursive: true, force: true });
				} finally {
					await server.stop();
				}
			}
		}
	}
	try {
		const port = await freePort();
		// Each gateway has its own optimizer. Reusing its generated chunks
		// across harnesses can strand Babylon's lazy shader imports after a
		// WebGPU-to-WebGL navigation, especially following other renderer tests.
		cacheDir = await mkdtemp(join(CLIENT, 'node_modules', '.vite-webgpu-browser-'));
		// The test uses the already-generated client, exactly like the local
		// demo. Its own gateway and temp celld store isolate rollouts and kills.
		const saved = { GAME_CODEGEN: process.env.GAME_CODEGEN, GAME_DEMOS_SERVER: process.env.GAME_DEMOS_SERVER };
		try {
			process.env.GAME_CODEGEN = 'external';
			process.env.GAME_DEMOS_SERVER = server.httpUrl;
			vite = await createServer({
				root: CLIENT,
				cacheDir,
				optimizeDeps: { entries: ['index.html', 'mobpit/index.html', 'mobpit/webgpu/index.html', 'leaderboard/index.html'] },
				server: { host: '127.0.0.1', port, strictPort: true },
				logLevel: 'warn'
			});
		} finally {
			for (const [key, value] of Object.entries(saved)) {
				if (value === undefined) delete process.env[key];
				else process.env[key] = value;
			}
		}
		await vite.listen();
		const args = ['--enable-unsafe-webgpu'];
		if (process.env.MOBPIT_WEBGPU_SWIFTSHADER === '1') args.push('--use-gl=angle', '--use-angle=swiftshader');
		browser = await chromium.launch({
			channel: 'chromium',
			executablePath: process.env.MOBPIT_CHROMIUM,
			headless: true,
			args
		});
		const url = `http://127.0.0.1:${port}`;
		return {
			server,
			browser,
			url,
			stop
		};
	} catch (error) {
		try {
			await stop();
		} catch (cleanup) {
			throw new AggregateError([error, cleanup], 'Browser harness setup and teardown failed');
		}
		throw error;
	}
}

// Hold the target's Welcome and subsequent messages in order. Playwright's
// routeWebSocket also wraps unrelated observers. A fast handoff can close one
// before the relay opens it, then the relay delivers into a closed socket.
// Keep native sockets and intercept only the chosen room's incoming events.
function holdRoomMessages({ zone, ms, nextOnly }) {
	window.WebSocket = new Proxy(window.WebSocket, {
		construct(NativeSocket, args, newTarget) {
			const socket = Reflect.construct(NativeSocket, args, newTarget);
			if (new URL(socket.url).pathname !== `/zones/${zone}`) return socket;
			if (nextOnly) window.WebSocket = NativeSocket;

			const inbox = [];
			let timer;
			function detach() {
				clearTimeout(timer);
				socket.removeEventListener('message', hold);
				socket.removeEventListener('close', detach);
			}
			function release() {
				detach();
				for (const frame of inbox) {
					// A handler may retire the session during the flush.
					if (socket.readyState !== NativeSocket.OPEN) break;
					socket.dispatchEvent(new MessageEvent('message', frame));
				}
			}
			function hold(event) {
				event.stopImmediatePropagation();
				inbox.push({ data: event.data, origin: event.origin });
				if (inbox.length === 1) timer = setTimeout(release, ms);
			}
			socket.addEventListener('message', hold);
			socket.addEventListener('close', detach);
			return socket;
		}
	});
}

export async function delayRoomAdmission(page, zone, ms, { nextOnly = false } = {}) {
	const options = { zone, ms, nextOnly };
	if (nextOnly) await page.evaluate(holdRoomMessages, options);
	else await page.addInitScript(holdRoomMessages, options);
}

/** Separate contexts are separate players, even when both renderer pages use localhost. */
export async function openPit(harness, renderer, name, zone, params = {}, beforeNavigation) {
	const page = await harness.browser.newPage({ viewport: { width: 1280, height: 720 }, deviceScaleFactor: 1 });
	const errors = [];
	page.on('pageerror', (error) => errors.push(error.message));
	const path = renderer === 'webgpu' ? '/mobpit/webgpu/' : '/mobpit/';
	const query = new URLSearchParams({ name, zone, ...params });
	await beforeNavigation?.(page);
	await page.goto(`${harness.url}${path}?${query}`);
	await page.waitForFunction(
		() =>
			(window.mobpit?.pit?.hello() && window.mobpit?.pit?.me()?.predicted) || document.querySelector('#webgpu-status')?.hidden === false,
		null,
		{ timeout: 30_000 }
	);
	const failure = await page.evaluate(() => {
		const status = document.querySelector('#webgpu-status');
		return status && !status.hidden ? status.textContent : null;
	});
	if (failure) throw new Error(failure);
	if (new URL(page.url()).pathname !== path || (renderer === 'webgpu' && !await page.evaluate(() => !!window.mobpit?.renderer))) {
		throw new Error(`Requested ${renderer} renderer did not start`);
	}
	return { page, errors };
}
