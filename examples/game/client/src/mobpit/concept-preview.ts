import type { ConceptMetadata, ConceptPreview } from './concept.ts';

/** Draw the same raster used by the facade analyser. All guides are measured
 * evidence in source coordinates, even after the user changes the building. */
export function drawFacade(canvas: HTMLCanvasElement, preview: ConceptPreview, data: ConceptMetadata, guides: boolean) {
	const { width, height, rgb } = preview;
	canvas.width = width;
	canvas.height = height;
	const ctx = canvas.getContext('2d');
	if (!ctx) return;
	const pixels = ctx.createImageData(width, height);
	for (let from = 0, to = 0; from < rgb.length; from += 3, to += 4) {
		pixels.data[to] = rgb[from];
		pixels.data[to + 1] = rgb[from + 1];
		pixels.data[to + 2] = rgb[from + 2];
		pixels.data[to + 3] = 255;
	}
	ctx.putImageData(pixels, 0, 0);
	if (!guides) return;
	const { bounds, facade, wallCrop, roofline, storeyLines, windows, columns } = data.evidence;
	const line = Math.max(1.25, Math.max(width, height) / 220);
	ctx.lineWidth = line;
	ctx.lineJoin = 'round';
	const rect = ([x0, y0, x1, y1]: [number, number, number, number], color: string) => {
		ctx.strokeStyle = color;
		ctx.strokeRect(x0 * width, y0 * height, (x1 - x0) * width, (y1 - y0) * height);
	};
	// A bright edge over a dark shadow is readable on snow, stone and sky.
	ctx.shadowColor = '#14212a';
	ctx.shadowBlur = line * 1.2;
	ctx.setLineDash([line * 3, line * 3]);
	rect(bounds, '#ffffffb0');
	rect(facade, '#d0eee3a0');
	ctx.strokeStyle = '#e6f5eb9f';
	for (const y of storeyLines) {
		ctx.beginPath();
		ctx.moveTo(facade[0] * width, y * height);
		ctx.lineTo(facade[2] * width, y * height);
		ctx.stroke();
	}
	ctx.setLineDash([]);
	ctx.lineWidth = line * 1.5;
	ctx.strokeStyle = '#ffce73';
	ctx.beginPath();
	for (const [i, [x, y]] of roofline.entries()) {
		if (i === 0) ctx.moveTo(x * width, y * height);
		else ctx.lineTo(x * width, y * height);
	}
	ctx.stroke();
	ctx.lineWidth = line * 1.3;
	windows.forEach(window => rect(window, '#fff4da'));
	columns.forEach(column => rect(column, '#fff4da'));
	const [x, y, w, h] = wallCrop;
	ctx.fillStyle = '#69ead55f';
	ctx.fillRect(x, y, w, h);
	ctx.strokeStyle = '#4df7d8';
	ctx.strokeRect(x, y, w, h);
}
