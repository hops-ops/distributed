// Bake the menu portraits from the same WebGPU meshes as the playable scene.
// Like vesper/swatches.mjs this is an art tool, independent of normal builds.
import assert from 'node:assert/strict';
import { writeFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import { resolve } from 'node:path';

const client = fileURLToPath(new URL('../client/', import.meta.url));
const build = resolve(process.argv[2] ?? resolve(client, 'public/mobpit-renderer'));
const { chromium } = createRequire(resolve(client, 'package.json'))('playwright');
const browser = await chromium.launch({
	headless: true,
	channel: 'chromium',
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
		if (key === '') return route.fulfill({
			body: '<!doctype html><canvas width="640" height="640"></canvas>',
			contentType: 'text/html'
		});
		if (['mobpit_renderer.js', 'mobpit_renderer_bg.wasm', 'vesper/kael.glb', 'vesper/lyra.glb'].includes(key)) {
			const type = key.endsWith('.js') ? 'application/javascript' : key.endsWith('.glb') ? 'model/gltf-binary' : 'application/wasm';
			const path = key.endsWith('.glb') ? fileURLToPath(new URL(key, import.meta.url)) : resolve(build, key);
			return route.fulfill({ path, contentType: type });
		}
		return route.fulfill({ status: 404 });
	});
	await page.goto('http://127.0.0.1/');
	const result = await page.evaluate(async () => {
		const { default: init, PitRenderer } = await import('/mobpit_renderer.js');
		await init();
		const source = document.querySelector('canvas');
		const stage = await PitRenderer.mount(source, true, 0, false);
		const body = async (name) => new Uint8Array(await (await fetch('/vesper/' + name + '.glb')).arrayBuffer());
		stage.setAvatars(await body('kael'), await body('lyra'));
		stage.setFramePixels(source.width ** 2);
		stage.setFocus(0x0b1d5eed, -4, 11);
		stage.setWeather(3);
		stage.setDaylight(15.25, 0.36, 0, false);
		stage.setReducedMotion(false);
		const sheet = document.createElement('canvas');
		const size = 128;
		sheet.width = size * 3;
		sheet.height = size * 4;
		const ctx = sheet.getContext('2d');
		ctx.imageSmoothingQuality = 'high';
		const poses = [
			// Species, yaw, pitch, frame, horizontal and vertical centre, frame width
			[1, -0.84, 1.388, 146, 0.5, 0.54, 0.458],
			[2, -0.92, 1.43, 145, 0.48, 0.535, 0.59],
			[3, -0.26, 1.34, 61, 0.494, 0.515, 0.765],
			[4, -0.54, 1.379, 54, 0.514, 0.468, 0.658],
			[5, -0.65, 1.398, 54, 0.49, 0.481, 0.887]
		];
		for (const [pet, yaw, pitch, frame, cx, cy, width] of poses) {
			const hero = {
				k: 'hero', kind: 'player', mine: true, avatar: 1, rx: -4, ry: 11, x: 4.5, y: 4.5, z: 68,
				hp: 100, interest: 1, look: 818113699, gear: 26, pet, pet_level: 1, pet_focus: true,
				// GroundPose, at heel in centimetres.
				pet_offset: pet < 3 ? 0 : (-36 & 2047) | ((-121 & 2047) << 11)
			};
			// A quiet perch above the ridgeline keeps nearby buildings and foliage
			// out of the thumbnails. The camera still tracks the animated head.
			stage.setFollow(hero.rx * 40 + hero.x, hero.z + 1.2, hero.ry * 40 + hero.y, 1000);
			stage.setCamera(yaw, pitch, 1.17);
			const data = JSON.stringify([hero]);
			for (let i = 0; i <= frame; i++) {
				stage.sync(data, 1000 / 30);
				if (i === 0 || i === frame) stage.render(1000 / 30);
			}
			for (let coat = 0; coat < (pet < 3 ? 1 : 3); coat++) {
				const posed = JSON.stringify([{ ...hero, pet_coat: coat }]);
				for (let i = 0; i < 3; i++) {
					stage.sync(posed, 0);
					stage.setCamera(yaw, pitch, 1.17);
					stage.render(0);
				}
				const x = (pet < 3 ? pet - 1 : coat) * size;
				const y = Math.max(0, pet - 2) * size;
				const crop = width * source.width;
				ctx.drawImage(source, cx * source.width - crop / 2, cy * source.height - crop / 2, crop, crop, x, y, size, size);
			}
		}
		stage.dispose();
		stage.free();
		return sheet.toDataURL('image/webp', 0.9);
	});
	assert.deepEqual(errors, []);
	assert.ok(result.startsWith('data:image/webp;base64,'));
	const file = resolve(client, 'src/mobpit/companions.webp');
	await writeFile(file, Buffer.from(result.split(',')[1], 'base64'));
	console.log('11 portraits in', file);
} finally {
	await browser.close();
}
