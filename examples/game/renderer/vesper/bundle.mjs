// The portable models remain complete and independent. One frame lets
// the web download reuse common maps, rig data and animation samples.
//
//     node vesper/bundle.mjs <out.zst> <kael.glb> <lyra.glb> [renderer build]
import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
import { pathToFileURL } from 'node:url';
import { constants, zstdCompressSync, zstdDecompressSync } from 'node:zlib';

const [out, kael, lyra, build] = process.argv.slice(2);
assert.ok(lyra, 'pass both models');
const parts = await Promise.all([kael, lyra].map((path) => readFile(path)));

// Store the change in each byte of a vertex relative to the same byte
// in the preceding vertex. Keeping each lane together lets Zstandard
// compress e.g. the high bytes of coordinates separately from the low bits.
// A block header is one stride byte and a 24-bit little-endian byte count.
// A zero stride copies JSON, images and padding verbatim.
const blocks = [Buffer.from('VSP3')];
function block(bytes, stride = 0) {
	if (!bytes.length) return;
	const header = Buffer.alloc(4);
	header[0] = stride;
	header.writeUIntLE(bytes.length, 1, 3);
	blocks.push(header);
	if (!stride) {
		blocks.push(bytes);
		return;
	}
	assert.ok([2, 4, 8, 12, 16].includes(stride) && bytes.length <= 1024 * 1024);
	assert.equal(bytes.length % stride, 0);
	const deltas = Buffer.alloc(bytes.length);
	let at = 0;
	for (let lane = 0; lane < stride; lane++) {
		let previous = 0;
		for (let i = lane; i < bytes.length; i += stride) {
			deltas[at++] = bytes[i] - previous;
			previous = bytes[i];
		}
	}
	blocks.push(deltas);
}

for (const part of parts) {
	assert.equal(part.toString('ascii', 0, 4), 'glTF');
	assert.equal(part.readUInt32LE(4), 2);
	assert.equal(part.readUInt32LE(8), part.length);
	const end = 20 + part.readUInt32LE(12);
	const doc = JSON.parse(part.toString('utf8', 20, end));
	const images = new Set(doc.images.map(image => image.bufferView));
	let offset = 0;
	for (const [index, view] of doc.bufferViews.entries()) {
		if (images.has(index)) continue;
		const start = end + 8 + (view.byteOffset ?? 0);
		assert.ok(start >= offset && start + view.byteLength <= part.length);
		block(part.subarray(offset, start));
		offset = start + view.byteLength;
		// Vesper stores unsigned short indices and float animation samples.
		block(part.subarray(start, offset), view.byteStride ?? (view.target === 34963 ? 2 : 4));
	}
	block(part.subarray(offset));
}
const packed = Buffer.concat(blocks);
assert.ok(packed.length <= 128 * 1024 * 1024, 'increase the client limit before publishing larger models');
const bundle = zstdCompressSync(packed, {
	params: {
		// The shared images are more than 32 MiB apart in the expanded pair.
		[constants.ZSTD_c_windowLog]: 26,
		[constants.ZSTD_c_enableLongDistanceMatching]: 1,
		[constants.ZSTD_c_compressionLevel]: 18
	}
});

// The renderer build passes its output directory. Verify the shipping
// decoder, including its in-place expansion, against the portable GLBs.
if (build) {
	const root = pathToFileURL(build + '/');
	const glue = await import(new URL('mobpit_renderer.js', root));
	await glue.default({ module_or_path: await readFile(new URL('mobpit_renderer_bg.wasm', root)) });
	const decoded = await glue.expandAvatarBundle(bundle);
	assert.ok(Buffer.concat(parts).equals(decoded), 'Vesper decoder changed the models');
} else {
	assert.ok(zstdDecompressSync(bundle).equals(packed));
}
await writeFile(out, bundle);
console.log(`Vesper download is ${bundle.length} bytes for ${parts[0].length + parts[1].length} bytes of GLB`);
