// Put a photographed skin set on a model.
//
//     node vesper/attach.mjs <model.glb> <skin set> <out.glb> [gnm-studio]
//
// The set holds albedo.jpg, normal.png and roughness.png for TEXCOORD_0.
// Given a studio checkout, its Khronos validator checks the result.
import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { decode, encode } from './png.mjs';

export function attach(glb, { albedo, normal, roughness }) {
	const end = 20 + glb.readUInt32LE(12);
	const doc = JSON.parse(glb.subarray(20, end));
	const bin = Buffer.from(glb.subarray(end + 8));
	const views = doc.bufferViews.map(({ byteOffset = 0, byteLength }) =>
		bin.subarray(byteOffset, byteOffset + byteLength)
	);
	const [skin, body] = ['Skin', 'Body tone'].map((name) => doc.materials.find((m) => m.name === name));
	assert.ok(!skin.emissiveTexture, 'this model already has a photographed skin');

	const { baseColorTexture, metallicRoughnessTexture } = skin.pbrMetallicRoughness;
	const [color, tissue, pores] = [baseColorTexture, metallicRoughnessTexture, skin.normalTexture].map(
		(slot) => slot.index
	);
	const view = (texture) => doc.images[doc.textures[texture].source].bufferView;
	const detail = doc.textures.length;
	doc.textures.push({
		sampler: doc.textures[pores].sampler,
		source: doc.images.length,
		name: 'Pores, thickness and folds'
	});
	doc.images.push({ mimeType: 'image/png', bufferView: views.length });
	doc.bufferViews.push({ buffer: 0 });
	views.push(details(decode(views[view(pores)]), decode(views[view(tissue)])));

	// The set takes the place of the painted maps. Nothing else uses them.
	doc.textures[pores].sampler = doc.textures[color].sampler;
	for (const [texture, name, mimeType, bytes] of [
		[color, 'Photographed color', 'image/jpeg', albedo],
		[tissue, 'Photographed roughness', 'image/png', roughness],
		[pores, 'Photographed relief', 'image/png', normal]
	]) {
		assert.equal(bytes[0], mimeType === 'image/png' ? 0x89 : 0xff, `${name} is not ${mimeType}`);
		doc.textures[texture].name = name;
		doc.images[doc.textures[texture].source].mimeType = mimeType;
		views[view(texture)] = bytes;
	}
	for (const material of [skin, body]) {
		Object.assign(material.pbrMetallicRoughness, {
			baseColorTexture: { index: color },
			metallicRoughnessTexture: { index: tissue },
			roughnessFactor: 1
		});
		material.normalTexture = { index: pores };
		// Data for the game's shader. The emissive factor stays zero, so an
		// ordinary viewer shows nothing.
		material.emissiveTexture = { index: detail };
	}

	const primitives = doc.meshes.flatMap((mesh) => mesh.primitives);
	const parts = (material) => primitives.filter((p) => doc.materials[p.material] === material);
	// Vertices are edited in place, so no other mesh may share them.
	const vertices = (primitive, key, stride) => {
		const accessor = doc.accessors[primitive.attributes[key]];
		assert.equal(doc.accessors.filter((a) => a.bufferView === accessor.bufferView).length, 1);
		assert.equal(primitives.filter((p) => p.attributes[key] === primitive.attributes[key]).length, 1);
		assert.equal(doc.bufferViews[accessor.bufferView].byteStride ?? stride, stride);
		delete accessor.min;
		delete accessor.max;
		return Array.from({ length: accessor.count }, (_, i) =>
			views[accessor.bufferView].subarray(i * stride, (i + 1) * stride)
		);
	};
	// The studio's bitangent runs down the image. In glTF green points up.
	for (const primitive of [...parts(skin), ...parts(body)])
		for (const tangent of vertices(primitive, 'TANGENT', 16))
			tangent.writeFloatLE(-tangent.readFloatLE(12), 12);

	// Vertex colors hold the tone, its occlusion and, on the face, painted
	// blush and lips. A photograph has its own paint, so keep the first two.
	// Red shows occlusion best because the paint is red as well.
	const bare = parts(body).flatMap((p) => vertices(p, 'COLOR_0', 4));
	const [red, green, blue] = [0, 1, 2].map((k) => bare.reduce((sum, c) => sum + c[k], 0));
	const open = bare.reduce((most, c) => Math.max(most, c[0]), 0);
	for (const c of parts(skin).flatMap((p) => vertices(p, 'COLOR_0', 4))) {
		// Only lips are this red. The studio also halves their brightness.
		const lip = c[1] / c[0] < (0.8 * green) / red ? 2 : 1;
		// It lightens the face by 1.105 to offset the complexion map.
		const shade = Math.min(open, (c[0] * lip) / 1.105);
		c.set([shade, (shade * green) / red, (shade * blue) / red].map(Math.round));
	}
	return pack(doc, views);
}

