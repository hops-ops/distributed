/** Browser-only renderer checks share the real Mob Pit test services and a Vite proxy. */
import assert from 'node:assert/strict';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { fileURLToPath } from 'node:url';
import { freePort } from './celld.mjs';
import { startPit } from './mobpit.mjs';

const CLIENT = fileURLToPath(new URL('../../', import.meta.url));

export async function startBrowserPit() {
	const server = await startPit('mobpit');
	let vite;
	let browser;
	try {
		const port = await freePort();
		// The test uses the already-generated client, exactly like the local
		// demo. Its own gateway and temp celld store isolate rollouts and kills.
		const saved = { GAME_CODEGEN: process.env.GAME_CODEGEN, GAME_DEMOS_SERVER: process.env.GAME_DEMOS_SERVER };
		try {
			process.env.GAME_CODEGEN = 'external';
			process.env.GAME_DEMOS_SERVER = server.httpUrl;
			vite = await createServer({ root: CLIENT, server: { host: '127.0.0.1', port, strictPort: true }, logLevel: 'warn' });
		} finally {
			for (const [key, value] of Object.entries(saved)) {
				if (value === undefined) delete process.env[key];
				else process.env[key] = value;
			}
		}
		await vite.listen();
		const args = ['--enable-unsafe-webgpu'];
		if (process.env.MOBPIT_WEBGPU_SWIFTSHADER === '1') {
			// Match the signed-in host's headless Chromium configuration.
			args.push('--use-angle=swiftshader', '--enable-unsafe-swiftshader');
			if (process.platform === 'linux') args.push('--enable-features=Vulkan', '--disable-vulkan-surface');
			else args.push('--use-gl=angle');
		}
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
			async stop() {
				try {
					await browser.close();
				} finally {
					try {
						await vite.close();
					} finally {
						await server.stop();
					}
				}
			}
		};
	} catch (error) {
		await browser?.close();
		await vite?.close();
		await server.stop();
		throw error;
	}
}

/** Separate contexts are separate players, even when both renderer pages use localhost. */
export async function openPit(harness, renderer, name, zone, params = {}) {
	const page = await harness.browser.newPage({ viewport: { width: 1280, height: 720 }, deviceScaleFactor: 1 });
	const errors = [];
	page.on('pageerror', (error) => errors.push(error.message));
	const path = renderer === 'webgpu' ? '/mobpit/webgpu/' : '/mobpit/';
	const query = new URLSearchParams({ name, zone, ...params });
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

export async function alignWithDoorway(page) {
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
				Math.sign(start), { timeout: 10_000 });
		} finally {
			await page.keyboard.up(key);
		}
		await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve()))));
	}
	const offset = await y();
	assert.ok(Math.abs(offset) <= 1.5, `aligned with clear lane, y=${offset}`);
}
