// Fitting-room pictures of Vesper characters, to judge a change of look by eye:
// one PNG per shot and model set, and a sheet with one column per set.
//   SHOTS='[[outfit, figure, angle, zoom, body, action, frames, light, mood, line], ...]' \
//   node tests/vesper-portrait.mjs <out dir> <label>=<kael.glb>,<lyra.glb> ...
// outfit is a preset of the wardrobe, with slots and features changed after a
// plus ("Everyday+coat=4+cut=7+beard=1"); cut is one of the haircuts of
// collection.json; body 0 is Kael and 1 Lyra; zoom runs from 0, the whole
// figure, to 1, the face; light is one of the room's four (0 to 3).
// mood is a place on the creator's pad ([1, 0] is joy) and line is [text, seconds], a face
// that long after it began to say something.
// The room refines what holds still: STILL draws are added to each shot, 80 for the
// finished picture unless said otherwise, 0 for what a player sees while turning it.
// A swing (action 1 to 3) is a matter of its frames, and never holds still.
// PATCH='[[text, other text], ...]' replaces text in the shaders, to see what a number does
// without a build, or to have them draw something else (renderer/vesper/swap). FRESH=1 opens
// a new room for each shot: the figure is in the same pose in all of them.
// Needs the renderer built into public/mobpit-renderer.
import { createReadStream } from 'node:fs';
import { mkdir, writeFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { choose, figures, presets } from '../src/mobpit/outfit.ts';
import { webGpuArgs } from './helpers/webgpu-launch.mjs';

const at = path => fileURLToPath(new URL(path, import.meta.url));
const [out, ...sets] = process.argv.slice(2);
const columns = sets.map(set => set.split('=')[0]);
const build = process.env.BUILD ?? at('../public/mobpit-renderer');
const shots = JSON.parse(process.env.SHOTS);
const size = Number(process.env.SIZE ?? 1200);
const still = Number(process.env.STILL ?? 80);
const wide = Number(process.env.VIEW ?? 2048);
const patch = JSON.parse(process.env.PATCH ?? '[]');
const fresh = !!process.env.FRESH;
const files = {
	'mobpit_renderer.js': [resolve(build, 'mobpit_renderer.js'), 'text/javascript'],
	'mobpit_renderer_bg.wasm': [resolve(build, 'mobpit_renderer_bg.wasm'), 'application/wasm']
};
for (const set of sets) {
	const [label, paths] = set.split('=');
	const [kael, lyra] = paths.split(',');
	files[label + '-kael.glb'] = [resolve(kael), 'model/gltf-binary'];
	files[label + '-lyra.glb'] = [resolve(lyra), 'model/gltf-binary'];
}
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
	await page.addInitScript(patch => {
		window.found = patch.map(() => false);
		const make = GPUDevice.prototype.createShaderModule;
		GPUDevice.prototype.createShaderModule = function (made) {
			let { code } = made;
			for (const [i, [from, to]] of patch.entries()) {
				window.found[i] ||= code.includes(from);
				code = code.replaceAll(from, to);
			}
			return make.call(this, { ...made, code });
		};
	}, patch);
	await page.goto(`http://127.0.0.1:${server.address().port}/`);
	const catalog = await page.evaluate(async ({ columns, wide }) => {
		const { default: init, PitRenderer } = await import('/mobpit_renderer.js');
		await init();
		const canvas = size => Object.assign(document.createElement('canvas'), { width: size, height: size });
		const glb = async name => new Uint8Array(await (await fetch(`/${name}.glb`)).arrayBuffer());
		const base = await PitRenderer.mount(canvas(64), false);
		window.stages = {};
		for (const name of columns) {
			const models = [await glb(name + '-kael'), await glb(name + '-lyra')];
			window.stages[name] = {
				async open() {
					base.setAvatars(...models);
					this.room?.free();
					this.view?.remove();
					const view = canvas(wide);
					view.style.cssText = `position:fixed;left:0;top:0;width:${wide}px;height:${wide}px`;
					document.body.append(view);
					Object.assign(this, { view, room: await base.fittingRoom(view, true) });
				}
			};
			await window.stages[name].open();
		}
		return JSON.parse(base.wardrobeCatalog());
	}, { columns, wide });
	const gears = presets(catalog), builds = figures(catalog);
	const feature = key => catalog.features.find(field => field.key === key);
	const frame = feature('frame');
	const labels = [];
	for (const [n, [spec, figure, angle, zoom, body = 0, action = 0, frames = 4, sky = 0, mood = [0, 0], line]] of shots.entries()) {
		const [preset, ...changes] = spec.split('+');
		let gear = gears[preset];
		let look = ((catalog.starters[body] & ~(frame.mask << frame.shift)) | (body << frame.shift)) >>> 0;
		for (const change of changes) {
			const [key, text] = change.split('=');
			const value = Number(text);
			const slot = catalog.slots.find(field => field.key === key);
			if (slot) gear = choose(gear, slot, value);
			else if (key === 'cut') {
				look = choose(look, feature('hair'), value & 7);
				gear = choose(gear, catalog.hairBank, value >> 3);
			} else look = choose(look, feature(key), value);
		}
		if (fresh && n) await page.evaluate(async () => {
			for (const stage of Object.values(window.stages)) await stage.open();
		});
		const pictures = await page.evaluate(({ columns, look, gear, angle, zoom, action, frames, sky, physique, size, still, mood, line }) => columns.map(name => {
			const { view, room } = window.stages[name];
			const swing = action >= 1 && action <= 3;
			room.feel?.(...mood);
			for (let i = 0; i < 4; i++) room.draw(look, gear, angle, zoom, 0, 16, sky, 4, 0, 0, 0, physique);
			for (let i = 0; i < (action ? frames : 0); i++) room.draw(look, gear, angle, zoom, action, 33, sky, 4, 0, 0, 0, physique);
			for (let i = 0; i < (swing ? 0 : still); i++) room.draw(look, gear, angle, zoom, action, 33, sky, 4, 0, 0, 0, physique);
			if (line) {
				room.say(line[0]);
				for (let t = 0; t < line[1]; t += 1 / 60) room.draw(look, gear, angle, zoom, action, 1000 / 60, sky, 4, 0, 0, 0, physique);
			}
			const tile = Object.assign(document.createElement('canvas'), { width: size, height: size });
			const ctx = tile.getContext('2d', { alpha: false });
			ctx.imageSmoothingQuality = 'high';
			ctx.drawImage(view, 0, 0, view.width, view.height, 0, 0, size, size);
			(window.tiles ??= []).push(tile);
			return tile.toDataURL('image/png');
		}), { columns, look, gear, angle, zoom, action, frames, sky, physique: builds[figure].physique, size, still, mood, line });
		for (const [i, picture] of pictures.entries())
			await writeFile(resolve(out, `${n}-${columns[i]}.png`), Buffer.from(picture.split(',')[1], 'base64'));
		labels.push(`${spec} ${figure} ${['Kael', 'Lyra'][body]} ${angle}`);
	}
	const sheet = await page.evaluate(({ columns, labels, size }) => {
		const n = columns.length;
		const sheet = Object.assign(document.createElement('canvas'), { width: size * n, height: labels.length * size });
		const ctx = sheet.getContext('2d', { alpha: false });
		for (const [i, tile] of window.tiles.entries()) ctx.drawImage(tile, (i % n) * size, Math.floor(i / n) * size);
		return sheet.toDataURL('image/jpeg', 0.92);
	}, { columns, labels, size });
	await writeFile(resolve(out, 'sheet.jpg'), Buffer.from(sheet.split(',')[1], 'base64'));
	if (errors.length) console.log(errors.slice(0, 5));
	const found = await page.evaluate(() => window.found);
	for (const [i, [from]] of patch.entries()) if (!found[i]) console.log('No shader has', from);
	console.log(resolve(out, 'sheet.jpg'));
} finally {
	await browser.close();
	server.close();
}