// One tile holds what a photograph cannot. Red and green repeat the pore
// normal twice across, blue is tissue thickness and alpha the facial folds.
// The emissive slot decodes sRGB, so encode its color channels.
function details(pore, tissue) {
	const size = tissue.width;
	assert.equal(size, pore.width * 2);
	assert.deepEqual([pore.channels, tissue.channels], [4, 4]);
	const srgb = Array.from({ length: 256 }, (_, i) => {
		const v = i / 255;
		return Math.round(255 * (v <= 0.0031308 ? v * 12.92 : 1.055 * v ** (1 / 2.4) - 0.055));
	});
	const out = Buffer.alloc(size * size * 4);
	for (let y = 0; y < size; y++) {
		for (let x = 0; x < size; x++) {
			const i = (y * size + x) * 4;
			const p = ((y % pore.width) * pore.width + (x % pore.width)) * 4;
			out[i] = srgb[pore.data[p]];
			out[i + 1] = srgb[255 - pore.data[p + 1]];
			out[i + 2] = srgb[tissue.data[i]];
			out[i + 3] = tissue.data[i + 2];
		}
	}
	return encode(size, size, 4, 8, out);
}

function pack(doc, views) {
	const pad = (bytes, fill) => Buffer.concat([bytes, Buffer.alloc(-bytes.length & 3, fill)]);
	const parts = views.map((bytes) => pad(bytes, 0));
	let size = 0;
	for (const [i, bytes] of parts.entries()) {
		Object.assign(doc.bufferViews[i], { byteOffset: size, byteLength: views[i].length });
		size += bytes.length;
	}
	doc.buffers[0].byteLength = size;
	const json = pad(Buffer.from(JSON.stringify(doc)), 32);
	const header = Buffer.from('glTF\x02\0\0\0\0\0\0\0\0\0\0\0JSON', 'latin1');
	header.writeUInt32LE(28 + json.length + size, 8);
	header.writeUInt32LE(json.length, 12);
	const chunk = Buffer.from('\0\0\0\0BIN\0', 'latin1');
	chunk.writeUInt32LE(size);
	return Buffer.concat([header, json, chunk, ...parts]);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
	const [model, set, out, studio] = process.argv.slice(2);
	const [glb, albedo, normal, roughness] = await Promise.all(
		[model, ...['albedo.jpg', 'normal.png', 'roughness.png'].map((file) => resolve(set, file))].map(
			(file) => readFile(file)
		)
	);
	const bytes = attach(glb, { albedo, normal, roughness });
	if (studio) {
		const validator = createRequire(resolve(studio, 'package.json'))('gltf-validator');
		const { issues } = await validator.validateBytes(new Uint8Array(bytes));
		const found = issues.messages.filter((m) => m.severity < 2);
		assert.equal(issues.numErrors + issues.numWarnings, 0, JSON.stringify(found.slice(0, 10), null, 2));
	}
	await writeFile(out, bytes);
	console.log(`${out} is ${bytes.length} bytes`);
}
