/** Vite + Chromium for the second `distributed_game_three` consumer. No game server. */
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { fileURLToPath } from 'node:url';
import { freePort } from './celld.mjs';

const CLIENT = fileURLToPath(new URL('../../', import.meta.url));

export async function startSceneBrowser() {
	const port = await freePort();
	const saved = process.env.GAME_CODEGEN;
	let vite;
	let browser;
	try {
		process.env.GAME_CODEGEN = 'external';
		vite = await createServer({ root: CLIENT, cacheDir: 'node_modules/.vite-three-scene-browser', server: { host: '127.0.0.1', port, strictPort: true }, logLevel: 'warn' });
		await vite.listen();
		// Headed Chromium on this VM presents the WebGPU canvas. Headless
		// SwiftShader leaves a blank canvas and readback fails to map.
		const headed = Boolean(process.env.DISPLAY) && process.env.THREE_SCENE_HEADLESS !== '1';
		browser = await chromium.launch({
			channel: 'chromium',
			executablePath: process.env.MOBPIT_CHROMIUM,
			headless: !headed,
			args: ['--enable-unsafe-webgpu', '--ignore-gpu-blocklist']
		});
		return {
			browser,
			url: `http://127.0.0.1:${port}`,
			async stop() {
				try {
					await browser.close();
				} finally {
					await vite.close();
				}
			}
		};
	} catch (error) {
		await browser?.close();
		await vite?.close();
		throw error;
	} finally {
		if (saved === undefined) delete process.env.GAME_CODEGEN;
		else process.env.GAME_CODEGEN = saved;
	}
}

export async function openScene(harness) {
	const page = await harness.browser.newPage({ viewport: { width: 1280, height: 720 }, deviceScaleFactor: 1 });
	const errors = [];
	page.on('pageerror', (error) => errors.push(error.message));
	await page.goto(`${harness.url}/three-scene/`);
	await page.waitForFunction(() => window.threeScene?.renderer?.info, null, { timeout: 30_000 });
	return { page, errors };
}
