// Render the picker directly through the WebGPU fitting room, with the models
// that build.sh dressed in their photographed skin and fabrics. The sprite
// sheets are checked in so ordinary builds never need a browser or GPU.
import assert from 'node:assert/strict';
import { writeFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import { resolve } from 'node:path';
import { choose, cutHair, presets } from '../../client/src/mobpit/outfit.ts';

const client = fileURLToPath(new URL('../../client/', import.meta.url));
const build = resolve(process.argv[2] ?? resolve(client, 'public/mobpit-renderer'));
const { chromium } = createRequire(resolve(client, 'package.json'))('playwright');
const browser = await chromium.launch({
	channel: 'chromium',
	headless: true,
	args: process.platform === 'darwin' ? ['--use-angle=metal'] : []
});
try {
	const page = await browser.newPage();
	const errors = [];
	page.on('pageerror', (e) => errors.push(e.message));
	page.on('console', (m) => {
		if (m.type() === 'error' || /validation error|uncaptured|device lost/i.test(m.text()))
			errors.push(m.text());
	});
	await page.route('**/*', (route) => {
		const key = new URL(route.request().url()).pathname.slice(1);
		if (key === '')
			return route.fulfill({
				body: '<!doctype html><canvas id="base" width="96" height="64"></canvas><canvas id="portrait" width="880" height="900"></canvas>',
				contentType: 'text/html'
			});
		if (['kael.glb', 'lyra.glb'].includes(key))
			return route.fulfill({
				path: fileURLToPath(new URL('../target/' + key, import.meta.url)),
				contentType: 'model/gltf-binary'
			});
		if (['mobpit_renderer.js', 'mobpit_renderer_bg.wasm'].includes(key))
			return route.fulfill({
				path: resolve(build, key),
				contentType: key.endsWith('js') ? 'text/javascript' : 'application/wasm'
			});
		return route.fulfill({ status: 404 });
	});
	await page.goto('http://127.0.0.1/');
	const catalog = await page.evaluate(async () => {
		const { default: init, PitRenderer } = await import('/mobpit_renderer.js');
		await init();
		const renderer = await PitRenderer.mount(document.querySelector('#base'), false);
		const parts = await Promise.all(
			['kael', 'lyra'].map(
				async (name) => new Uint8Array(await (await fetch('/' + name + '.glb')).arrayBuffer())
			)
		);
		renderer.setAvatars(...parts);
		window.stage = await renderer.fittingRoom(document.querySelector('#portrait'), false);
		window.renderer = renderer;
		return JSON.parse(renderer.wardrobeCatalog());
	});
	const { hair, beard, hairColor } = Object.fromEntries(catalog.features.map((f) => [f.key, f]));
	const kits = presets(catalog);
	const steps = [];
	for (const look of catalog.starters) {
		const plain = choose(choose(look, beard, 0), hairColor, 2);
		const style = (id, gear = catalog.everyday) =>
			cutHair({ look: plain, gear, physique: 0 }, hair, catalog, id);
		steps.push({
			hair: catalog.collection.hair.map((_, i) => style(i)),
			outfits: catalog.collection.sets.map(([label, id]) => style(id, kits[label]))
		});
	}
	for (const key of ['hair', 'outfits']) {
		const items = steps.flatMap((frame) => frame[key]);
		const bytes = await page.evaluate(
			({ items, heads }) => {
				const source = document.querySelector('#portrait');
				const cols = 4,
					w = heads ? 192 : 168,
					h = heads ? 166 : 182;
				const sheet = document.createElement('canvas');
				sheet.width = cols * w;
				sheet.height = Math.ceil(items.length / cols) * h;
				const ctx = sheet.getContext('2d', { alpha: false });
				ctx.imageSmoothingQuality = 'high';
				for (const [i, { look, gear }] of items.entries()) {
					const yaw = heads ? -0.52 : -0.26;
					for (let frame = 0; frame < 3; frame++)
						window.stage.draw(look, gear, yaw, heads ? 1 : 0, 0, 16, 0, 0, 0, 0, 0, 0);
					const crop = heads ? [46, 39, 788, 682] : [69, 45, 742, 804];
					ctx.drawImage(source, ...crop, (i % cols) * w, Math.floor(i / cols) * h, w, h);
				}
				return sheet.toDataURL('image/webp', 0.92);
			},
			{ items, heads: key === 'hair' }
		);
		assert.deepEqual(errors, []);
		assert.ok(bytes.startsWith('data:image/webp;base64,'));
		const file = resolve(client, 'src/mobpit/' + key + '.webp');
		await writeFile(file, Buffer.from(bytes.split(',')[1], 'base64'));
		console.log(items.length, 'previews in', file);
	}
	await page.evaluate(() => {
		window.stage.free();
		window.renderer.dispose();
		window.renderer.free();
	});
} finally {
	await browser.close();
}
