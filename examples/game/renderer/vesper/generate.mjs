// Regenerate the bundled models using the external Vesper studio's dependencies.
import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

if (!process.argv[2]) throw Error('Pass the path to a prepared gnm-studio checkout');
const root = resolve(process.argv[2]);
const require = createRequire(resolve(root, 'package.json'));
const { chromium } = require('playwright');
const validator = require('gltf-validator');
const { createServer } = await import(pathToFileURL(require.resolve('vite')));
const bakers = new Map(
	['wardrobe', 'complexion', 'fibre', 'textiles', 'occlusion'].map((name) => [
		resolve(root, name + '.mjs'),
		new URL(name + '.mjs', import.meta.url)
	])
);
const server = await createServer({
	root,
	plugins: [
		{
			name: 'vesper-wardrobe',
			resolveId(id) {
				const path = resolve(root, id.replace(/^\//, ''));
				if (bakers.has(path)) return path;
			},
			load(id) {
				if (bakers.has(id)) return readFile(bakers.get(id), 'utf8');
			}
		}
	],
	server: { host: '127.0.0.1', hmr: false },
	logLevel: 'error'
});
const browser = await chromium.launch({ headless: true });

// Canvas encoders finish asynchronously. Repack the trailing image views
// in material order, keeping one copy of identical encoded texture data.
function packImages(doc, chunk) {
	const first = doc.bufferViews.length - doc.images.length;
	const views = doc.bufferViews.slice(first);
	const offset = views[0].byteOffset;
	const binary = chunk.subarray(8);
	const images = [];
	assert.ok(doc.accessors.every((item) => item.bufferView < first));
	assert.equal(new Set(doc.images.map((i) => i.bufferView)).size, views.length);
	doc.bufferViews.length = first;
	let size = offset;
	for (const image of doc.images) {
		const view = views[image.bufferView - first];
		assert.ok(view && view.byteOffset >= offset && view.byteLength % 4 === 0);
		const data = binary.subarray(view.byteOffset, view.byteOffset + view.byteLength);
		const existing = images.findIndex((bytes) => bytes.equals(data));
		if (existing >= 0) {
			image.bufferView = first + existing;
			continue;
		}
		image.bufferView = doc.bufferViews.length;
		doc.bufferViews.push({ ...view, byteOffset: size });
		images.push(data);
		size += data.byteLength;
	}
	doc.buffers[0].byteLength = size;
	const header = Buffer.from(chunk.subarray(0, 8));
	header.writeUInt32LE(size);
	return Buffer.concat([header, binary.subarray(0, offset), ...images]);
}

// Each glTF scene is a complete, wearable example. They reference the same
// nodes. A normal GLB viewer opens Everyday. The game imports their union.
function outfitScenes(bytes, name) {
	const end = 20 + bytes.readUInt32LE(12);
	const doc = JSON.parse(bytes.subarray(20, end));
	const original = doc.scenes[0];
	const everyday = Number(name === 'Lyra');
	const scene = (label, hair, coverage, parts, coat = false) => ({
		name: label,
		nodes: original.nodes.filter((index) => {
			const n = doc.nodes[index];
			if (n.mesh === undefined) return true;
			const s = n.name;
			if (['Face', 'Mouth', 'Eyes', 'Brows', 'Lash', 'Brow_strands'].includes(s)) return true;
			if (s === 'Beard') return name === 'Kael' || label === 'Trail';
			const scalp = hair === 4 ? 1 : hair;
			if (s.startsWith('Hairline_')) return s === 'Hairline_' + scalp;
			if (s.startsWith('Flyaways_')) return s === 'Flyaways_' + hair || s === 'Flyaways_' + scalp;
			if (s === ['Windswept', 'Braided_knot', 'Side_part'][scalp] || (scalp === 1 && s === 'Plait_cuff'))
				return true;
			if (s.startsWith(coat ? 'Underlayer_' : 'Body_')) return !(Number(s.split('_')[1]) & coverage);
			return parts.test(s);
		})
	});
	doc.scenes = [
		{ ...scene('Everyday', everyday, 1 | 4 | 8, /^(Crew neck|Jeans|Sneakers)/), extras: original.extras },
		scene('Training', 2, 2 | 8, /^(Sports_top|Training_shorts|Sneakers)/),
		scene('Ponytail', 4, 1 | 2 | 8, /^(Ponytail|Crew neck|Training_shorts|Sneakers)/),
		scene('Mohawk', 5, 1 | 4 | 8, /^(Mohawk|Crew neck|Jeans|Sneakers)/),
		scene('Foundation', 1, 0, /^(Sports_top|Boxers|Toes)/),
		scene('Trail', 0, 0, /^(Tunic_|Scarf_|Belt_)/, true),
		scene(
			'Sentinel',
			1,
			4 | 16,
			/^(Tunic_|Harness_|Belt_|Scarf_|Vambraces_|Greaves_|Boots_|Pauldron_|Blade_|Shield_|Tucked_jeans)/,
			true
		)
	];
	assert.deepEqual(new Set(doc.scenes.flatMap((s) => s.nodes)), new Set(original.nodes));
	const tail = packImages(doc, bytes.subarray(end));
	const json = Buffer.from(JSON.stringify(doc));
	const length = (json.length + 3) & ~3;
	const header = Buffer.from(bytes.subarray(0, 20));
	header.writeUInt32LE(20 + length + tail.length, 8);
	header.writeUInt32LE(length, 12);
	return Buffer.concat([header, json, Buffer.alloc(length - json.length, 32), tail]);
}

try {
	await server.listen();
	const page = await browser.newPage();
	await page.route('**/export.html', (route) =>
		route.fulfill({ contentType: 'text/html', body: '<!doctype html>' })
	);
	await page.goto(server.resolvedUrls.local[0] + 'export.html');
	for (const name of ['Kael', 'Lyra']) {
		const encoded = await page.evaluate(async (name) => {
			const { loadData } = await import('/src/character.js');
			const { assemble, Attribute } = await import('/wardrobe.mjs');
			const { exportGLB } = await import('/src/export.js');
			const data = await loadData('/');
			const ctx = assemble(data, name);
			// Vesper's runtime replaces the source revision with a per-vertex lookup.
			// Keep the original model revision in the exported provenance.
			ctx.data.source = (await (await fetch('/model.json')).json()).source;
			ctx.clips = ctx.clips.filter((clip) => clip.name !== 'Wave').map((clip) => clip.optimize());
			for (const mesh of ctx.group.children) {
				if (!mesh.visible || !mesh.isSkinnedMesh) continue;
				const geometry = mesh.geometry;
				const { color, skinIndex, skinWeight } = geometry.attributes;
				// Core glTF supports byte joint IDs, UNORM8 colors and UNORM16 weights.
				geometry.setAttribute(
					'color',
					new Attribute(
						Uint8Array.from(color.array, (x) => Math.round(x * 255)),
						3,
						true
					)
				);
				const weights = Uint16Array.from(skinWeight.array, (x) => Math.round(x * 65535));
				for (let i = 0; i < weights.length; i += 4) {
					// Give rounding error to the dominant influence so each sum stays exact.
					const row = weights.subarray(i, i + 4);
					row[row.indexOf(Math.max(...row))] += 65535 - row.reduce((a, b) => a + b);
				}
				const joints = Uint8Array.from(skinIndex.array, (id, i) => (weights[i] ? id : 0));
				geometry.setAttribute('skinIndex', new Attribute(joints, 4));
				geometry.setAttribute('skinWeight', new Attribute(weights, 4, true));
			}
			const bytes = await exportGLB(ctx);
			ctx.dispose();
			return new Uint8Array(bytes).toBase64();
		}, name);
		const bytes = outfitScenes(Buffer.from(encoded, 'base64'), name);
		const doc = JSON.parse(bytes.subarray(20, 20 + bytes.readUInt32LE(12)));
		assert.deepEqual(
			doc.animations.map((a) => a.name),
			['Idle', 'Walk', 'Combo', 'Flight', 'Slash']
		);
		assert.deepEqual(
			doc.skins.map((s) => s.joints.length),
			[88]
		);
		assert.equal(doc.nodes.filter((n) => n.name?.startsWith('Socket_')).length, 15);
		assert.equal(doc.scenes[0].extras.level, 'gameplay');
		assert.equal(doc.scenes[0].extras.source, '8d61589a34a9d2edbaf29a36bf280421f3aab632');
		assert.equal(doc.meshes[0].extras.targetNames.length, 14);
		// These channels also have game-specific uses that the glTF validator
		// cannot check. Losing one can leave a valid but incorrectly shaded rig.
		const part = (name) => doc.meshes[doc.nodes.find((n) => n.name === name).mesh].primitives[0];
		const face = part('Face');
		assert.ok('TEXCOORD_2' in face.attributes);
		assert.equal(doc.materials[face.material].occlusionTexture.strength, 0);
		assert.equal(part('Beard').targets.length, face.targets.length);
		for (const style of [0, 1, 2, 4, 5]) {
			const fringe = part(`Flyaways_${style}`);
			assert.equal(doc.materials[fringe.material].alphaMode, 'MASK');
			assert.ok('TEXCOORD_0' in fringe.attributes);
		}
		assert.ok('TEXCOORD_0' in part('Scarf_Drape').attributes);
		assert.ok(doc.nodes.some((n) => n.name === 'Blade_Metal'));
		assert.ok(doc.scenes[0].extras.modelNotices.includes('Salvador Medina'));
		const { info, issues } = await validator.validateBytes(new Uint8Array(bytes));
		assert.equal(
			issues.numErrors + issues.numWarnings,
			0,
			JSON.stringify(issues.messages.filter((m) => m.severity < 2).slice(0, 10), null, 2)
		);
		await writeFile(new URL(name.toLowerCase() + '.glb', import.meta.url), bytes);
		console.log(name, info.totalTriangleCount, 'triangles,', bytes.length, 'bytes');
	}
	for (const file of ['GNM-LICENSE.txt', 'MESHOPT-LICENSE.txt']) {
		const notice = await readFile(resolve(root, 'public', file), 'utf8');
		await writeFile(new URL(file, import.meta.url), notice.trimEnd() + '\n');
	}
} finally {
	await browser.close();
	await server.close();
}
