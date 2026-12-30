import type { RenderFrame } from './render-recording.ts';
import type { ReplayStats, Setup } from './replay-output.ts';
import type { WorkerModule } from './asset-worker.ts';

export type RenderJob =
	| ({ type: 'init'; canvas: OffscreenCanvas } & WorkerModule)
	| { type: 'open'; setup: Setup; generation: number }
	| { type: 'draw'; frame: RenderFrame; wardrobe: boolean }
	| { type: 'stats'; settle: boolean }
	| { type: 'pixels' }
	| { type: 'close' };

type Result = undefined | boolean | ReplayStats | Uint8Array;
type Reply = { id?: number; generation?: number; value?: Result; error?: string };

/** One worker owns the transferred canvas, device and reusable wardrobe.
 * Only send the next validated pose when the preceding draw has returned. */
export function replayBridge(signal: AbortSignal, fail: (error: unknown) => void) {
	const worker = new Worker(new URL('./replay-worker.ts', import.meta.url), { type: 'module' });
	let serial = 0, generation = 0;
	const jobs = new Map<number, { resolve(value: Result): void; reject(error: unknown): void }>();
	let dead = false;
	function stop(reason: unknown) {
		dead = true;
		worker.terminate();
		for (const job of jobs.values()) job.reject(reason);
		jobs.clear();
	}
	signal.addEventListener('abort', () => stop(signal.reason), { once: true });
	function fatal(error: Error) {
		if (dead) return;
		const idle = !jobs.size;
		stop(error);
		if (idle) fail(error);
	}
	worker.onerror = event => {
		event.preventDefault();
		fatal(new Error(event.message || 'Replay worker unavailable'));
	};
	worker.onmessageerror = () => fatal(new Error('Unreadable replay worker response'));
	worker.onmessage = ({ data }: MessageEvent<Reply>) => {
		if (dead) return;
		if (data.id === undefined) {
			if (data.generation === generation) fail(data.error);
			return;
		}
		const job = jobs.get(data.id);
		jobs.delete(data.id);
		if (data.error !== undefined) job?.reject(data.error);
		else job?.resolve(data.value);
	};
	function request<T extends Result = undefined>(job: RenderJob, transfer: Transferable[] = []) {
		return new Promise<Result>((resolve, reject) => {
			if (dead) throw new Error('Replay worker stopped');
			const id = ++serial;
			worker.postMessage({ id, job }, transfer);
			jobs.set(id, { resolve, reject });
		}) as Promise<T>;
	}
	return {
		init: (canvas: OffscreenCanvas, module: WorkerModule) => request({ type: 'init', canvas, ...module }, [canvas]),
		open: (setup: Setup) => request({ type: 'open', setup, generation: ++generation }),
		draw: (frame: RenderFrame, wardrobe: boolean) => request<boolean>({ type: 'draw', frame, wardrobe }),
		stats: (settle: boolean) => request<ReplayStats>({ type: 'stats', settle }),
		readback: () => request<Uint8Array>({ type: 'pixels' }),
		close: () => { generation++; if (!dead) void request({ type: 'close' }).catch(() => {}); },
		get stopped() { return dead; },
		stop
	};
}
