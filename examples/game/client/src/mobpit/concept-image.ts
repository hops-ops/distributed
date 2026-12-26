/** Keep the local authoring worker within its pixel budget before allocating a bitmap. */
export function checkConceptSize(width: number, height: number) {
	const short = Math.min(width, height);
	const long = Math.max(width, height);
	if (short < 16 || long > 8192 || width * height > 16 * 1024 * 1024 || long > 32 * short) {
		throw new Error('Choose an image with 16 to 8192 pixels per side, up to 16 megapixels and at most a 32:1 aspect ratio.');
	}
}

const INVALID = 'Choose a readable PNG or JPEG concept image.';

// Skip length-delimited JPEG segments, including embedded thumbnails. The
// first Start Of Frame gives the outer image height and width. Stop before
// entropy-coded data, where marker-like bytes no longer denote headers.
function jpegSize(view: DataView): [number, number] | undefined {
	let at = 2;
	while (at < view.byteLength) {
		if (view.getUint8(at++) !== 0xff) throw new Error(INVALID);
		while (at < view.byteLength && view.getUint8(at) === 0xff) at++;
		if (at + 3 > view.byteLength) return;
		const type = view.getUint8(at++);
		if (type === 0x01) continue;
		if (type === 0 || (type >= 0xd0 && type <= 0xda)) throw new Error(INVALID);
		const length = view.getUint16(at);
		if (length < 2) throw new Error(INVALID);
		if (type >= 0xc0 && type <= 0xcf && type !== 0xc4 && type !== 0xc8 && type !== 0xcc) {
			if (length < 8) throw new Error(INVALID);
			if (at + 7 > view.byteLength) return;
			return [view.getUint16(at + 5), view.getUint16(at + 3)];
		}
		at += length;
	}
}

export async function checkConceptImage(file: Blob) {
	if (file.size > 32 * 1024 * 1024) throw new Error('Choose an image up to 32 MiB.');
	const prefix = new DataView(await file.slice(0, 65536).arrayBuffer());
	if (prefix.byteLength >= 24 && prefix.getUint32(0) === 0x89504e47 && prefix.getUint32(4) === 0x0d0a1a0a
		&& prefix.getUint32(8) === 13 && prefix.getUint32(12) === 0x49484452) {
		return checkConceptSize(prefix.getUint32(16), prefix.getUint32(20));
	}
	if (prefix.byteLength >= 4 && prefix.getUint16(0) === 0xffd8) {
		// Some camera profiles span several 64 KiB application segments.
		let size = jpegSize(prefix);
		if (!size && prefix.byteLength < file.size) size = jpegSize(new DataView(await file.arrayBuffer()));
		if (size) return checkConceptSize(...size);
	}
	throw new Error(INVALID);
}
