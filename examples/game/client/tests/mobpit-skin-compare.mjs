// Close-ups of Kael in the fitting room, painted and photographed skin side
// by side. Both columns use one renderer build and the same frames.
//
//     node tests/mobpit-skin-compare.mjs [attached.glb] [out] [renderer build]
//
// attached.glb comes from ../renderer/vesper/attach.mjs. The defaults are
// what ../renderer/build.sh leaves behind.
import assert from 'node:assert/strict';
import { createReadStream } from 'node:fs';
import { mkdir, writeFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';

import { choose, cutHair } from '../src/mobpit/outfit.ts';
import { webGpuArgs } from './helpers/webgpu-launch.mjs';

const at = path => fileURLToPath(new URL(path, import.meta.url));
const attached = resolve(process.argv[2] ?? at('../../renderer/target/kael.glb'));
const out = resolve(process.argv[3] ?? at('../../renderer/target/skin-compare'));
const build = resolve(process.argv[4] ?? at('../public/mobpit-renderer'));

// Angle and zoom as in the fitting room, then the square to keep: left, top
// and size as fractions of the canvas. The room's camera never tilts, so the
// scalp is seen level from behind and from the side.
const back = Math.PI;
const shots = [
	['Face', 0, 1, [0.26, 0.24, 0.46]],
	['Jaw stubble', -0.7, 1, [0.34, 0.44, 0.28]],
	['Scalp, behind', back, 1, [0.27, 0.22, 0.42]],
	['Scalp, side', back / 2, 1, [0.33, 0.22, 0.46]],
	['Forearm', 0, 0.6, [0.6, 0.62, 0.22]],
	['Chest', 0, 0.8, [0.33, 0.35, 0.34]]
];

const files = {
	'mobpit_renderer.js': [resolve(build, 'mobpit_renderer.js'), 'text/javascript'],
	'mobpit_renderer_bg.wasm': [resolve(build, 'mobpit_renderer_bg.wasm'), 'application/wasm'],
	'classic.glb': [at('../../renderer/vesper/kael.glb'), 'model/gltf-binary'],
	'photographed.glb': [attached, 'model/gltf-binary'],
	'lyra.glb': [at('../../renderer/vesper/lyra.glb'), 'model/gltf-binary']
};
// A model with photographs is too large for Playwright's own routing.
const server = createServer((request, response) => {
	const file = files[request.url.slice(1)];
	response.setHeader('content-type', file?.[1] ?? 'text/html');
	if (file) createReadStream(file[0]).pipe(response);
	else response.end('<!doctype html><link rel="icon" href="data:,">');
});
await new Promise(ready => server.listen(0, '127.0.0.1', ready));

const browser = await chromium.launch({ channel: 'chromium', headless: true, args: webGpuArgs(false) });
try {
	await mkdir(out, { recursive: true });
	const page = await browser.newPage();
	const errors = [];
	page.on('pageerror', error => errors.push(error.message));
	page.on('console', message => {
		if (message.type() === 'error' || /validation error|uncaptured|device lost/i.test(message.text())) errors.push(message.text());
	});
	await page.goto(`http://127.0.0.1:${server.address().port}/`);

	const columns = ['classic', 'photographed'];
	const catalog = await page.evaluate(async columns => {
		const { default: init, PitRenderer } = await import('/mobpit_renderer.js');
		await init();
		const canvas = size => Object.assign(document.createElement('canvas'), { width: size, height: size });
		const glb = async name => new Uint8Array(await (await fetch(`/${name}.glb`)).arrayBuffer());
		const base = await PitRenderer.mount(canvas(64), false);
		window.stages = {};
		for (const name of columns) {
			base.setAvatars(await glb(name), await glb('lyra'));
			const view = canvas(3072);
			// The surface takes its size from the layout.
			view.style.cssText = 'position:fixed;left:0;top:0;width:3072px;height:3072px';
			document.body.append(view);
			window.stages[name] = { view, room: await base.fittingRoom(view, true) };
		}
		return JSON.parse(base.wardrobeCatalog());
	}, columns);

	// Foundation is the barest outfit: a tank top, boxers and bare feet.
	const { hair, beard } = Object.fromEntries(catalog.features.map(field => [field.key, field]));
	const shaved = catalog.collection.hair.indexOf('Shaved');
	assert.notEqual(shaved, -1);
	const shave = growth => cutHair({ look: choose(catalog.starters[0], beard, growth), gear: 0, physique: 0 }, hair, catalog, shaved);
	// Painted skin wears the game's stubble. The photograph brings its own.
	const looks = { classic: shave(1), photographed: shave(0) };

	const save = async (name, url) => writeFile(resolve(out, `${name}.png`), Buffer.from(url.split(',')[1], 'base64'));
	for (const [label, angle, zoom, crop] of shots) {
		const pictures = await page.evaluate(({ columns, looks, angle, zoom, crop }) => columns.map(name => {
			const { view, room } = window.stages[name];
			const { look, gear } = looks[name];
			// Studio light, a clean body and no gear in hand.
			for (let frame = 0; frame < 4; frame++) room.draw(look, gear, angle, zoom, 0, 16, 0, 4, 0, 0, 0, 0);
			const [x, y, size] = crop.map(part => part * view.width);
			const tile = Object.assign(document.createElement('canvas'), { width: 900, height: 900 });
			const ctx = tile.getContext('2d', { alpha: false });
			ctx.imageSmoothingQuality = 'high';
			ctx.drawImage(view, x, y, size, size, 0, 0, 900, 900);
			(window.tiles ??= []).push(tile);
			return tile.toDataURL('image/png');
		}), { columns, looks, angle, zoom, crop });
		const file = label.toLowerCase().replace(/\W+/g, '-');
		for (const [i, name] of columns.entries()) await save(`${file}-${name}`, pictures[i]);
	}
	await save('sheet', await page.evaluate(({ columns, labels }) => {
		const size = 900, bar = 56;
		const sheet = Object.assign(document.createElement('canvas'), { width: size * 2, height: labels.length * (size + bar) });
		const ctx = sheet.getContext('2d', { alpha: false });
		ctx.fillStyle = 'white';
		ctx.font = '30px sans-serif';
		for (const [i, tile] of window.tiles.entries()) {
			const x = (i % 2) * size, y = Math.floor(i / 2) * (size + bar);
			ctx.fillText(`${labels[Math.floor(i / 2)]}: ${columns[i % 2]}`, x + 18, y + 38);
			ctx.drawImage(tile, x, y + bar);
		}
		return sheet.toDataURL('image/png');
	}, { columns, labels: shots.map(([label]) => label) }));
	assert.deepEqual(errors, []);
	console.log(resolve(out, 'sheet.png'));
} finally {
	await browser.close();
	server.close();
}
