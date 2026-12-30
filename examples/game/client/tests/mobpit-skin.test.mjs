import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import test from 'node:test';

import { attach, dress } from '../../renderer/vesper/attach.mjs';

function open(glb) {
	assert.equal(glb.readUInt32LE(8), glb.length);
	const end = 20 + glb.readUInt32LE(12);
	const doc = JSON.parse(glb.subarray(20, end));
	const view = index => {
		const { byteOffset = 0, byteLength } = doc.bufferViews[index];
		return glb.subarray(end + 8 + byteOffset, end + 8 + byteOffset + byteLength);
	};
	return {
		doc, view,
		image: slot => view(doc.images[doc.textures[slot.index].source].bufferView),
		primitives: name => doc.meshes.flatMap(mesh => mesh.primitives).filter(p => doc.materials[p.material].name === name)
	};
}

test('a photograph replaces the skin of a model and nothing else', async () => {
	const glb = await readFile(new URL('../../renderer/vesper/kael.glb', import.meta.url));
	const original = Buffer.from(glb);
	const before = open(original);
	// The bytes pass through untouched, so an empty JPEG will do.
	const albedo = Buffer.from([0xff, 0xd8, 0xff, 0xd9]);
	const growth = Buffer.from([0xff, 0xd8, 0, 0xff, 0xd9]);
	const bytes = attach(glb, albedo, growth);
	assert.ok(glb.equals(original), 'the source model stays as it was');
	const after = open(bytes);

	const skins = ['Skin', 'Body tone'];
	for (const name of skins) {
		const [was, is] = [before, after].map(({ doc }) => doc.materials.find(m => m.name === name));
		const photograph = is.pbrMetallicRoughness.baseColorTexture;
		assert.ok(after.image(photograph).equals(albedo));
		// The body is marked by the same texture, so it is uploaded once. A texture
		// transform or a second UV set would make the importer copy it. The face
		// is marked by the hair that grows on it.
		assert.deepEqual(photograph, { index: photograph.index });
		if (name === 'Skin') assert.ok(after.image(is.emissiveTexture).equals(growth));
		else assert.deepEqual(is.emissiveTexture, photograph);
		assert.equal(is.emissiveFactor, undefined, 'the photograph must not glow in a viewer');
		// Pores, tissue and folds stay where the shader finds them on any skin.
		const { emissiveTexture, ...rest } = is;
		rest.pbrMetallicRoughness = { ...rest.pbrMetallicRoughness, baseColorTexture: was.pbrMetallicRoughness.baseColorTexture };
		assert.deepEqual(rest, { ...was, pbrMetallicRoughness: { baseColorTexture: undefined, ...was.pbrMetallicRoughness } });
	}
	const others = ({ doc }) => doc.materials.filter(m => !skins.includes(m.name));
	assert.deepEqual(others(after), others(before));
	for (const key of ['nodes', 'meshes', 'skins', 'animations', 'scenes'])
		assert.ok(JSON.stringify(after.doc[key]) === JSON.stringify(before.doc[key]), key);
	assert.equal(after.doc.images.length, before.doc.images.length + 1);

	const painted = before.doc.materials.find(m => m.name === 'Skin').pbrMetallicRoughness.baseColorTexture;
	const touched = new Set([
		before.doc.images[before.doc.textures[painted.index].source].bufferView,
		// The drawn bristles are as light as the photographed beard they stand in.
		...['Skin', 'Beard_strands'].flatMap(before.primitives)
			.map(p => before.doc.accessors[p.attributes.COLOR_0].bufferView)
	]);
	for (const index of before.doc.bufferViews.keys())
		assert.equal(after.view(index).equals(before.view(index)), !touched.has(index), `buffer view ${index}`);

	assert.throws(() => attach(bytes, albedo, growth), /already/);
	assert.throws(() => attach(glb, Buffer.from('\x89PNG', 'latin1'), growth), /not a JPEG/);
});

const worn = {
	coat_4: ['coat_4_Shell_Textile'],
	tee: ['Crew neck T-shirt'],
	jeans: ['Ankle_jeans', 'Jeans \u00b7 indigo', 'Tucked_jeans'],
	Windswept: ['Windswept']
};
for (const [set, names] of Object.entries(worn))
	test(`a photographed ${set} goes on what wears it and changes nothing else`, async () => {
		const glb = await readFile(new URL('../../renderer/vesper/kael.glb', import.meta.url));
		const before = open(glb);
		const albedo = Buffer.from([0xff, 0xd8, 0xff, 0xd9]);
		const after = open(dress(glb, set, albedo));

		const photographed = new Set();
		for (const [index, node] of before.doc.nodes.entries()) {
			assert.deepEqual(after.doc.nodes[index], node);
			if (node.mesh === undefined) continue;
			const [was, is] = [before, after].map(({ doc }) => doc.meshes[node.mesh].primitives);
			for (const [i, primitive] of is.entries()) {
				const [old, material] = [before.doc.materials[was[i].material], after.doc.materials[primitive.material]];
				assert.deepEqual({ ...primitive, material: 0 }, { ...was[i], material: 0 });
				if (!material.emissiveTexture) {
					assert.deepEqual(material, old, node.name);
					continue;
				}
				photographed.add(node.name);
				assert.ok(after.image(material.emissiveTexture).equals(albedo));
				assert.equal(material.emissiveFactor, undefined, 'the photograph must not glow in a viewer');
				// Dye and weave stay: every color of the garment wears the photograph.
				const { emissiveTexture, ...rest } = material;
				assert.deepEqual({ ...rest, name: old.name }, old);
			}
		}
		assert.deepEqual([...photographed].sort(), names);
		for (const key of ['skins', 'animations', 'scenes', 'accessors'])
			assert.ok(JSON.stringify(after.doc[key]) === JSON.stringify(before.doc[key]), key);
		assert.equal(after.doc.images.length, before.doc.images.length + 1, 'one picture for all that wear it');
		for (const index of before.doc.bufferViews.keys())
			assert.ok(after.view(index).equals(before.view(index)), `buffer view ${index}`);
		assert.throws(() => dress(glb, 'coat_99', albedo), /nothing to wear it/);
	});
