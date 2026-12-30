import { ReplayOutput, type Bindings } from './replay-output.ts';
import type { RenderJob } from './replay-bridge.ts';

let output: ReplayOutput;
const lifetime = new AbortController();
let generation = 0;

async function run(job: RenderJob) {
	switch (job.type) {
		case 'init': {
			if (!navigator.gpu || !job.canvas.getContext('webgpu')) throw new Error('Worker WebGPU unavailable');
			const bindings = await import(/* @vite-ignore */ job.gluePath);
			bindings.initSync({ module: job.module });
			output = new ReplayOutput(job.canvas, bindings as Bindings, lifetime.signal, error => {
				self.postMessage({ error, generation });
			});
			break;
		}
		case 'open':
			generation = job.generation;
			output.close();
			await output.open(job.setup);
			break;
		case 'draw':
			if (!output.canDraw()) return false;
			if (job.wardrobe && !await output.wardrobe()) return false;
			output.draw(job.frame);
			return true;
		case 'stats':
			if (job.settle) await output.settled();
			return output.snapshot();
		case 'pixels':
			return output.readback();
		case 'close':
			output.close();
	}
}

// Seek, mode changes and export may arrive while a frame is being submitted.
// Finish the preceding command before touching its device or Wasm state.
let pending = Promise.resolve();
self.onmessageerror = () => { throw new Error('Unreadable replay worker request'); };
self.onmessage = ({ data }: MessageEvent<{ id: number; job: RenderJob }>) => {
	pending = pending.then(async () => {
		const { id, job } = data;
		try {
			const value = await run(job);
			const transfer = value instanceof Uint8Array ? [value.buffer] : [];
			self.postMessage({ id, value }, { transfer });
		} catch (error) {
			self.postMessage({ id, error: String(error) });
		}
	});
};
