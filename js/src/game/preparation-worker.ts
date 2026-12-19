import type { PreparationWorker } from './preparation.js';

/**
 * Adapt a dedicated Web Worker to a single preparation lane. The worker
 * handles one job at a time. Return undefined for progress, throw for a
 * failed reply. A cancelled job still drains its reply before lane reuse.
 * Inputs are cloned, so a failed job can be retried on another lane.
 */
export function preparationWorker<Job, Result, Reply = Result>(
	worker: Worker,
	receive: (reply: Reply, job: Job | undefined) => Result | undefined
): PreparationWorker<Job, Result> {
	let pending: { job: Job; resolve: (result: Result) => void; reject: (error: unknown) => void } | undefined;
	let closed = false;
	function stop(error: unknown) {
		if (closed) return;
		closed = true;
		worker.onmessage = worker.onerror = worker.onmessageerror = null;
		pending?.reject(error);
		pending = undefined;
		worker.terminate();
	}
	worker.onerror = worker.onmessageerror = () => stop(new Error('Preparation worker failed'));
	worker.onmessage = (event: MessageEvent<Reply>) => {
		try {
			const result = receive(event.data, pending?.job);
			if (result === undefined) return;
			if (!pending) throw new Error('Unexpected worker reply');
			pending.resolve(result);
			pending = undefined;
		} catch (error) {
			stop(error);
		}
	};
	return {
		run(job) {
			if (closed || pending) return Promise.reject(new Error('Preparation worker unavailable'));
			return new Promise((resolve, reject) => {
				pending = { job, resolve, reject };
				try { worker.postMessage(job); } catch (error) { stop(error); }
			});
		},
		dispose() { stop(new Error('Preparation worker disposed')); }
	};
}
