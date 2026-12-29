import type { ConceptJob, ConceptReply } from './concept.ts';
import { checkConceptImage, checkConceptSize } from './concept-image.ts';
import { rendererScript, rendererWasm, type RendererBindings } from './renderer-assets.ts';

type BakedConcept = {
	metadata(): string;
	takePack(): Uint8Array;
	free(): void;
};

type ConceptGlue = RendererBindings & {
	synthesizeConcept(width: number, height: number, rgb: Uint8Array, material: string, side: number): BakedConcept;
	synthesizeRegion(width: number, height: number, rgb: Uint8Array): BakedConcept;
	exportConceptGlb(metadata: string, side: number, packed: Uint8Array): Uint8Array;
};

async function decode(file: File) {
	await checkConceptImage(file);
	const bitmap = await createImageBitmap(file);
	try {
		checkConceptSize(bitmap.width, bitmap.height);
		const scale = Math.min(1, 512 / Math.max(bitmap.width, bitmap.height));
		const width = Math.max(1, Math.round(bitmap.width * scale));
		const height = Math.max(1, Math.round(bitmap.height * scale));
		const canvas = new OffscreenCanvas(width, height);
		const context = canvas.getContext('2d', { willReadFrequently: true });
		if (!context) throw new Error('Unable to decode image pixels.');
		// Treat a transparent concept as a neutral backdrop.
		context.fillStyle = '#e2e3e0';
		context.fillRect(0, 0, width, height);
		context.drawImage(bitmap, 0, 0, width, height);
		const rgba = context.getImageData(0, 0, width, height).data;
		const rgb = new Uint8Array(width * height * 3);
		for (let i = 0, j = 0; i < rgba.length; i += 4, j += 3) {
			rgb[j] = rgba[i];
			rgb[j + 1] = rgba[i + 1];
			rgb[j + 2] = rgba[i + 2];
		}
		return { width, height, rgb };
	} finally {
		bitmap.close();
	}
}

self.onmessage = ({ data: job }: MessageEvent<ConceptJob>) => {
	void (async () => {
		try {
			const image = job.kind === 'generate' || job.kind === 'region' ? await decode(job.file)
				: job.kind === 'rebake' ? job.preview : undefined;
			// The renderer package is a normal public build artifact, exactly
			// as in the WebGPU view. This instance never mounts a renderer.
			const importGlue = new Function('url', 'return import(url)') as (url: string) => Promise<ConceptGlue>;
			const wasm = await importGlue(rendererScript);
			await wasm.default({ module_or_path: rendererWasm });
			if (job.kind === 'export') {
				const { metadata, side, packed } = job.concept;
				const glb = wasm.exportConceptGlb(metadata, side, packed).slice();
				const reply: ConceptReply = { ok: true, kind: 'export', glb };
				self.postMessage(reply, { transfer: [glb.buffer] });
				return;
			}
			if (!image) throw new Error('Missing source image');
			const baked = job.kind === 'region' ? wasm.synthesizeRegion(image.width, image.height, image.rgb)
				: wasm.synthesizeConcept(image.width, image.height, image.rgb, job.material, job.side);
			try {
				const metadata = baked.metadata();
				const packed = baked.takePack().slice();
				const result = { metadata, packed, preview: image };
				const reply: ConceptReply = job.kind === 'region' ? { ok: true, kind: 'region', result }
					: { ok: true, kind: 'generate', result: { ...result, side: job.side } };
				self.postMessage(reply, { transfer: [packed.buffer, image.rgb.buffer] });
			} finally {
				baked.free();
			}
		} catch (error) {
			const reply: ConceptReply = {
				ok: false,
				error: error instanceof Error ? error.message : String(error)
			};
			self.postMessage(reply);
		}
	})();
};
