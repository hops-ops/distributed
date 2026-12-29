import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import test from 'node:test';

import { attach } from '../../renderer/vesper/attach.mjs';
import { decode, encode } from '../../renderer/vesper/png.mjs';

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

test('a skin set replaces the skin of a model and nothing else', async () => {
	const glb = await readFile(new URL('../../renderer/vesper/kael.glb', import.meta.url));
	const original = Buffer.from(glb);
	const before = open(original);
	const material = (model, name) => model.doc.materials.find(m => m.name === name);
	const set = {
		// The bytes pass through untouched, so an empty JPEG will do.
		albedo: Buffer.from([0xff, 0xd8, 0xff, 0xd9]),
		normal: encode(2, 2, 3, 8, Buffer.from([128, 128, 255, 200, 128, 220, 128, 200, 220, 128, 128, 255])),
		roughness: encode(2, 2, 1, 8, Buffer.from([90, 120, 150, 180]))
	};
	const bytes = attach(glb, set);
	assert.ok(glb.equals(original), 'the source model stays as it was');
	const after = open(bytes);
	const skins = ['Skin', 'Body tone'];
	for (const name of skins) {
		const { pbrMetallicRoughness: pbr, normalTexture, emissiveFactor } = material(after, name);
		for (const [slot, image] of [
			[pbr.baseColorTexture, set.albedo], [normalTexture, set.normal], [pbr.metallicRoughnessTexture, set.roughness]
		]) {
			assert.equal(slot.texCoord ?? 0, 0);
			assert.equal(slot.extensions, undefined);
			assert.ok(after.image(slot).equals(image));
		}
		assert.equal(pbr.roughnessFactor, 1);
		assert.equal(pbr.metallicFactor, 0);
		assert.equal(normalTexture.scale ?? 1, 1);
		assert.equal(emissiveFactor, undefined, 'the detail tile must not glow in a viewer');
	}
	const others = ({ doc }) => doc.materials.filter(m => !skins.includes(m.name));
	assert.deepEqual(others(after), others(before));
	for (const key of ['nodes', 'meshes', 'skins', 'animations', 'scenes'])
		assert.ok(JSON.stringify(after.doc[key]) === JSON.stringify(before.doc[key]), key);

	// Green points up the image, so the bitangent has to as well.
	for (const primitive of skins.flatMap(after.primitives)) {
		const read = model => model.view(model.doc.accessors[primitive.attributes.TANGENT].bufferView);
		const [was, is] = [read(before), read(after)];
		for (let i = 0; i < was.length; i += 16) {
			assert.ok(is.subarray(i, i + 12).equals(was.subarray(i, i + 12)));
			assert.equal(is.readFloatLE(i + 12), -was.readFloatLE(i + 12));
		}
	}
	const touched = new Set([
		...before.doc.images.slice(0, 3).map(image => image.bufferView),
		...before.primitives('Skin').map(p => before.doc.accessors[p.attributes.COLOR_0].bufferView),
		...skins.flatMap(before.primitives).map(p => before.doc.accessors[p.attributes.TANGENT].bufferView)
	]);
	for (const index of before.doc.bufferViews.keys())
		assert.equal(after.view(index).equals(before.view(index)), !touched.has(index), `buffer view ${index}`);

	// The pore tile keeps its values through the slot's sRGB decoding.
	const pores = decode(before.image(material(before, 'Skin').normalTexture));
	const detail = decode(after.image(material(after, 'Skin').emissiveTexture));
	const linear = v => 255 * (v <= 10 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4);
	for (let i = 0; i < pores.width; i++) {
		const from = (i * pores.width + i) * 4, to = (i * detail.width + i) * 4;
		assert.ok(Math.abs(linear(detail.data[to]) - pores.data[from]) < 1);
		assert.ok(Math.abs(linear(detail.data[to + 1]) - (255 - pores.data[from + 1])) < 1);
	}
	assert.throws(() => attach(bytes, set), /already/);
});
