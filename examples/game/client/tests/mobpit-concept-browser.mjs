/** Reference image import and GLB export through the real world controls,
 * dedicated PNG/JPEG worker, Wasm renderer and isolated Mob Pit gateway. */
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { basename, join } from 'node:path';
import test from 'node:test';
import { openPit, startBrowserPit } from './helpers/webgpu-browser.mjs';

const panel = page => page.locator('#habitat-controls');
const finish = page => panel(page).locator('[name=finish]');
const input = page => panel(page).locator('[name=concept]');
const report = page => panel(page).locator('.concept-report');
const exportButton = page => panel(page).locator('.concept-export');

/** A deterministic single-image fixture: two rows of windows, two pilasters
 * and a steep blue spire. Encode with the browser's actual PNG/JPEG encoder. */
async function facadeFiles(page) {
	const images = await page.evaluate(() => {
		const canvas = document.createElement('canvas');
		canvas.width = 220;
		canvas.height = 180;
		const g = canvas.getContext('2d');
		g.fillStyle = '#9cb9cd';
		g.fillRect(0, 0, 220, 180);
		g.fillStyle = '#677552';
		g.fillRect(0, 160, 220, 20);
		g.fillStyle = '#c5ae8a';
		g.fillRect(70, 75, 80, 85);
		g.fillStyle = '#2f4555';
		g.beginPath();
		g.moveTo(70, 75);
		g.lineTo(110, 8);
		g.lineTo(150, 75);
		g.fill();
		g.fillStyle = '#624d35';
		g.fillRect(77, 75, 6, 85);
		g.fillRect(137, 75, 6, 85);
		g.fillStyle = '#382b1e';
		for (const x of [94, 122]) {
			for (const y of [91, 126]) g.fillRect(x, y, 12, 20);
		}
		return ['image/png', 'image/jpeg'].map(mime => canvas.toDataURL(mime, 0.94).split(',')[1]);
	});
	return ['png', 'jpg'].map((extension, index) => ({
		name: 'spire.' + extension,
		mimeType: index === 0 ? 'image/png' : 'image/jpeg',
		buffer: Buffer.from(images[index], 'base64')
	}));
}

async function gabledFacadeFile(page) {
	const data = await page.evaluate(() => {
		const canvas = document.createElement('canvas');
		canvas.width = 220;
		canvas.height = 160;
		const g = canvas.getContext('2d');
		g.fillStyle = '#9cb9cd';
		g.fillRect(0, 0, 220, 160);
		g.fillStyle = '#677552';
		g.fillRect(0, 143, 220, 17);
		g.fillStyle = '#bfa57b';
		g.fillRect(39, 58, 145, 85);
		g.fillStyle = '#374d58';
		g.beginPath();
		g.moveTo(39, 58);
		g.lineTo(112, 17);
		g.lineTo(184, 58);
		g.fill();
		for (const cx of [65, 111, 157]) for (const row of [70, 108]) {
			g.fillStyle = '#4b3420';
			g.fillRect(cx - 10, row, 20, 25);
			g.fillStyle = '#2484d3';
			g.fillRect(cx - 7, row + 3, 14, 19);
			g.fillStyle = '#4b3420';
			g.fillRect(cx, row + 3, 1, 19);
			g.fillRect(cx - 7, row + 12, 14, 1);
		}
		return canvas.toDataURL('image/png').split(',')[1];
	});
	return { name: 'gable.png', mimeType: 'image/png', buffer: Buffer.from(data, 'base64') };
}

// Validate an isolated release build without altering an active preview.
async function privateRendererPackage(page) {
	const pkg = process.env.MOBPIT_CONCEPT_PKG;
	if (!pkg) return;
	await page.context().route(/\/mobpit-renderer\/mobpit_renderer(?:\.js|_bg\.wasm)(?:\?.*)?$/, route => {
		const name = basename(new URL(route.request().url()).pathname);
		return route.fulfill({ path: join(pkg, name), contentType: name.endsWith('.wasm') ? 'application/wasm' : 'text/javascript' });
	});
}

async function observeRenderer(page) {
	// Observe real successful native calls, including calls made across a
	// replacement WebGPU device. The actual implementation is never stubbed.
	await page.evaluate(() => {
		window.conceptCalls = [];
		const proto = Object.getPrototypeOf(window.mobpit.renderer);
		for (const method of ['setConcept', 'setFinish']) {
			const original = proto[method];
			proto[method] = function (...args) {
				const result = original.apply(this, args);
				window.conceptCalls.push({
					method,
					tag: method === 'setFinish' ? args[0] : args[0] ? JSON.parse(args[0]).material : 'reset',
					style: method === 'setConcept' && args[0] ? JSON.parse(args[0]).style : null,
					bytes: args[2]?.byteLength ?? 0,
					side: args[1]
				});
				return result;
			};
		}
	});
}

