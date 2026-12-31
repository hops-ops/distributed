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
		const args = ['--enable-unsafe-webgpu'];
		if (process.env.MOBPIT_WEBGPU_SWIFTSHADER === '1') args.push('--use-gl=angle', '--use-angle=swiftshader');
		browser = await chromium.launch({
			channel: 'chromium',
			executablePath: process.env.MOBPIT_CHROMIUM,
			headless: true,
			args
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

export async function openScene(harness, settings = {}, viewport = { width: 1280, height: 720 }) {
	const page = await harness.browser.newPage({ viewport, deviceScaleFactor: 1 });
	const errors = [];
	page.on('pageerror', (error) => errors.push(error.message));
	const url = new URL('/three-scene/', harness.url);
	url.search = new URLSearchParams(settings);
	await page.goto(url.href);
	await page.waitForFunction(() => window.threeScene?.renderer?.info, null, { timeout: 90_000 });
	return { page, errors };
}
