// animaJS packs hold one glTF scene per species. A room needs a handful of
// species, so each scene becomes a GLB of its own. Nothing is re-encoded:
// buffer views are copied whole and `asset`, with the licence text in its
// extras, travels with every file. A base colour picture leaves the GLB as
// the JPEG it is, so the client decodes it and Node can read the mesh.
//
// Assumes what the animaJS files contain: flat nodes with one mesh each, no
// skins, cameras, samplers, morph targets or sparse accessors, one embedded
// buffer, and no picture but a base colour. Anything else throws.

const MAGIC = 0x46546c67;
const JSON_CHUNK = 0x4e4f534a;
const BIN_CHUNK = 0x004e4942;

export function readGlb(bytes) {
	const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
	if (bytes.byteLength < 20 || view.getUint32(0, true) !== MAGIC || view.getUint32(4, true) !== 2) throw new Error('not a glTF 2 binary');
	if (view.getUint32(8, true) !== bytes.byteLength) throw new Error('truncated GLB');
	const chunks = new Map();
	for (let at = 12; at < bytes.byteLength; ) {
		const length = view.getUint32(at, true);
		chunks.set(view.getUint32(at + 4, true), bytes.subarray(at + 8, at + 8 + length));
		at += 8 + length;
	}
	const json = chunks.get(JSON_CHUNK);
	if (!json) throw new Error('GLB without a JSON chunk');
	return { gltf: JSON.parse(new TextDecoder().decode(json)), bin: chunks.get(BIN_CHUNK) ?? new Uint8Array() };
}

export function writeGlb(gltf, bin) {
	const pad = (length) => (4 - (length % 4)) % 4;
	const json = new TextEncoder().encode(JSON.stringify(gltf));
	const [jsonLength, binLength] = [json.length + pad(json.length), bin.length + pad(bin.length)];
	const out = new Uint8Array(12 + 8 + jsonLength + 8 + binLength);
	const view = new DataView(out.buffer);
	view.setUint32(0, MAGIC, true);
	view.setUint32(4, 2, true);
	view.setUint32(8, out.length, true);
	view.setUint32(12, jsonLength, true);
	view.setUint32(16, JSON_CHUNK, true);
	out.fill(0x20, 20, 20 + jsonLength);
	out.set(json, 20);
	view.setUint32(20 + jsonLength, binLength, true);
	view.setUint32(24 + jsonLength, BIN_CHUNK, true);
	out.set(bin, 28 + jsonLength);
	return out;
}

/** Number each used entry of `source` in order of first use. */
function renumber(source, what) {
	const order = new Map();
	return {
		order,
		of(index) {
			if (!Number.isInteger(index) || !source?.[index]) throw new Error(`missing ${what} ${index}`);
			if (!order.has(index)) order.set(index, order.size);
			return order.get(index);
		},
		list: (change = (entry) => entry) => [...order.keys()].map((index) => change(source[index]))
	};
}

/** One `[key, glb, { far, picture }]` per scene of a pack. `far` is the
 * distant level. `picture` is the base colour image of a textured model. */