const calls = page => page.evaluate(() => window.conceptCalls);

async function applied(page, id) {
	await page.waitForFunction(id => document.querySelector('#habitat-controls [name=finish]')?.dataset.applied === id, id);
}

async function imported(page, file, material) {
	await input(page).setInputFiles(file);
	await applied(page, 'concept');
	await page.waitForFunction(() => document.querySelector('.concept-report')?.textContent?.includes('spired'));
	const call = (await calls(page)).at(-1);
	assert.equal(call.method, 'setConcept');
	assert.equal(call.tag, material);
	assert.equal(call.style.roof, 'spire');
	assert.equal(call.style.storeys, 2);
	assert.equal(call.style.windowBays, 2);
	assert.equal(call.style.columns, 2);
	assert.ok(call.style.roofRise > 0.55);
	assert.equal(call.bytes, 12 * 192 ** 2);
	assert.ok(await exportButton(page).isVisible());
}

/** A GLB is a binary container, with JSON followed by the embedded buffer.
 * Inspect the actual browser download, not the writer's input. */
function validateGlb(bytes, roof = 'spire') {
	assert.equal(bytes.toString('ascii', 0, 4), 'glTF');
	assert.equal(bytes.readUInt32LE(4), 2);
	assert.equal(bytes.readUInt32LE(8), bytes.length);
	const jsonLength = bytes.readUInt32LE(12);
	assert.equal(bytes.toString('ascii', 16, 20), 'JSON');
	const document = JSON.parse(bytes.subarray(20, 20 + jsonLength).toString('utf8'));
	const binHeader = 20 + jsonLength;
	assert.equal(bytes.toString('ascii', binHeader + 4, binHeader + 8), 'BIN\0');
	const binary = bytes.subarray(binHeader + 8);
	assert.equal(binary.length, bytes.readUInt32LE(binHeader));
	assert.equal(document.asset.version, '2.0');
	assert.ok(Math.abs(document.nodes[0].extras.collisionRadiusMetres - 2.4) < 1e-5);
	assert.equal(document.nodes[0].extras.authoredStoreys, 2);
	assert.equal(document.nodes[0].extras.roof, roof);
	assert.equal(document.nodes[0].extras.columns, roof === 'spire' ? 2 : 0);
	assert.equal(document.nodes[0].extras.windowBays, roof === 'spire' ? 2 : 3);
	const { attributes } = document.meshes[0].primitives[0];
	const positions = document.accessors[attributes.POSITION];
	assert.ok(positions.max[1] > document.nodes[0].extras.wallHeightMetres + 1.3);
	const glazing = document.meshes[0].primitives.find(p => document.materials[p.material].name === 'Window glazing');
	assert.ok(glazing, 'exported mesh has actual glazing faces');
	const pigment = document.materials[glazing.material].emissiveFactor;
	assert.ok(roof === 'gabled' ? pigment[2] > pigment[0] * 2 : pigment[0] > pigment[2] * 2);
	assert.ok(document.meshes[0].primitives.length >= 4);
	for (const { attributes, indices } of document.meshes[0].primitives) {
		for (const role of ['POSITION', 'NORMAL', 'TEXCOORD_0', 'COLOR_0']) {
			assert.equal(typeof attributes[role], 'number');
		}
		assert.equal(typeof indices, 'number');
	}
	assert.equal(document.images.length, 3);
	for (const image of document.images) {
		assert.equal(image.mimeType, 'image/png');
		const view = document.bufferViews[image.bufferView];
		const begin = view.byteOffset;
		assert.deepEqual([...binary.subarray(begin, begin + 8)], [137, 80, 78, 71, 13, 10, 26, 10]);
		assert.equal(binary.readUInt32BE(begin + 16), 192);
		assert.equal(binary.readUInt32BE(begin + 20), 192);
	}
	const masonry = document.materials.find(m => m.name === 'Image-derived masonry');
	assert.equal(masonry.pbrMetallicRoughness.baseColorTexture.index, 0);
	assert.equal(masonry.normalTexture.index, 1);
	assert.equal(masonry.occlusionTexture.index, 2);
	assert.equal(masonry.pbrMetallicRoughness.metallicRoughnessTexture.index, 2);
}

