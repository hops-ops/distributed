/** Run a renderer fixture with built assets, independent of the game server. */
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { resolve } from 'node:path';
import { chromium } from 'playwright';
import { AVATAR_BUNDLE } from '../../src/mobpit/avatars.ts';
import { webGpuArgs } from './webgpu-launch.mjs';

const assets = new URL('../../public/mobpit-renderer/', import.meta.url);
// Use the published pack for Play and the plain sources for model fixtures.
const sources = new URL('../../../renderer/', import.meta.url);
export const wardrobe = 'vesper/' + AVATAR_BUNDLE;

/** Pin renderer tests to the same candidate as perf:replay. Models stay local. */
export function rendererAsset(name) {
	const build = process.env.MOBPIT_RENDERER;
	if (name === 'mobpit_renderer.js' || name === 'mobpit_renderer_bg.wasm') {
		return build ? resolve(build, name) : fileURLToPath(new URL(name, assets));
	}
	if (name === wardrobe) return fileURLToPath(new URL(name, assets));
	if (name === 'vesper/kael.glb' || name === 'vesper/lyra.glb') return fileURLToPath(new URL(name, sources));
}

export async function evaluateRenderer(width, height, render, inputs) {
	const browser = await chromium.launch({
		channel: 'chromium', headless: true, executablePath: process.env.MOBPIT_CHROMIUM,
		args: webGpuArgs(process.env.MOBPIT_WEBGPU_SWIFTSHADER === '1')
	});
	try {
		// A fixed local view avoids simulation ticks, network timing and
		// browser requestAnimationFrame scheduling changing the sample count.
		const page = await browser.newPage();
		const errors = [];
		page.on('pageerror', e => errors.push(e.message));
		page.on('console', m => {
			if (m.type() === 'error' || /validation error|uncaptured|device lost/i.test(m.text())) errors.push(m.text());
		});
		await page.route('**/*', route => {
			const path = new URL(route.request().url()).pathname.slice(1);
			if (!path) return route.fulfill({
				contentType: 'text/html', body: `<!doctype html><canvas style="width:${width}px;height:${height}px"></canvas>`
			});
			const file = rendererAsset(path);
			if (!file) return route.fulfill({ status: 404 });
			const contentType = path.endsWith('.js') ? 'application/javascript'
				: path.endsWith('.wasm') ? 'application/wasm'
				: path === wardrobe ? 'application/octet-stream' : 'model/gltf-binary';
			return route.fulfill({ contentType, path: file });
		});
		await page.goto('http://127.0.0.1/');
		const result = await page.evaluate(render, inputs);
		assert.deepEqual(errors, []);
		return result;
	} finally {
		await browser.close();
	}
}
