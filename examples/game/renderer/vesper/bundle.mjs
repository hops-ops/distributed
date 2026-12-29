// The portable models remain complete and independent. One frame lets
// the web download reuse common maps, rig data and animation samples.
//
//     node vesper/bundle.mjs <out.zst> <kael.glb> <lyra.glb>
import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
import { constants, zstdCompressSync, zstdDecompressSync } from 'node:zlib';

const [out, ...models] = process.argv.slice(2);
assert.equal(models.length, 2);
const parts = await Promise.all(models.map((path) => readFile(path)));
for (const part of parts) {
	assert.equal(part.toString('ascii', 0, 4), 'glTF');
	assert.equal(part.readUInt32LE(4), 2);
	assert.equal(part.readUInt32LE(8), part.length);
}
const pair = Buffer.concat(parts);
assert.ok(pair.length <= 256 * 1024 * 1024, 'increase the client limit before publishing larger models');
const bundle = zstdCompressSync(pair, {
	params: {
		// The shared images are more than 32 MiB apart in the expanded pair.
		[constants.ZSTD_c_windowLog]: 26,
		[constants.ZSTD_c_enableLongDistanceMatching]: 1,
		[constants.ZSTD_c_compressionLevel]: 13
	}
});
assert.ok(zstdDecompressSync(bundle).equals(pair));
await writeFile(out, bundle);
console.log(`Vesper download is ${bundle.length} bytes for ${pair.length} bytes of GLB`);