async function downloaded(page, roof = 'spire') {
	assert.ok(await exportButton(page).isVisible());
	const event = page.waitForEvent('download');
	await exportButton(page).click();
	const download = await event;
	assert.equal(download.suggestedFilename(), `mobpit-${roof}-building.glb`);
	const bytes = await readFile(await download.path());
	validateGlb(bytes, roof);
	return bytes;
}

test('local reference facade imports, exports a textured GLB, survives remount, and restores', { timeout: 120_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await openPit(h, 'webgpu', 'ConceptAuthor', 'pit.-18.10', {
			world: 'habitats', controls: '1', weather: 'clear', hour: '12', flashes: '0'
		}, privateRendererPackage);
		await page.waitForFunction(() => window.mobpit.renderer.habitatRooms() > 0);
		await observeRenderer(page);
		const [png, jpeg] = await facadeFiles(page);

		// Keep a selected catalog finish independently of the authored image.
		// Reference mode must not reload it over the authored PBR material.
		let slateRequests = 0;
		await page.route('**/mobpit-renderer/materials/slate.rgba', route => {
			slateRequests++;
			return route.continue();
		});
		await page.waitForFunction(() => document.querySelector('#habitat-controls [name=finish] option[value=slate]'));
		await finish(page).selectOption('slate');
		await applied(page, 'slate');
		assert.equal(slateRequests, 1);
		await panel(page).locator('details.concept summary').click();
		await imported(page, png, 'slate');
		const first = await downloaded(page);

		const beforeRemount = (await calls(page)).length;
		await page.evaluate(() => window.mobpit.remountRenderer());
		await page.waitForFunction(n => window.conceptCalls.slice(n).some(c => c.method === 'setConcept' && c.tag === 'slate'), beforeRemount);
		await applied(page, 'concept');
		const second = await downloaded(page);
		assert.ok(first.equals(second), 'export must retain the active material and geometry across remount');
		assert.equal(slateRequests, 1, 'catalog fetch must remain suspended while the reference is active');
		assert.ok((await calls(page)).slice(beforeRemount).every(c => c.method !== 'setFinish'));

		await panel(page).locator('.concept-remove').click();
		await applied(page, 'slate');
		let history = await calls(page);
		assert.equal(history.at(-2).method, 'setConcept');
		assert.equal(history.at(-2).tag, 'reset');
		assert.equal(history.at(-1).method, 'setFinish');
		assert.equal(history.at(-1).tag, 'slate');
		assert.equal(await exportButton(page).isVisible(), false);
		assert.equal(await report(page).textContent(), '');

		// JPEG follows the same real worker, then a regular masonry choice
		// clears the concept before applying the chosen catalog material.
		await imported(page, jpeg, 'slate');
		await finish(page).selectOption('oxide');
		await applied(page, 'oxide');
		history = await calls(page);
		assert.equal(history.at(-2).tag, 'reset');
		assert.equal(history.at(-1).tag, 'oxide');
		assert.equal(await exportButton(page).isVisible(), false);
		assert.equal(await report(page).textContent(), '');

		// Selecting ordinary masonry cancels an in-flight reference bake,
		// so an obsolete worker result cannot reapply after the selection.
		await input(page).setInputFiles(png);
		await finish(page).selectOption('auto');
		await applied(page, 'auto');
		await page.waitForTimeout(500);
		assert.equal((await calls(page)).at(-1).tag, 'auto');
		assert.equal(await exportButton(page).isVisible(), false);

		await imported(page, png, 'plaster');
		await panel(page).locator('footer button').click();
		await applied(page, 'auto');
		assert.equal(await report(page).textContent(), '');
		assert.equal(await exportButton(page).isVisible(), false);
		assert.equal(await input(page).inputValue(), '');

		// A different frontal design reaches the live renderer and
		// exported model with its observed blue glazing.
		if (await panel(page).locator('details.concept').getAttribute('open') === null) {
			await panel(page).locator('details.concept summary').click();
		}
		await input(page).setInputFiles(await gabledFacadeFile(page));
		await applied(page, 'concept');
		const gable = (await calls(page)).at(-1);
		assert.equal(gable.style.roof, 'gabled');
		assert.equal(gable.style.windowBays, 3);
		assert.ok(gable.style.windowColor[2] > gable.style.windowColor[0] * 2);
		await downloaded(page, 'gabled');
		await panel(page).locator('.concept-remove').click();
		await applied(page, 'auto');
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});
