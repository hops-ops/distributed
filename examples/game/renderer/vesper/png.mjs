// The offline tools write plain PNG without an image library.
import assert from 'node:assert/strict';
import { crc32, deflateSync } from 'node:zlib';

const COLOR = { 1: 0, 3: 2, 4: 6 };

export function encode(width, height, channels, depth, data) {
	const stride = width * channels * (depth / 8);
	assert.equal(data.length, stride * height);
	const raw = Buffer.alloc((stride + 1) * height);
	for (let y = 0; y < height; y++) data.copy(raw, y * (stride + 1) + 1, y * stride, (y + 1) * stride);
	const chunk = (type, body) => {
		const out = Buffer.alloc(body.length + 12);
		out.writeUInt32BE(body.length);
		out.write(type, 4, 'latin1');
		body.copy(out, 8);
		out.writeUInt32BE(crc32(out.subarray(4, body.length + 8)), body.length + 8);
		return out;
	};
	const head = Buffer.alloc(13);
	head.writeUInt32BE(width);
	head.writeUInt32BE(height, 4);
	head[8] = depth;
	head[9] = COLOR[channels];
	return Buffer.concat([
		Buffer.from('\x89PNG\r\n\x1a\n', 'latin1'),
		chunk('IHDR', head),
		chunk('IDAT', deflateSync(raw, { level: 6 })),
		chunk('IEND', Buffer.alloc(0))
	]);
}
