import { createSubscriber } from 'svelte/reactivity';

import {
	OptimisticStore,
	type OptimisticStoreOptions,
	type OptimisticStoreSnapshot
} from './optimistic-store.js';

/**
 * Svelte 5 runes wrapper around {@link OptimisticStore}. Reads of `snapshot`
 * and `value` subscribe the active effect.
 */
export class OptimisticRuneStore<TState> {
	readonly store: OptimisticStore<TState>;
	#snapshot: OptimisticStoreSnapshot<TState>;
	#subscribe: () => void;
	#updates = new Set<() => void>();
	#stop: () => void;
	#ownsStore: boolean;

	constructor(options: OptimisticStoreOptions<TState> | OptimisticStore<TState>) {
		this.#ownsStore = !(options instanceof OptimisticStore);
		this.store = options instanceof OptimisticStore ? options : new OptimisticStore(options);
		this.#snapshot = this.store.getSnapshot();
		this.#subscribe = createSubscriber((update) => {
			this.#updates.add(update);
			return () => {
				this.#updates.delete(update);
			};
		});
		this.#stop = this.store.subscribe((snapshot) => {
			this.#snapshot = snapshot;
			for (const update of [...this.#updates]) update();
		});
	}

	get snapshot(): OptimisticStoreSnapshot<TState> {
		this.#subscribe();
		return this.#snapshot;
	}

	get value(): TState {
		return this.snapshot.value;
	}

	get pending(): readonly string[] {
		return this.snapshot.pending;
	}

	get error(): OptimisticStoreSnapshot<TState>['error'] {
		return this.snapshot.error;
	}

	get connection(): OptimisticStoreSnapshot<TState>['connection'] {
		return this.snapshot.connection;
	}

	destroy(): void {
		this.#stop();
		if (this.#ownsStore) this.store.destroy();
	}
}

export function createOptimisticRuneStore<TState>(
	options: OptimisticStoreOptions<TState> | OptimisticStore<TState>
): OptimisticRuneStore<TState> {
	return new OptimisticRuneStore(options);
}
