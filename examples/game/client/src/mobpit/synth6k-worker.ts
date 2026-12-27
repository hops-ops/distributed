import { prepareAtlas } from './synth6k-bake.ts';

self.onmessage = async ({ data }: MessageEvent<{ format: string; allowSoftware: boolean }>) => {
	if (!navigator.gpu) {
		self.postMessage({ error: 'WebGPU unavailable in workers' });
		return;
	}
	try {
		const value = await prepareAtlas(data.format, undefined, data.allowSoftware);
		self.postMessage({ value }, { transfer: [value.packed.buffer] });
	} catch (error) {
		// A preset or GPU failure should keep the procedural material.
		self.postMessage({ value: { reason: String(error) } });
	}
};
