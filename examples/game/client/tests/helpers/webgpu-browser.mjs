/** Browser-only renderer checks share the real Mob Pit test services and a Vite proxy. */
import assert from 'node:assert/strict';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { mkdtemp, rm } from 'node:fs/promises';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { freePort } from './celld.mjs';
import { startPit } from './mobpit.mjs';
import { webGpuArgs } from './webgpu-launch.mjs';

const CLIENT = fileURLToPath(new URL('../../', import.meta.url));

/** Exercise the software material path on the same WebGPU device as the rest of the suite. */
export const compactAdapter = page => page.addInitScript(() => {
	const configure = GPUCanvasContext.prototype.configure;
	GPUCanvasContext.prototype.configure = function (config) {
		if (!config.device.adapterInfo.isFallbackAdapter) {
			Object.defineProperty(config.device, 'adapterInfo', { value: { isFallbackAdapter: true } });
		}
		return configure.call(this, config);
	};
});

export async function startBrowserPit() {
	const server = await startPit('mobpit');
	let vite;
	const browsers = [];
	// Vite does not close what its proxy opened. One that the server never
	// answered would keep this process alive after its last test.
	const proxied = new Set();
	const configure = proxy => proxy.on('proxyReqWs', request => request.on('socket', socket => proxied.add(socket)));
	let cacheDir;
	async function stop() {
		try {
			await Promise.all(browsers.map(browser => browser.close()));
		} finally {
			try {
				// Closing Vite awaits its dependency optimizer and pending requests.
				await vite?.close();
			} finally {
				for (const socket of proxied) socket.destroy();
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
		cacheDir = await mkdtemp(join(CLIENT, 'node_modules', '.vite-webgpu-browser-'));
		// The test uses the already-generated client, exactly like the local
		// demo. Its own gateway and temp celld store isolate rollouts and kills.
		const saved = { GAME_CODEGEN: process.env.GAME_CODEGEN, GAME_DEMOS_SERVER: process.env.GAME_DEMOS_SERVER };
		try {
			process.env.GAME_CODEGEN = 'external';
			process.env.GAME_DEMOS_SERVER = server.httpUrl;
			vite = await createServer({
				root: CLIENT,
				// Only the isolated renderer fixtures accept scene and profiling overrides.
				resolve: { alias: { './launch.ts': join(CLIENT, 'tests/helpers/scene-options.mjs') } },
				cacheDir,
				optimizeDeps: { entries: ['index.html', 'mobpit/index.html', 'leaderboard/index.html'] },
				server: { host: '127.0.0.1', port, strictPort: true, proxy: { '/zones': { configure } } },
				logLevel: 'warn'
			});
		} finally {
			for (const [key, value] of Object.entries(saved)) {
				if (value === undefined) delete process.env[key];
				else process.env[key] = value;
			}
		}
		await vite.listen();
		const url = `http://127.0.0.1:${port}`;
		// An independent player can have its own GPU process while sharing
		// the server and its celld store with the other players.
		async function newBrowser() {
			const browser = await chromium.launch({
				channel: 'chromium',
				executablePath: process.env.MOBPIT_CHROMIUM,
				headless: true,
				args: webGpuArgs(process.env.MOBPIT_WEBGPU_SWIFTSHADER === '1')
			});
			browsers.push(browser);
			browser.on('context', context => context.on('console', message => {
				if (message.text().includes('Mob Pit WebGPU renderer failed')) console.warn(message.text());
			}));
			return { server, browser, url };
		}
		return { ...await newBrowser(), newBrowser, stop };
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
function holdRoomMessages({ zone, ms, nextOnly, onDemand, playerOnly }) {
	window.WebSocket = new Proxy(window.WebSocket, {
		construct(NativeSocket, args, newTarget) {
			const socket = Reflect.construct(NativeSocket, args, newTarget);
			if (new URL(socket.url).pathname !== `/zones/${zone}`) return socket;
			// A watcher can reach the doorway before the driver. Delay only
			// the authority when measuring the handoff input queue.
			if (playerOnly && window.mobpit?.client.authority?.zoneId !== zone) return socket;
			if (nextOnly) window.WebSocket = NativeSocket;

			let armed = !onDemand;
			if (onDemand) window.holdRoomUpdates = () => {
				armed = true;
				// A null delay keeps the room paused until the input under test.
				if (ms === null) window.releaseRoomUpdates = release;
			};
			const inbox = [];
			let timer;
			function detach() {
				clearTimeout(timer);
				socket.removeEventListener('message', hold);
				socket.removeEventListener('close', detach);
			}
			function release() {
				detach();
				for (const frame of inbox.splice(0)) {
					// A handler may retire the session during the flush.
					if (socket.readyState !== NativeSocket.OPEN) break;
					socket.dispatchEvent(new MessageEvent('message', frame));
				}
			}
			function hold(event) {
				if (!armed) return;
				event.stopImmediatePropagation();
				inbox.push({ data: event.data, origin: event.origin });
				if (inbox.length === 1 && ms !== null) timer = setTimeout(release, ms);
			}
			socket.addEventListener('message', hold);
			socket.addEventListener('close', detach);
			return socket;
		}
	});
}

export async function delayRoomAdmission(page, zone, ms, { nextOnly = false, onDemand = false, playerOnly = false } = {}) {
	const options = { zone, ms, nextOnly, onDemand, playerOnly };
	if (nextOnly) await page.evaluate(holdRoomMessages, options);
	else await page.addInitScript(holdRoomMessages, options);
}

/** What the page shows, once all of it has its shaders and the arrival screen has faded. */
export async function picture(page, options) {
	const frames = () => page.evaluate(async () => { for (let i = 0; i < 2; i++) await new Promise(requestAnimationFrame); });
	await frames();
	await page.waitForFunction(() => window.mobpit?.feel?.().complete !== false && !document.querySelector('.pit-arrival'),
		null, { timeout: 60_000 });
	await frames();
	return page.screenshot(options);
}

/** Stall display callbacks without stalling the connection or the input clock. */
export function delayDisplay(page) {
	return page.addInitScript(() => {
		const draw = window.requestAnimationFrame.bind(window);
		window.requestAnimationFrame = callback => draw(function frame(time) {
			if (window.holdingDisplay) draw(frame);
			else callback(time);
		});
	});
}

/** Keep the buttons of each command, by whether the player could see the place. */
export function recordCommands({ holdInitial = false } = {}) {
	let mobpit;
	const sent = window.sent = { pending: [], playable: [], initial: [] };
	Object.defineProperty(window, 'mobpit', {
		get: () => mobpit,
		set(value) {
			mobpit = value;
			const { client, pit } = value;
			const send = client.sendInput.bind(client);
			client.sendInput = (input, ...rest) => {
				const arrival = pit.arrival.snapshot();
				sent[arrival?.status]?.push(input.buttons);
				const seq = send(input, ...rest);
				if (seq !== undefined && arrival?.kind === 'initial' && arrival.status === 'pending') {
					sent.initial.push(performance.now());
				}
				return seq;
			};
			if (holdInitial) {
				const report = pit.reportArrivalFrame;
				pit.reportArrivalFrame = frame => {
					const attempt = pit.arrival.snapshot();
					if (attempt?.kind !== 'initial' || attempt.id !== frame.attempt) return report(frame);
					// Hold the last complete picture. Later uploads can temporarily
					// clear scene readiness and the next callback can be seconds away.
					if (frame.sceneReady && frame.playerRendered) {
						window.releaseInitialArrival = () => {
							pit.reportArrivalFrame = report;
							report(frame); // Revalidate the player, connection and controls now.
							return pit.arrival.snapshot();
						};
					}
					report({ ...frame, sceneReady: false });
				};
			}
		}
	});
}

/** Separate contexts are separate players, even when both pages use localhost. */
export async function openPit(harness, name, zone, params = {}, beforeNavigation, pageOptions = {}) {
	const page = await harness.browser.newPage({ viewport: { width: 1280, height: 720 }, deviceScaleFactor: 1, ...pageOptions });
	const errors = [];
	page.on('pageerror', (error) => errors.push(error.message));
	const path = '/mobpit/';
	const query = new URLSearchParams({ name, zone, ...params });
	// A browser lists 250 files that a page loaded, and forgets the ones after that.
	await page.addInitScript(() => performance.setResourceTimingBufferSize(10_000));
	await beforeNavigation?.(page);
	await page.goto(`${harness.url}${path}?${query}`, { waitUntil: 'commit' });
	// The first page has a new Vite serve all of its modules, and then the game begins. On a
	// busy machine the modules alone have taken more than half a minute.
	await page.waitForFunction(
		() =>
			(window.mobpit?.pit?.hello() && window.mobpit?.pit?.me()?.predicted) || document.querySelector('#webgpu-status')?.hidden === false,
		null, { timeout: 60_000 }
	);
	const failure = await page.evaluate(() => {
		const status = document.querySelector('#webgpu-status');
		return status && !status.hidden ? status.textContent : null;
	});
	if (failure) throw new Error(failure);
	if (new URL(page.url()).pathname !== path || !await page.evaluate(() => !!window.mobpit?.renderer)) {
		throw new Error('WebGPU did not start');
	}
	return { page, errors };
}

export async function alignWithDoorway(page, timeout = 10_000) {
	const y = () => page.evaluate(() => window.mobpit.pit.me().fields.y);
	// The two rooms share a clear east-west lane along y=0.
	// A fixed key pulse can fall entirely between frames on a software GPU.
	// Hold until the player reaches or crosses the centre, then let braking settle.
	for (let attempt = 0; attempt < 3; attempt++) {
		const start = await y();
		if (Math.abs(start) <= 0.55) break;
		const key = start > 0 ? 'KeyS' : 'KeyW';
		await page.keyboard.down(key);
		try {
			await page.waitForFunction(sign => sign * window.mobpit.pit.me().fields.y <= 0.55,
				Math.sign(start), { timeout });
		} finally {
			await page.keyboard.up(key);
		}
		await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve()))));
	}
	const offset = await y();
	assert.ok(Math.abs(offset) <= 1.5, `aligned with clear lane, y=${offset}`);
}
