/**
 * Compare two retained PNGs outside the timed loop, using the browser's
 * normal sRGB decoder. The reference can be another renderer or a recording
 * of the same view. A difference measures change, not which image is better.
 */
export async function compareFrames(page, before, after) {
	return page.evaluate(async sources => {
		const images = await Promise.all(sources.map(async png => {
			const image = new Image();
			image.src = 'data:image/png;base64,' + png;
			await image.decode();
			return image;
		}));
		const [a, b] = images;
		const width = a.naturalWidth, height = a.naturalHeight;
		if (width !== b.naturalWidth || height !== b.naturalHeight) {
			throw new Error('Retained image sizes differ');
		}
		function difference(w, h) {
			const ctx = new OffscreenCanvas(w, h).getContext('2d', { willReadFrequently: true });
			ctx.imageSmoothingQuality = 'high';
			const [left, right] = images.map(image => {
				ctx.clearRect(0, 0, w, h);
				ctx.drawImage(image, 0, 0, w, h);
				return ctx.getImageData(0, 0, w, h).data;
			});
			const histogram = new Uint32Array(256);
			let total = 0, peak = 0, over8 = 0;
			for (let i = 0; i < left.length; i += 4) {
				let high = 0;
				for (let c = i; c < i + 3; c++) {
					const delta = Math.abs(left[c] - right[c]);
					high = Math.max(high, delta);
					histogram[delta]++;
					total += delta;
				}
				if (high > 8) over8++;
				peak = Math.max(peak, high);
			}
			const channels = w * h * 3;
			let p95 = 0, count = histogram[0];
			while (count < 0.95 * channels) count += histogram[++p95];
			return { mean: total / channels, p95, peak, over8 };
		}
		return { width, height, rgb: difference(width, height), thumbnail: difference(32, 20) };
	}, [before.toString('base64'), after.toString('base64')]);
}
