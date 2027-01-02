// Regenerate the bundled models using the external Vesper studio's dependencies.
//
//     node vesper/generate.mjs <gnm-studio> [--rest <out>]
//
// A character with a shape/<name>.bin gets the face that shape/fit.py gave it. --rest writes
// <out>/<name>.f32 instead, where every vertex of GNM is at rest without that: a fit starts there.
import assert from 'node:assert/strict';
import { existsSync } from 'node:fs';
import { readFile, writeFile } from 'node:fs/promises';
import { createHash } from 'node:crypto';
import { createRequire } from 'node:module';
import { resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

if (!process.argv[2]) throw Error('Pass the path to a prepared gnm-studio checkout');
const root = resolve(process.argv[2]);
const rest = process.argv[3] === '--rest' && resolve(process.argv[4]);
const require = createRequire(resolve(root, 'package.json'));
const { chromium } = require('playwright');
const validator = require('gltf-validator');
const { createServer } = await import(pathToFileURL(require.resolve('vite')));
const collection = JSON.parse(await readFile(new URL('collection.json', import.meta.url)));
// What the faces do in place of the studio's twelve expressions (expressions.py).
const face = JSON.parse(await readFile(new URL('expressions.json', import.meta.url)));
face.rows = await readFile(new URL('expressions.bin', import.meta.url), 'base64');
const bakers = new Map(
	[
		'wardrobe',
		'complexion',
		'eyes',
		'fibre',
		'strands',
		'mouth',
		'textiles',
		'occlusion',
		'haircuts',
		'patterns',
		'proportions',
		'streetwear',
		'drape',
		'hang',
		'tee',
		'coat',
		'lining',
		'sewing',
		'trucker',
		'jackets',
		'footwear',
		'equipment'
	].map((name) => [resolve(root, name + '.mjs'), new URL(name + '.mjs', import.meta.url)])
);
const server = await createServer({
	root,
	plugins: [
		{
			name: 'vesper-wardrobe',
			// Expose the studio's rest-pose measuring and construction helpers
			// to the offline fitters without editing the studio checkout.
			transform(code, id) {
				if (id === resolve(root, 'src/model.js')) {
					const last = '  sculpt(data, p, j, opts)\n';
					assert.equal(code.split(last).length, 2);
					return code.replace(last, last + '  data.fitted?.(p, j)\n');
				}
				if (id === resolve(root, 'src/wardrobe.js')) return code + '\nexport { draft, tailor };';
				if (id === resolve(root, 'src/tee.js')) return code + '\nexport { drape, waistline, bindings };';
				if (id === resolve(root, 'src/denim.js')) return code + '\nexport { sections, last };';
				if (id === resolve(root, 'src/arms.js')) return code + '\nexport { forge };';
				if (id === resolve(root, 'src/groom.js')) return code + '\nexport { hairline, lids };';
			},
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
	// Nothing of this goes into the studio's folder.
	cacheDir: fileURLToPath(new URL('../target/studio', import.meta.url)),
	logLevel: 'error'
});
const browser = await chromium.launch({ headless: true });

// Image encoders finish asynchronously. Always visit embedded images in
// material order. Share identical buffer views, including the rigid weights,
// seam UVs and topology reused by multiple garments, without quantizing paths.
function packImages(doc, chunk) {
	const views = doc.bufferViews;
	const binary = chunk.subarray(8);
	const entries = new Map(),
		output = [],
		buffers = [];
	const remap = new Map();
	let size = 0;
	function use(index) {
		if (remap.has(index)) return remap.get(index);
		const view = views[index];
		const start = view.byteOffset ?? 0;
		const data = binary.subarray(start, start + view.byteLength);
		assert.equal(data.length, view.byteLength);
		const key = [view.target, view.byteStride, createHash('sha256').update(data).digest('hex')].join('/');
		if (!entries.has(key)) {
			entries.set(key, output.length);
			output.push({ ...view, byteOffset: size });
			size += data.length;
			buffers.push(data);
			if (size % 4) {
				const pad = 4 - (size % 4);
				buffers.push(Buffer.alloc(pad));
				size += pad;
			}
		}
		const id = entries.get(key);
		remap.set(index, id);
		return id;
	}
	for (const accessor of doc.accessors) {
		assert.equal(accessor.sparse, undefined);
		accessor.bufferView = use(accessor.bufferView);
	}
	for (const image of doc.images) image.bufferView = use(image.bufferView);
	assert.equal(remap.size, views.length);
	doc.bufferViews = output;
	doc.buffers[0].byteLength = size;
	const header = Buffer.from(chunk.subarray(0, 8));
	header.writeUInt32LE(size);
	return Buffer.concat([header, ...buffers]);
}
// The portable scenes mirror Outfit::visible. All variants share the rig,
// clips and buffers. No game code is required to select a look in a GLB viewer.
function matches(s, name, label, hair, gear, fine) {
	const { shirt = 0, legs = 0, feet = 0, coat = 0 } = gear;
	const ranger = coat === 1,
		sleeve = coat >= 2 && coat <= 5,
		tall = feet === 2 || feet === 6;
	const tank = coat >= 2 && !shirt && name === 'Kael';
	const top = ranger ? -1 : coat === 5 ? 1 : tank ? 2 : shirt;
	const tee = top > 0,
		mid = [3, 5, 7].includes(feet);
	const short = tee && ![2, 3].includes(top),
		cap = short && coat === 6;
	const coverage =
		Number(tee) |
		([1, 6].includes(legs) ? 2 : legs ? 4 : 0) |
		(tall ? 16 : feet ? 8 : 0) |
		(sleeve ? 32 | (tee ? 128 : 0) : coat === 6 && top === 3 ? 32 | 128 : short && (!coat || cap) ? 128 : 0);
	const [slot, id] = s.split('_');
	if (['Face', 'Mouth', 'Eyes', 'Brows', 'Brow_strands', 'Lash'].includes(s)) return true;
	if (s === 'Beard') return name === 'Kael' || label === 'Trail';
	if (slot === 'Body' || slot === 'Underlayer')
		return (slot === 'Underlayer') === ranger && (Number(id) & coverage) === 0;
	if (slot === 'Groom' || slot === 'Flyaways' || slot === 'Hairline')
		return hair === Number(id) || (hair === 4 && id === '1');
	if (s === 'Roots') return hair >= 6;
	if (s === 'Windswept') return hair === 0;
	if (s === 'Braided_knot') return hair === 1 || hair === 4;
	if (s === 'Side_part') return hair === 2;
	if (s === 'Ponytail') return hair === 4;
	if (s === 'Mohawk') return hair === 5;
	if (s === 'Toes') return !ranger && !feet;
	if (s === 'Sports_top') return top === 0;
	if (/^Crew neck|_Front_/.test(s) && s.includes('fine') !== fine) return false;
	if (s.startsWith('Crew neck T-shirt')) return short && !coat;
	if (s === 'Thermal_Knit') return top === 3 && coat === 6;
	if (s.endsWith('_Knit')) return !coat && Number(id) === top;
	if (slot === 'Liner') return tee && coat >= 2 && coat !== 5;
	if (slot === 'VestSleeve') return cap;
	if (s === 'Boxers') return !ranger && !legs;
	if (s === 'Training_shorts') return legs === 1 || legs === 6;
	if (s === 'Tucked_jeans') return legs === 2 && tall;
	if (s === 'Ankle_jeans') return legs === 2 && mid;
	if (s.startsWith('Jeans')) return legs === 2 && !tall && !mid;
	if (slot === 'Trousers')
		return legs >= 3 && legs <= 5 && s.includes('_tucked') === tall && s.includes('_ankle') === mid;
	if (s.startsWith('Sneakers')) return feet === 1;
	if ((slot === 'waist' || (slot === 'neck' && id === '2')) && s.includes('_Light_') !== (coat === 0))
		return false;
	const legacy = {
		Tunic: 'coat',
		Blade: 'sword',
		Shield: 'shield',
		Scarf: 'neck',
		Belt: 'waist',
		Harness: 'shoulders',
		Pauldron: 'shoulders',
		Vambraces: 'arms'
	};
	if (legacy[slot]) return gear[legacy[slot]] === 1;
	if (slot === 'Greaves' || slot === 'Boots') return feet === 2;
	if (
		slot === 'shirt' &&
		(ranger ||
			coat === 5 ||
			(sleeve && s.includes('_Sleeve')) ||
			(s.includes('_Front') ? coat : [3, 4].includes(Number(id)) && s.includes('_Light_') !== (coat === 0)))
	)
		return false;
	if (s.includes('_Hem') && (tall || mid)) return false;
	return gear[slot] === Number(id);
}

function outfitScenes(bytes, name) {
	const end = 20 + bytes.readUInt32LE(12);
	const doc = JSON.parse(bytes.subarray(20, end));
	const original = doc.scenes[0];
	const scene = (label, hair, gear, fine = true) => ({
		name: label,
		extras: { fitting: { gear, hair, beard: name === 'Kael' || label === 'Trail', fine } },
		nodes: original.nodes.filter((index) => {
			const n = doc.nodes[index];
			return n.mesh === undefined || matches(n.name, name, label, hair, gear, fine);
		})
	});
	const sets = collection.sets;
	doc.scenes = [
		scene('Everyday', Number(name === 'Lyra'), sets[0][2]),
		scene('Training', 2, { legs: 1, feet: 1 }),
		scene('Ponytail', 4, sets[1][2]),
		scene('Mohawk', 5, sets[0][2]),
		scene('Foundation', 1, {}),
		scene('Trail', 0, { coat: 1, neck: 1, waist: 1 }),
		scene('Sentinel', 1, { ...sets.find(([label]) => label === 'Ranger')[2], legs: 2 }),

		...sets.slice(3).map((args) => scene(...args)),
		// The pit draws the coarser drape of each T-shirt.
		...sets
			.filter(([label]) => ['Everyday', 'Skater', 'Courtside'].includes(label))
			.map(([label, ...args]) => scene(label + ' in the pit', ...args, false))
	];
	Object.assign(doc.scenes[0].extras, original.extras);
	const used = new Set(doc.scenes.flatMap((s) => s.nodes));
	const missing = original.nodes.filter((i) => !used.has(i)).map((i) => doc.nodes[i].name);
	assert.deepEqual(missing, [], 'Unreachable pieces: ' + missing.join(', '));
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
		const path = new URL(`shape/${name.toLowerCase()}.bin`, import.meta.url);
		const fit = !rest && existsSync(path) ? await readFile(path, 'base64') : null;
		const { brow } = JSON.parse(await readFile(new URL(`skin/${name.toLowerCase()}/bake.json`, import.meta.url)));
		const encoded = await page.evaluate(async ({ name, fit, brow, rest, face }) => {
			const { loadData } = await import('/src/character.js');
			const { assemble, Attribute } = await import('/wardrobe.mjs');
			const { exportGLB } = await import('/src/export.js');
			const data = await loadData('/');
			data.photographedBrow = brow;
			data.expressions = face.moves.map(({ name }) => name);
			// Rows of a vertex and how many steps it moves.
			const vertices = new Uint16Array(Uint8Array.fromBase64(face.rows).buffer);
			const steps = new Int16Array(vertices.buffer);
			let row = 0;
			for (const { name, vertices: count } of face.moves) {
				const delta = (data[name] = new Float32Array(data.template.length));
				for (const end = row + 4 * count; row < end; row += 4)
					for (let a = 0; a < 3; a++) delta[3 * vertices[row] + a] = face.step * steps[row + 1 + a];
			}
			if (fit) {
				// Rows of a vertex, or a joint after the last vertex, and how far it moves in micrometres.
				const rows = new Uint16Array(Uint8Array.fromBase64(fit).buffer);
				const moves = new Int16Array(rows.buffer);
				data.fitted = (p, j) => {
					for (let i = 0; i < rows.length; i += 4) {
						const joint = 3 * rows[i] - p.length;
						for (let a = 0; a < 3; a++) {
							if (joint < 0) p[3 * rows[i] + a] += 1e-6 * moves[i + 1 + a];
							else j[joint + a] += 1e-6 * moves[i + 1 + a];
						}
					}
				};
			}
			const ctx = assemble(data, name);
			if (rest) return new Uint8Array(ctx.positions.slice().buffer).toBase64();
			// Vesper's runtime replaces the source revision with a per-vertex lookup.
			// Keep the original model revision in the exported provenance.
			ctx.data.source = (await (await fetch('/model.json')).json()).source;
			ctx.clips = ctx.clips.filter((clip) => clip.name !== 'Wave').map((clip) => clip.optimize());
			const snap = (a, n) => {
				for (let i = 0; i < a.length; i++) a[i] = Math.round(a[i] * n) / n;
			};
			// The exporter would write a weight for each movement, and a part has only some.
			ctx.morphMeshes.length = 0;
			for (const mesh of ctx.group.children) {
				if (!mesh.visible || !mesh.isSkinnedMesh) continue;
				const geometry = mesh.geometry;
				if (mesh.name === 'Thermal_Knit') {
					// The vest uses just the sleeves of the thermal. Remnants at
					// waist level would show through the sides of the jacket.
					const p = geometry.attributes.position;
					for (let i = 0; i < p.count; i++) {
						if (Math.abs(p.getX(i)) < 0.25 && p.getY(i) < 1.14)
							throw Error(name + ' thermal sleeve contains a piece of the hem');
					}
				}
				const { color, skinIndex, skinWeight } = geometry.attributes;
				// Keep portable FLOAT accessors. Snap noise below 8 micrometres
				// and 0.013 degrees to a shared grid for the web compressor.
				// Do this before export so the accessor bounds stay exact.
				// What hangs has no plane or edge that a tenth of a millimetre or of a degree shows on.
				// The exporter changes a normal whose length is off by more than .0005. A tangent only
				// turns a relief, by a fifth of a degree at the most here, and without one nobody needs it.
				const hung = /^(coat|VestSleeve|Tunic)_/.test(mesh.name);
				const grid = hung ? { position: 16384, normal: 2048, tangent: 256, uv: mesh.name === 'coat_4_Shell_Textile' ? 2048 : 8192, uv1: 16384, uv2: 16384 } : { normal: 4096, tangent: 256 };
				if (!mesh.material.normalMap && mesh.name !== 'Eyes') geometry.deleteAttribute('tangent');
				for (const key of ['position', 'normal', 'tangent', 'uv', 'uv1', 'uv2']) {
					const src = geometry.attributes[key];
					if (!src) continue;
					snap(src.array, grid[key] ?? 65536);
				}
				// The arms move the folds of the T-shirt by shape keys, its prints too, and the jackets.
				if (geometry.morphAttributes.normal)
					for (const [key, n] of [
						['position', hung ? 4096 : 65536],
						['normal', hung ? 128 : 1024]
					])
						for (const target of geometry.morphAttributes[key]) snap(target.array, n);
				else if (/^(Brow|Beard)/.test(mesh.name)) {
					// They go where the skin under their roots goes (../src/hair/roots.rs).
					delete geometry.morphAttributes.position;
					mesh.morphTargetInfluences = mesh.morphTargetDictionary = undefined;
				} else if (geometry.morphAttributes.position) {
					// Lashes do nothing when a jaw drops: a part of the face has the movements that
					// take it further than a twentieth of a millimetre.
					const keys = geometry.morphAttributes.position.filter(({ array }) => array.some((x) => Math.abs(x) > 5e-5));
					for (const { array } of keys) snap(array, 65536);
					geometry.morphAttributes.position = keys;
					mesh.updateMorphTargets();
				}
				// Core glTF supports byte joint IDs, UNORM8 colors and UNORM16 weights.
				geometry.setAttribute(
					'color',
					new Attribute(
						Uint8Array.from(color.array, (x) => Math.max(0, Math.min(255, Math.round(x * 255)))),
						color.itemSize,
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
				const packed = weights.every((w) => w === 0 || w === 65535)
					? Uint8Array.from(weights, (w) => (w ? 255 : 0))
					: weights;
				geometry.setAttribute('skinWeight', new Attribute(packed, 4, true));
			}
			const bytes = await exportGLB(ctx);
			ctx.dispose();
			return new Uint8Array(bytes).toBase64();
		}, { name, fit, brow, rest: !!rest, face });
		if (rest) {
			await writeFile(resolve(rest, name.toLowerCase() + '.f32'), Buffer.from(encoded, 'base64'));
			continue;
		}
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
		// These channels also have game-specific uses that the glTF validator
		// cannot check. Losing one can leave a valid but incorrectly shaded rig.
		const part = (name) => doc.meshes[doc.nodes.find((n) => n.name === name).mesh].primitives[0];
		const skin = part('Face');
		assert.ok('TEXCOORD_2' in skin.attributes);
		assert.equal(doc.materials[skin.material].occlusionTexture.strength, 0);
		for (const key of ['TANGENT', 'TEXCOORD_1']) assert.ok(key in part('Eyes').attributes);
		const keys = (name) => doc.meshes[doc.nodes.find((n) => n.name === name).mesh].extras.targetNames;
		const all = face.moves.map(({ name }) => name).filter((name) => !name.startsWith('tongue'));
		assert.deepEqual(keys('Face'), [...all, 'Jaw contour', 'Nose length']);
		for (const [name, ...moves] of [['Mouth', 'jaw_drop', 'tongue_up', 'tongue_out'], ['Lash', 'eyes_closed']])
			for (const move of moves) assert.ok(keys(name).includes(move), name + ' without ' + move);
		for (const name of ['Brows', 'Brow_strands', 'Beard']) assert.ok(!part(name).targets, name + ' has keys of its own');
		// Left arm, right arm (src/render/avatar/patterns.rs).
		for (const grain of ['', '_fine'])
			for (const shirt of ['Crew neck T-shirt' + grain.replace('_', ' '), ...['4_Front$_Textile', '4_Front$_Steel', '5_Front$_Textile'].map((s) => 'shirt_' + s.replace('$', grain))])
				assert.equal(part(shirt).targets.length, 2);
		for (const node of doc.nodes) if (/^(coat|VestSleeve|Tunic)_/.test(node.name)) assert.equal(part(node.name).targets.length, 2);
		for (const style of collection.hair.keys()) {
			if (style === 3) continue;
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
	for (const file of rest ? [] : ['GNM-LICENSE.txt', 'MESHOPT-LICENSE.txt']) {
		const notice = await readFile(resolve(root, 'public', file), 'utf8');
		await writeFile(new URL(file, import.meta.url), notice.trimEnd() + '\n');
	}
} finally {
	await browser.close();
	await server.close();
}
