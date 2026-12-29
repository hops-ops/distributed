// The offline tools read and write plain PNG without an image library.
import assert from 'node:assert/strict';
import { crc32, deflateSync, inflateSync } from 'node:zlib';

const SIGNATURE = Buffer.from('\x89PNG\r\n\x1a\n', 'latin1');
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
		SIGNATURE,
		chunk('IHDR', head),
		chunk('IDAT', deflateSync(raw, { level: 6 })),
		chunk('IEND', Buffer.alloc(0))
	]);
}

// Eight bits per channel, not interlaced: what canvas encoders write.
export function decode(png) {
	assert.ok(png.subarray(0, 8).equals(SIGNATURE), 'not a PNG');
	// Stop at the end chunk. Images embedded in a GLB can carry padding.
	const chunks = [];
	for (let at = 8; chunks.at(-1)?.[0] !== 'IEND'; ) {
		const length = png.readUInt32BE(at);
		chunks.push([png.toString('latin1', at + 4, at + 8), png.subarray(at + 8, at + 8 + length)]);
		at += length + 12;
	}
	const head = chunks[0][1];
	const width = head.readUInt32BE(0),
		height = head.readUInt32BE(4);
	const channels = Number(Object.keys(COLOR).find((n) => COLOR[n] === head[9]));
	assert.ok(channels && head[8] === 8 && head[12] === 0, 'unsupported PNG layout');
	const raw = inflateSync(Buffer.concat(chunks.filter(([type]) => type === 'IDAT').map(([, body]) => body)));
	const stride = width * channels;
	const data = Buffer.alloc(stride * height);
	for (let y = 0; y < height; y++) {
		const filter = raw[y * (stride + 1)];
		for (let x = 0; x < stride; x++) {
			const i = y * stride + x;
			const left = x >= channels ? data[i - channels] : 0;
			const up = y ? data[i - stride] : 0;
			const corner = x >= channels && y ? data[i - stride - channels] : 0;
			let guess = 0;
			if (filter === 1) guess = left;
			else if (filter === 2) guess = up;
			else if (filter === 3) guess = (left + up) >> 1;
			else if (filter === 4) {
				const [a, b, c] = [left, up, corner].map((v) => Math.abs(left + up - corner - v));
				guess = a <= b && a <= c ? left : b <= c ? up : corner;
			}
			data[i] = raw[i + y + 1] + guess;
		}
	}
	return { width, height, channels, data };
}
