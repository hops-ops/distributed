import { createUiCommandId } from './ids.js';
import type {
	OptimisticPatch,
	UiClient,
	UiCommandRequest,
	UiCommandResult,
	UiConnectionState,
	UiErrorState,
	UiLiveEvent,
	UiUnsubscribe
} from './types.js';

export type OptimisticStoreSnapshot<TState> = Readonly<{
	confirmed: TState;
	value: TState;
	pending: readonly string[];
	error: UiErrorState | undefined;
	connection: UiConnectionState;
	refreshing: boolean;
}>;

export type OptimisticStoreOptions<TState> = Readonly<{
	initial: TState;
	client?: UiClient;
	channel?: string;
	reduceLive?: (state: TState, event: UiLiveEvent) => TState;
	load?: () => Promise<TState>;
}>;

/**
 * Framework-neutral optimistic read-model store.
 *
 * Mutations apply immediately under an idempotent command id, confirm when the
 * command succeeds, and roll back automatically when the command is rejected
 * or fails. Duplicate live events are ignored. `history_gap` and reconnects
 * refresh the confirmed snapshot from the host read model.
 */
export class OptimisticStore<TState> {
	#confirmed: TState;
	#patches: OptimisticPatch<TState>[] = [];
	#seen = new Set<string>();
	#pending = new Set<string>();
	#settled = new Set<string>();
	// Host snapshots supersede pending patches. Local confirmations only
	// invalidate older reads, never another command's successful patch.
	#snapshotGeneration = 0;
	#writeGeneration = 0;
	#mutateGeneration = new Map<string, number>();
	#error: UiErrorState | undefined;
	#connection: UiConnectionState = 'online';
	#refreshing = false;
	#listeners = new Set<(snapshot: OptimisticStoreSnapshot<TState>) => void>();
	#client: UiClient | undefined;
	#channel: string | undefined;
	#reduceLive: ((state: TState, event: UiLiveEvent) => TState) | undefined;
	#load: (() => Promise<TState>) | undefined;
	#stopLive: UiUnsubscribe | undefined;
	#stopConnection: UiUnsubscribe | undefined;
	#refreshGeneration = 0;

	constructor(options: OptimisticStoreOptions<TState>) {
		this.#confirmed = options.initial;
		this.#client = options.client;
		this.#channel = options.channel;
		this.#reduceLive = options.reduceLive;
		this.#load = options.load;
		if (options.client !== undefined) this.#connection = options.client.connection();
		this.#bindLive();
	}

