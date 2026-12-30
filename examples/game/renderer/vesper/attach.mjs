// Put a photographed skin or fabric on a model.
//
//     node vesper/attach.mjs <model.glb> <out.glb> [skin=<set>] [<garment>=<set> ...] [gnm-studio]
//
// A set holds albedo.jpg. A skin's lies on TEXCOORD_0, and has the hair that grows on
// the head in growth.jpg. A fabric's and a haircut's lie on a chart of where the
// part is at rest (../src/render/avatar/cloth.wgsl). Relief and roughness of skin come
// from the photograph too, while shading (../src/render/avatar/surface.wgsl).
// Given a studio checkout, its Khronos validator checks the result.
import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

function read(glb, albedo) {
	assert.equal(albedo.readUInt16BE(), 0xffd8, 'the albedo is not a JPEG');
	const end = 20 + glb.readUInt32LE(12);
	const doc = JSON.parse(glb.subarray(20, end));
	const bin = Buffer.from(glb.subarray(end + 8));
	const views = doc.bufferViews.map(({ byteOffset = 0, byteLength }) =>
		bin.subarray(byteOffset, byteOffset + byteLength)
	);
	return { doc, views };
}

// What wears each set. A jacket's trim keeps its own look, so a set of any other name
// goes on the shell of that garment. Jeans are the same above every shoe.
const wearers = {
	tee: ['Crew neck T-shirt'],
	jeans: ['Jeans \u00b7 indigo', 'Ankle_jeans', 'Tucked_jeans'],
	Windswept: ['Windswept']
};

// The dye stays in the vertex colors and the weave in the base texture, so
// every color of the garment wears the same photograph. As with skin, a
// filled emissive slot is the sign and an ordinary viewer shows nothing.
export function dress(glb, set, albedo) {
	const { doc, views } = read(glb, albedo);
	const names = wearers[set] ?? [set + '_Shell_Textile'];
	const worn = names.flatMap((name) => doc.nodes.filter((node) => node.name === name));
	assert.equal(worn.length, names.length, set + ' has nothing to wear it');
	doc.bufferViews.push({ buffer: 0 });
	doc.images.push({ bufferView: views.push(albedo) - 1, mimeType: 'image/jpeg' });
	const own = new Map();
	for (const primitive of worn.flatMap((node) => doc.meshes[node.mesh].primitives)) {
		// Other shirts and haircuts share the material, and were not photographed.
		if (!own.has(primitive.material)) {
			const material = structuredClone(doc.materials[primitive.material]);
			assert.ok(!material.emissiveTexture, set + ' already has a photograph');
			// The sampler of the weave repeats, which closes the chart of a trunk or a head.
			const { sampler } = doc.textures[material.pbrMetallicRoughness.baseColorTexture.index];
			const index = doc.textures.push({ name: 'Photographed ' + set, sampler, source: doc.images.length - 1 }) - 1;
			material.name += ' photographed';
			material.emissiveTexture = { index };
			own.set(primitive.material, doc.materials.push(material) - 1);
		}
		primitive.material = own.get(primitive.material);
	}
	return pack(doc, views);
}

// growth says where hair grows on the head (vesper/footage).
export function attach(glb, albedo, growth) {
	const { doc, views } = read(glb, albedo);
	const [skin, body] = ['Skin', 'Body tone'].map((name) => doc.materials.find((m) => m.name === name));
	assert.ok(!skin.emissiveTexture, 'this model already has a photographed skin');

	// The photograph takes the place of the painted face. Nothing else uses it.
	const { index } = skin.pbrMetallicRoughness.baseColorTexture;
	const texture = doc.textures[index];
	const image = doc.images[texture.source];
	texture.name = 'Photographed color';
	image.mimeType = 'image/jpeg';
	views[image.bufferView] = albedo;
	for (const material of [skin, body]) {
		material.pbrMetallicRoughness.baseColorTexture = { index };
		// A filled slot tells the game's shader that this is a photograph.
		// The emissive factor stays zero, so an ordinary viewer shows nothing.
		material.emissiveTexture = { index };
	}
	doc.bufferViews.push({ buffer: 0 });
	doc.images.push({ bufferView: views.push(growth) - 1, mimeType: 'image/jpeg' });
	const hair = doc.textures.push({ name: 'Growth', sampler: texture.sampler, source: doc.images.length - 1 }) - 1;
	skin.emissiveTexture = { index: hair };

	const primitives = doc.meshes.flatMap((mesh) => mesh.primitives);
	const parts = (material) => primitives.filter((p) => doc.materials[p.material] === material);
	// Colors are edited in place, so no other mesh may share them.
	const colors = (primitive) => {
		const accessor = doc.accessors[primitive.attributes.COLOR_0];
		assert.equal(doc.accessors.filter((a) => a.bufferView === accessor.bufferView).length, 1);
		assert.equal(primitives.filter((p) => p.attributes.COLOR_0 === primitive.attributes.COLOR_0).length, 1);
		assert.equal(doc.bufferViews[accessor.bufferView].byteStride ?? 4, 4);
		delete accessor.min;
		delete accessor.max;
		return Array.from({ length: accessor.count }, (_, i) =>
			views[accessor.bufferView].subarray(i * 4, (i + 1) * 4)
		);
	};

	// Vertex colors hold the tone, its occlusion and, on the face, painted
	// blush and lips. A photograph has its own paint, so keep the first two.
	// Red shows occlusion best because the paint is red as well.
	const bare = parts(body).flatMap(colors);
	const [red, green, blue] = [0, 1, 2].map((k) => bare.reduce((sum, c) => sum + c[k], 0));
	const open = bare.reduce((most, c) => Math.max(most, c[0]), 0);
	for (const c of parts(skin).flatMap(colors)) {
		// Only lips are this red. The studio also halves their brightness.
		const lip = c[1] / c[0] < (0.8 * green) / red ? 2 : 1;
		// It lightens the face by 1.105 to offset the complexion map.
		const shade = Math.min(open, (c[0] * lip) / 1.105);
		c.set([shade, (shade * green) / red, (shade * blue) / red].map(Math.round));
	}
	// Bristles stand in a photographed beard now, and no longer have to make it alone.
	for (const c of parts(doc.materials.find((m) => m.name === 'Beard_strands')).flatMap(colors))
		for (const k of [0, 1, 2]) c[k] = Math.min(255, c[k] * 3.5);
	return pack(doc, views);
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
	const [model, out, ...rest] = process.argv.slice(2);
	const studio = rest.find((argument) => !argument.includes('='));
	let bytes = await readFile(model);
	for (const [part, set] of rest.filter((argument) => argument.includes('=')).map((argument) => argument.split('='))) {
		const albedo = await readFile(resolve(set, 'albedo.jpg'));
		if (part === 'skin') bytes = attach(bytes, albedo, await readFile(resolve(set, 'growth.jpg')));
		else bytes = dress(bytes, part, albedo);
	}
	if (studio) {
		const validator = createRequire(resolve(studio, 'package.json'))('gltf-validator');
		const { issues } = await validator.validateBytes(new Uint8Array(bytes));
		const found = issues.messages.filter((m) => m.severity < 2);
		assert.equal(issues.numErrors + issues.numWarnings, 0, JSON.stringify(found.slice(0, 10), null, 2));
	}
	await writeFile(out, bytes);
	console.log(`${out} is ${bytes.length} bytes`);
}
