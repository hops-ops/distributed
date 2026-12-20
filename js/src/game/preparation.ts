/** One worker lane. The game supplies its worker transport and job protocol. */
export interface PreparationWorker<Job, Result> {
	run(job: Job, signal: AbortSignal): Promise<Result>;
	dispose(): void;
}

export interface PreparationPoolOptions<Job, Result> {
	size: number;
	createWorker: () => PreparationWorker<Job, Result>;
	/** Maximum queued, running and ready preparations for a single target. */
	maxPrepared?: number;
	maxSpeculativeRunning?: number;
	/** Leave this many idle workers available to foreground jobs. */
	reserveWorkers?: number;
	/** Keep live jobs queued after a worker fails, until `retry()` replaces it. */
	retryFailedJobs?: boolean;
}

export interface PreparationJob<Job> {
	/** Include every input affecting the deterministic output in the key. */
	key: string;
	job: Job;
	priority?: () => number;
}

export interface PreparationRequest {
	/** Omit the key for mutable or otherwise non-deduplicable jobs. */
	key?: string;
	/** Lower values run first. Re-evaluated at dispatch time. */
	priority?: () => number;
	cancelled?: () => boolean;
}

export interface PreparationStats {
	targets: number;
	predicted: number;
	completed: number;
	claims: number;
	memoryHits: number;
	promotions: number;
	cancelled: number;
	target?: string;
	retained: number;
	ready: number;
}

export class PreparationCancelledError extends Error {
	constructor() {
		super('Preparation job cancelled');
		this.name = 'PreparationCancelledError';
	}
}

type Waiter<Result> = {
	priority: () => number;
	cancelled: () => boolean;
	resolve: (result: Result) => void;
	reject: (error: unknown) => void;
};

type Entry<Job, Result> = {
	job: Job;
	key?: string;
	priority: () => number;
	waiters: Waiter<Result>[];
	speculative: boolean;
	state: 'queued' | 'running' | 'ready' | 'discarded';
	result?: Result;
	controller?: AbortController;
};

type Lane<Job, Result> = {
	worker: PreparationWorker<Job, Result>;
	entry?: Entry<Job, Result>;
};

const zeroPriority = () => 0;
const neverCancelled = () => false;

/** Own a bounded set of warm jobs and dispatch foreground work ahead of prefetch. */
export class PreparationPool<Job, Result> {
	readonly #options: PreparationPoolOptions<Job, Result>;
	readonly #maxPrepared: number;
	readonly #maxSpeculativeRunning: number;
	readonly #reserveWorkers: number;
	readonly #lanes = new Set<Lane<Job, Result>>();
	readonly #queue: Entry<Job, Result>[] = [];
	readonly #keyed = new Map<string, Entry<Job, Result>>();
	readonly #prepared = new Map<string, Entry<Job, Result>>();
	readonly #counts = { targets: 0, predicted: 0, completed: 0, claims: 0, memoryHits: 0, promotions: 0, cancelled: 0 };
	#target?: string;
	#lost = 0;
	#disposed = false;