export function splitGlb(bytes) {
	const { gltf, bin } = readGlb(bytes);
	for (const field of ['skins', 'cameras', 'samplers', 'animations']) {
		if (gltf[field]?.length) throw new Error(`unexpected ${field} in an animaJS pack`);
	}
	if (gltf.buffers?.length !== 1 || gltf.buffers[0].uri) throw new Error('expected one embedded buffer');
	const slice = (view, key) => {
		const start = view?.byteOffset ?? 0;
		if (view?.buffer !== 0 || start + view.byteLength > bin.length) throw new Error(`${key}: buffer view outside the pack`);
		return bin.subarray(start, start + view.byteLength);
	};
	return (gltf.scenes ?? []).map((scene) => {
		const key = scene.extras?.key ?? scene.name;
		if (!/^[a-z][a-z0-9-]*$/.test(key ?? '')) throw new Error(`scene without a usable key: ${key}`);
		const [nodes, meshes, materials, accessors, views] = ['node', 'mesh', 'material', 'accessor', 'buffer view'].map((what, i) =>
			renumber([gltf.nodes, gltf.meshes, gltf.materials, gltf.accessors, gltf.bufferViews][i], what)
		);
		const roots = scene.nodes.map(nodes.of);
		const out = { asset: gltf.asset, scene: 0, scenes: [{ ...scene, nodes: roots }] };
		if (gltf.extensionsUsed) out.extensionsUsed = gltf.extensionsUsed;
		if (gltf.extensionsRequired) out.extensionsRequired = gltf.extensionsRequired;
		out.nodes = nodes.list((node) => {
			if (node.children || node.skin !== undefined || node.camera !== undefined) throw new Error(`${key}: nested or bound node`);
			return node.mesh === undefined ? node : { ...node, mesh: meshes.of(node.mesh) };
		});
		out.meshes = meshes.list((mesh) => ({
			...mesh,
			primitives: mesh.primitives.map((primitive) => {
				if (primitive.targets) throw new Error(`${key}: morph targets`);
				const part = { ...primitive, attributes: Object.fromEntries(Object.entries(primitive.attributes).map(([name, index]) => [name, accessors.of(index)])) };
				if (primitive.indices !== undefined) part.indices = accessors.of(primitive.indices);
				if (primitive.material !== undefined) part.material = materials.of(primitive.material);
				return part;
			})
		}));
		const pictures = new Set();
		if (materials.order.size) {
			out.materials = materials.list((material) => {
				const { baseColorTexture, ...surface } = material.pbrMetallicRoughness ?? {};
				if (JSON.stringify({ ...material, pbrMetallicRoughness: surface }).includes('Texture"')) throw new Error(`${key}: a picture that is not a base colour`);
				if (!baseColorTexture) return material;
				const image = gltf.images?.[gltf.textures?.[baseColorTexture.index]?.source];
				if (baseColorTexture.texCoord || image?.mimeType !== 'image/jpeg') throw new Error(`${key}: unusable base colour picture`);
				pictures.add(image.bufferView);
				return { ...material, pbrMetallicRoughness: surface };
			});
		}
		if (pictures.size > 1) throw new Error(`${key}: more than one picture`);
		out.accessors = accessors.list((accessor) => {
			if (accessor.sparse || accessor.bufferView === undefined) throw new Error(`${key}: sparse or empty accessor`);
			return { ...accessor, bufferView: views.of(accessor.bufferView) };
		});
		const parts = [];
		let length = 0;
		out.bufferViews = views.list((view) => {
			const bytes = slice(view, key);
			length += (4 - (length % 4)) % 4;
			parts.push([length, bytes]);
			length += view.byteLength;
			return { ...view, buffer: 0, byteOffset: parts.at(-1)[0] };
		});
		const data = new Uint8Array(length);
		for (const [at, bytes] of parts) data.set(bytes, at);
		out.buffers = [{ byteLength: length }];
		const picture = pictures.size ? slice(gltf.bufferViews[[...pictures][0]], key).slice() : undefined;
		return [key, writeGlb(out, data), { far: scene.extras?.lod === 1, picture }];
	});
}

/** Steps per unit: a quarter of a millimetre, and half a degree. */
const GRID = { POSITION: 4096, NORMAL: 128 };

/** A copy of a GLB with positions and normals rounded to a binary grid. They
 * stay 32-bit floats, so it is the same glTF, but a float with few
 * significant bits ends in zero bytes and the file compresses to half. */
export function coarsen(bytes) {
	const { gltf, bin } = readGlb(bytes.slice());
	const view = new DataView(bin.buffer, bin.byteOffset, bin.byteLength);
	const done = new Set();
	for (const mesh of gltf.meshes ?? []) {
		for (const primitive of mesh.primitives) {
			for (const [name, steps] of Object.entries(GRID)) {
				const index = primitive.attributes[name];
				if (index === undefined || done.has(index)) continue;
				done.add(index);
				const accessor = gltf.accessors[index];
				const slice = gltf.bufferViews[accessor.bufferView];
				if (accessor.componentType !== 5126 || accessor.type !== 'VEC3' || accessor.sparse || !slice) throw new Error(`${name} is not a plain float vector`);
				const start = (slice.byteOffset ?? 0) + (accessor.byteOffset ?? 0);
				const [min, max] = [[Infinity, Infinity, Infinity], [-Infinity, -Infinity, -Infinity]];
				for (let i = 0; i < accessor.count; i++) {
					for (let axis = 0; axis < 3; axis++) {
						const at = start + i * (slice.byteStride ?? 12) + axis * 4;
						const value = Math.round(view.getFloat32(at, true) * steps) / steps;
						view.setFloat32(at, value, true);
						min[axis] = Math.min(min[axis], value);
						max[axis] = Math.max(max[axis], value);
					}
				}
				// glTF requires the bounds of positions to be exact.
				if (accessor.min) Object.assign(accessor, { min, max });
			}
		}
	}
	return writeGlb(gltf, bin);
}
