/** One CPU-heavy asset job. A stopped page must release both the worker
 * and any promise waiting for its reply, even during script startup. */
export async function runAssetWorker<T>(worker: Worker, request: unknown, signal: AbortSignal): Promise<T> {
	let cancel: () => void;
	const job = new Promise<T>((resolve, reject) => {
		cancel = () => reject(signal.reason);
		signal.throwIfAborted();
		signal.addEventListener('abort', cancel, { once: true });
		worker.onerror = (event) => {
			event.preventDefault();
			reject(new Error(event.message || 'Asset worker unavailable'));
		};
		worker.onmessageerror = () => reject(new Error('Unreadable asset reply'));
		worker.onmessage = ({ data }: MessageEvent<{ value: T } | { error: string }>) => {
			if ('error' in data) reject(new Error(data.error));
			else resolve(data.value);
		};
		// Keep the input available for the local fallback. The much larger
		// result returns by transfer and belongs to the page.
		worker.postMessage(request);
	});
	try {
		return await job;
	} finally {
		signal.removeEventListener('abort', cancel!);
		worker.terminate();
	}
}