	constructor(options: PreparationPoolOptions<Job, Result>) {
		this.#options = options;
		this.#maxPrepared = options.maxPrepared ?? 9;
		this.#maxSpeculativeRunning = options.maxSpeculativeRunning ?? 1;
		this.#reserveWorkers = options.reserveWorkers ?? 1;
		for (const limit of [options.size, this.#maxPrepared, this.#maxSpeculativeRunning, this.#reserveWorkers]) {
			if (!Number.isSafeInteger(limit) || limit < 0) throw new RangeError('Invalid preparation pool limit');
		}
		if (!options.size) throw new RangeError('Preparation pool needs at least one worker');
		for (let i = 0; i < options.size; i++) this.#spawn();
	}

	get unavailable(): boolean { return this.#lost > 0; }

	get backlog(): number {
		return this.#queue.filter(entry => !entry.speculative).length + [...this.#lanes].filter(lane =>
			lane.entry && !lane.entry.speculative && lane.entry.state !== 'discarded').length;
	}

	get stats(): PreparationStats {
		return {
			...this.#counts, target: this.#target, retained: this.#prepared.size,
			ready: [...this.#prepared.values()].filter(entry => entry.state === 'ready').length
		};
	}

	#spawn(): void {
		try { this.#lanes.add({ worker: this.#options.createWorker() }); }
		catch { this.#lost++; }
	}

	/** Explicitly replace failed worker lanes. */
	retry(): void {
		if (this.#disposed) return;
		const count = this.#lost;
		this.#lost = 0;
		for (let i = 0; i < count; i++) this.#spawn();
		this.#pump();
	}

	/** Replace the speculative target. Repeated calls for the same target are idempotent. */
	prepare(target: string, jobs: readonly PreparationJob<Job>[]): void {
		if (this.#disposed || target === this.#target) return;
		this.clearPreparation();
		this.#target = target;
		this.#counts.targets++;
		for (const { key, job, priority = zeroPriority } of jobs) {
			if (this.#prepared.size >= this.#maxPrepared) break;
			if (this.#keyed.has(key)) continue;
			const entry: Entry<Job, Result> = { key, job, priority, waiters: [], speculative: true, state: 'queued' };
			this.#keyed.set(key, entry);
			this.#prepared.set(key, entry);
			this.#queue.push(entry);
			this.#counts.predicted++;
		}
		this.#pump();
	}

	/** Cancel unclaimed work, even if a worker has already begun the computation. */
	clearPreparation(): void {
		this.#counts.cancelled += this.#prepared.size;
		for (const entry of this.#prepared.values()) this.#discard(entry);
		this.#target = undefined;
	}

	/** Consume a ready speculative result without waiting for a promise or another frame. */
	takePrepared(key: string): Result | undefined {
		const entry = this.#prepared.get(key);
		if (entry?.state !== 'ready') return;
		this.#counts.claims++;
		this.#counts.memoryHits++;
		this.#forget(entry);
		return entry.result;
	}

	/**
	 * Share an exact-key job in flight, or claim its prepared result. Treat
	 * shared results as immutable. Omit the key for exclusive ownership.
	 * Cancellation
	 * rejects the individual caller with PreparationCancelledError. Predicates
	 * are checked on submission, dispatch and completion rather than polled.
	 */
	run(job: Job, { key, priority = zeroPriority, cancelled = neverCancelled }: PreparationRequest = {}): Promise<Result> {
		try {
			if (this.#disposed || cancelled()) return Promise.reject(new PreparationCancelledError());
		} catch (error) { return Promise.reject(error); }
		const existing = key === undefined ? undefined : this.#keyed.get(key);
		if (existing?.speculative) {
			if (existing.state === 'ready') return Promise.resolve(this.takePrepared(existing.key!) as Result);
			this.#prepared.delete(existing.key!);
			this.#counts.claims++;
			this.#counts.promotions++;
			existing.speculative = false;
		}
		const entry = existing ?? { key, job, priority, waiters: [], speculative: false, state: 'queued' };
		if (!existing) {
			if (key !== undefined) this.#keyed.set(key, entry);
			this.#queue.push(entry);
		}
		const result = new Promise<Result>((resolve, reject) => entry.waiters.push({ priority, cancelled, resolve, reject }));
		this.#pump();
		return result;
	}

	#forget(entry: Entry<Job, Result>): void {
		if (entry.key === undefined) return;
		if (this.#keyed.get(entry.key) === entry) this.#keyed.delete(entry.key);
		if (this.#prepared.get(entry.key) === entry) this.#prepared.delete(entry.key);
	}

	#discard(entry: Entry<Job, Result>): void {
		this.#forget(entry);
		const index = this.#queue.indexOf(entry);
		if (index >= 0) this.#queue.splice(index, 1);
		entry.state = 'discarded';
		entry.controller?.abort(new PreparationCancelledError());
		for (const waiter of entry.waiters) waiter.reject(new PreparationCancelledError());
		entry.waiters = [];
	}

	#prune(entry: Entry<Job, Result>): void {
		if (entry.speculative || entry.state === 'discarded') return;
		// Keep the common one-waiter path allocation free.
		for (let i = entry.waiters.length - 1; i >= 0; i--) {
			const waiter = entry.waiters[i];
			try {
				if (!waiter.cancelled()) continue;
				waiter.reject(new PreparationCancelledError());
			} catch (error) { waiter.reject(error); }
			entry.waiters.splice(i, 1);
		}
		if (!entry.waiters.length) this.#discard(entry);
	}

	#priority(entry: Entry<Job, Result>): number {
		if (entry.speculative) {
			try { return entry.priority(); }
			catch { this.#discard(entry); return Infinity; }
		}
		let best = Infinity;
		this.#prune(entry);
		for (let i = entry.waiters.length - 1; i >= 0; i--) {
			const waiter = entry.waiters[i];
			try {
				const priority = waiter.priority();
				if (priority < best) best = priority;
			} catch (error) {
				waiter.reject(error);
				entry.waiters.splice(i, 1);
				if (!entry.waiters.length) this.#discard(entry);
			}
		}
		return best;
	}

	#pump(): void {
		if (this.#disposed) return;
		// A travel burst can enqueue hundreds of tiles while every lane
		// is busy. Only rescore the queue when a lane can actually dispatch.
		for (const lane of this.#lanes) if (lane.entry) this.#prune(lane.entry);
		if (!this.#lanes.size && !this.#options.retryFailedJobs) {
			for (const entry of [...this.#queue]) {
				for (const waiter of entry.waiters) waiter.reject(Error('No preparation workers available'));
				entry.waiters = [];
				this.#discard(entry);
			}
			return;
		}
		const idle = [...this.#lanes].filter(lane => !lane.entry);
		let speculating = [...this.#lanes].filter(lane => lane.entry?.speculative).length;
		while (idle.length && this.#queue.length) {
			const spare = idle.length > this.#reserveWorkers && speculating < this.#maxSpeculativeRunning;
			let best: Entry<Job, Result> | undefined;
			let bestPriority = Infinity;
			for (const entry of [...this.#queue]) {
				if (entry.speculative && (!spare || best && !best.speculative)) continue;
				const priority = this.#priority(entry);
				if (priority < Infinity && (priority < bestPriority || best?.speculative && !entry.speculative)) {
					best = entry;
					bestPriority = priority;
				}
			}
			if (!best) return;
			this.#queue.splice(this.#queue.indexOf(best), 1);
			if (best.speculative) speculating++;
			this.#dispatch(idle.pop()!, best);
		}
	}

	#dispatch(lane: Lane<Job, Result>, entry: Entry<Job, Result>): void {
		lane.entry = entry;
		entry.state = 'running';
		const controller = new AbortController();
		entry.controller = controller;
		let result: Promise<Result>;
		try { result = lane.worker.run(entry.job, controller.signal); }
		catch (error) { result = Promise.reject(error); }
		void result.then(value => this.#finished(lane, entry, value), error => this.#failed(lane, entry, error));
	}

	#finished(lane: Lane<Job, Result>, entry: Entry<Job, Result>, result: Result): void {
		if (this.#disposed) return;
		this.#prune(entry);
		lane.entry = undefined;
		entry.controller = undefined;
		if (entry.state !== 'discarded') {
			if (entry.speculative) {
				entry.state = 'ready';
				entry.result = result;
				this.#counts.completed++;
			} else {
				this.#forget(entry);
				for (const waiter of entry.waiters) waiter.resolve(result);
			}
		}
		this.#pump();
	}

	#failed(lane: Lane<Job, Result>, entry: Entry<Job, Result>, error: unknown): void {
		if (this.#disposed) return;
		this.#prune(entry);
		lane.entry = undefined;
		entry.controller = undefined;
		// A worker may reject an aborted job and remain usable.
		if (entry.state === 'discarded' && (error instanceof PreparationCancelledError ||
			(error instanceof Error && error.name === 'AbortError'))) {
			this.#pump();
			return;
		}
		this.#lanes.delete(lane);
		this.#lost++;
		try { lane.worker.dispose(); } catch { /* Failed lane is already retired. */ }
		if (entry.state !== 'discarded') {
			if (this.#options.retryFailedJobs) {
				entry.state = 'queued';
				this.#queue.push(entry);
			} else {
				this.#forget(entry);
				for (const waiter of entry.waiters) waiter.reject(error);
			}
		}
		this.#pump();
	}

	dispose(): void {
		if (this.#disposed) return;
		this.#disposed = true;
		this.clearPreparation();
		for (const entry of [...this.#queue]) this.#discard(entry);
		for (const lane of this.#lanes) {
			if (lane.entry) this.#discard(lane.entry);
			try { lane.worker.dispose(); } catch { /* Discard the remaining lanes too. */ }
		}
		this.#lanes.clear();
	}
}

export {
	PersistentPureCache, contentHash, openPureCacheStore, pureCacheKey, pureCacheSlot,
	type PersistentPureCacheOptions, type PureCacheStats, type PureCacheRecord, type PureCacheStore
} from './pure-cache.js';
export { preparationWorker } from './preparation-worker.js';
