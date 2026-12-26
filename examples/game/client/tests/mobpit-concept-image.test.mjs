import assert from 'node:assert/strict';
import test from 'node:test';
import { checkConceptImage } from '../src/mobpit/concept-image.ts';

// Deliberately header-only. The actual PNG/JPEG decoders run in the browser suite.
function png(width, height) {
	const image = Buffer.alloc(24);
	image.write('89504e470d0a1a0a0000000d49484452', 'hex');
	image.writeUInt32BE(width, 16);
	image.writeUInt32BE(height, 20);
	return new Blob([image]);
}

function jpeg(width, height, marker = 0xc0, extra = []) {
	const frame = Buffer.from([255, marker, 0, 11, 8, 0, 0, 0, 0, 1, 1, 17, 0]);
	frame.writeUInt16BE(height, 5);
	frame.writeUInt16BE(width, 7);
	return new Blob([Buffer.from([255, 216]), ...extra, frame]);
}

test('both concept tools reject oversized images before bitmap allocation', async () => {
	for (const header of [png, jpeg]) {
		for (const size of [[16, 16], [8192, 2048], [4096, 4096], [512, 16]]) {
			await checkConceptImage(header(...size));
		}
		for (const size of [[8, 32], [16, 513], [8193, 256], [4096, 4097], [16384, 16384]]) {
			await assert.rejects(checkConceptImage(header(...size)), /megapixels/);
		}
	}
});

test('progressive JPEG uses the outer frame after padding, thumbnails and a long camera profile', async () => {
	const profile = Buffer.alloc(65537);
	profile.set([255, 225, 255, 255, 255, 192, 0, 11, 8, 0, 32, 0, 64]);
	const extra = [profile, Buffer.from([255, 255, 196, 0, 2, 255])];
	await checkConceptImage(jpeg(2048, 1024, 0xc2, extra));
	await assert.rejects(checkConceptImage(jpeg(8192, 4096, 0xc2, extra)), /megapixels/);
});

test('missing and truncated frame headers never advance to an image decoder', async () => {
	const corrupt = [png(24, 64).slice(0, 23), jpeg(24, 64).slice(0, 10), jpeg(64, 64, 0xda),
		jpeg(32, 32, 0xc0, [Buffer.from([255, 224, 0, 1])]), new Blob(['bad'], { type: 'image/png' })];
	for (const header of corrupt) await assert.rejects(checkConceptImage(header), /PNG or JPEG/);
});