	getSnapshot(): OptimisticStoreSnapshot<TState> {
		return {
			confirmed: this.#confirmed,
			value: this.#project(),
			pending: [...this.#pending],
			error: this.#error,
			connection: this.#connection,
			refreshing: this.#refreshing
		};
	}

	subscribe(listener: (snapshot: OptimisticStoreSnapshot<TState>) => void): UiUnsubscribe {
		this.#listeners.add(listener);
		listener(this.getSnapshot());
		return () => {
			this.#listeners.delete(listener);
		};
	}

	replaceConfirmed(next: TState): void {
		this.#confirmed = next;
		this.#snapshotGeneration += 1;
		this.#writeGeneration += 1;
		this.#emit();
	}

	applyOptimistic(patch: OptimisticPatch<TState>): void {
		if (this.#pending.has(patch.commandId) || this.#settled.has(patch.commandId)) return;
		this.#patches = [...this.#patches, patch];
		this.#pending.add(patch.commandId);
		this.#mutateGeneration.set(patch.commandId, this.#snapshotGeneration);
		this.#error = undefined;
		this.#emit();
	}

	confirm(commandId: string, next?: TState): void {
		const patch = this.#patches.find((entry) => entry.commandId === commandId);
		const started = this.#mutateGeneration.get(commandId);
		this.#patches = this.#patches.filter((entry) => entry.commandId !== commandId);
		this.#pending.delete(commandId);
		this.#settled.add(commandId);
		this.#mutateGeneration.delete(commandId);
		if (next !== undefined) {
			this.#confirmed = next;
			this.#snapshotGeneration += 1;
			this.#writeGeneration += 1;
		} else if (patch !== undefined && started === this.#snapshotGeneration) {
			this.#confirmed = patch.apply(this.#confirmed);
			this.#writeGeneration += 1;
		}
		this.#emit();
	}

	rollback(commandId: string, error?: UiErrorState): void {
		this.#patches = this.#patches.filter((patch) => patch.commandId !== commandId);
		this.#pending.delete(commandId);
		this.#settled.add(commandId);
		this.#mutateGeneration.delete(commandId);
		if (error !== undefined) this.#error = error;
		this.#emit();
	}

	ingest(event: UiLiveEvent): void {
		if (event.eventId !== undefined) {
			if (this.#seen.has(event.eventId)) return;
			this.#seen.add(event.eventId);
		}
		if (event.type === 'connection' && event.connection !== undefined) {
			this.#connection = event.connection;
			this.#emit();
			return;
		}
		if (event.type === 'history_gap' || event.type === 'reconnect') {
			void this.refresh(event.reason ?? event.type);
			return;
		}
		if (event.type === 'heartbeat') return;
		if (this.#reduceLive !== undefined) {
			this.#confirmed = this.#reduceLive(this.#confirmed, event);
			this.#snapshotGeneration += 1;
			this.#writeGeneration += 1;
			this.#emit();
		}
	}

	async refresh(reason = 'manual'): Promise<void> {
		const generation = ++this.#refreshGeneration;
		this.#refreshing = true;
		this.#emit();
		try {
			const started = this.#writeGeneration;
			let next: TState | undefined;
			if (this.#load !== undefined) {
				next = await this.#load();
			} else if (this.#client?.refresh !== undefined && this.#channel !== undefined) {
				await this.#client.refresh(this.#channel);
				if (generation !== this.#refreshGeneration) return;
				if (started === this.#writeGeneration && !this.#client.subscribeLive) {
					next = this.#client.read?.(this.#channel) as TState | undefined;
				}
			}
			if (generation !== this.#refreshGeneration) return;
			if (started === this.#writeGeneration && next !== undefined) {
				this.#confirmed = next;
				this.#snapshotGeneration += 1;
				this.#writeGeneration += 1;
			}
			if (reason === 'history_gap') this.#seen.clear();
			this.#error = undefined;
		} catch (cause) {
			if (generation !== this.#refreshGeneration) return;
			this.#error = {
				code: 'REFRESH_FAILED',
				message: cause instanceof Error ? cause.message : 'Read model refresh failed'
			};
		} finally {
			if (generation === this.#refreshGeneration) {
				this.#refreshing = false;
				this.#emit();
			}
		}
	}

	async mutate<TInput, TOutput = unknown>(
		name: string,
		input: TInput,
		apply: (state: TState, commandId: string) => TState,
		options?: Readonly<{ commandId?: string; authorize?: () => UiErrorState | undefined }>
	): Promise<UiCommandResult<TOutput>> {
		const commandId = options?.commandId ?? createUiCommandId();
		const denied = options?.authorize?.();
		if (denied !== undefined) {
			this.#error = { ...denied, commandId };
			this.#emit();
			return {
				status: 'rejected',
				commandId,
				code: denied.code,
				message: denied.message
			};
		}
		if (this.#client === undefined) {
			const error = {
				code: 'CLIENT_MISSING',
				message: 'A Distributed UI client binding is required to mutate',
				commandId
			};
			this.#error = error;
			this.#emit();
			return { status: 'failed', commandId, message: error.message };
		}

		this.applyOptimistic({
			commandId,
			apply: (state) => apply(state, commandId)
		});

		const request: UiCommandRequest<TInput> = { commandId, name, input };
		let result: UiCommandResult<TOutput>;
		try {
			result = await this.#client.execute<TInput, TOutput>(request);
		} catch (cause) {
			result = {
				status: 'failed',
				commandId,
				message: cause instanceof Error ? cause.message : 'Command transport failed'
			};
		}

		if (result.commandId !== commandId) {
			result = { ...result, commandId };
		}

		if (result.status === 'succeeded') {
			this.confirm(commandId);
			return result;
		}

		this.rollback(commandId, {
			code: result.status === 'rejected' ? result.code : 'COMMAND_FAILED',
			message: result.message,
			commandId
		});
		return result;
	}

	destroy(): void {
		this.#stopLive?.();
		this.#stopConnection?.();
		this.#listeners.clear();
	}

	#project(): TState {
		return this.#patches.reduce((state, patch) => patch.apply(state), this.#confirmed);
	}

	#emit(): void {
		const snapshot = this.getSnapshot();
		for (const listener of [...this.#listeners]) listener(snapshot);
	}

	#bindLive(): void {
		if (this.#client === undefined) return;
		if (this.#client.subscribeConnection !== undefined) {
			this.#stopConnection = this.#client.subscribeConnection((state) => {
				const previous = this.#connection;
				this.#connection = state;
				this.#emit();
				if (previous === 'reconnecting' && state === 'online') {
					void this.refresh('reconnect');
				}
			});
		}
		if (this.#client.subscribeLive !== undefined && this.#channel !== undefined) {
			this.#stopLive = this.#client.subscribeLive(this.#channel, (event) => {
				this.ingest(event);
			});
		}
	}
}

export function createOptimisticStore<TState>(
	options: OptimisticStoreOptions<TState>
): OptimisticStore<TState> {
	return new OptimisticStore(options);
}
