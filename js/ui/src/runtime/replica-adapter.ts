import type { UiClient, UiCommandRequest, UiCommandResult, UiConnectionState, UiLiveEvent, UiSession } from './types.js';

/**
 * Minimal replica surface the UI adapter needs. Hosts pass the Distributed
 * causal replica (`createDistributedReplica` / SvelteKit client.replica).
 */
export type ReplicaLike = Readonly<{
	liveConnection: 'online' | 'reconnecting';
	subscribeLiveConnection(listener: (connection: 'online' | 'reconnecting') => void): () => void;
	read?(artifact: unknown, variables: unknown): { data?: unknown; complete?: boolean };
}>;

export type ReplicaWatchLike = Readonly<{
	get(): { data?: unknown; live?: string; errors?: readonly { message: string }[] };
	subscribe(listener: (snapshot: unknown) => void): () => void;
	refetch?(): Promise<void>;
	destroy?(): void;
}>;

export type CommandRuntimeLike = Readonly<{
	commands: unknown;
}>;

export type ReplicaUiAdapterOptions = Readonly<{
	session: () => UiSession;
	subscribeSession?: (listener: (session: UiSession) => void) => () => void;
	replica?: ReplicaLike;
	execute: <TInput, TOutput>(request: UiCommandRequest<TInput>) => Promise<UiCommandResult<TOutput>>;
	channels?: Readonly<Record<string, ReplicaWatchLike>>;
}>;

function connectionOf(replica: ReplicaLike | undefined): UiConnectionState {
	if (replica === undefined) return 'online';
	return replica.liveConnection === 'reconnecting' ? 'reconnecting' : 'online';
}

/**
 * Bind a Distributed replica, generated commands and session source to the
 * UI client contract. Live `reset` / gap frames should be forwarded by the
 * host as `history_gap` events on the matching channel.
 */
export function createReplicaUiClient(options: ReplicaUiAdapterOptions): UiClient {
	const listeners = new Map<string, Set<(event: UiLiveEvent) => void>>();

	const emit = (channel: string, event: UiLiveEvent): void => {
		const set = listeners.get(channel);
		if (set === undefined) return;
		for (const listener of [...set]) listener(event);
	};

	if (options.channels !== undefined) {
		for (const [channel, watch] of Object.entries(options.channels)) {
			watch.subscribe((snapshot) => {
				const live = (snapshot as { live?: string }).live;
				if (live === 'reconnecting') {
					emit(channel, { type: 'connection', connection: 'reconnecting' });
					return;
				}
				emit(channel, {
					type: 'snapshot',
					payload: (snapshot as { data?: unknown }).data
				});
			});
		}
	}

	return {
		session: options.session,
		subscribeSession: options.subscribeSession,
		connection: () => connectionOf(options.replica),
		subscribeConnection: options.replica
			? (listener) =>
					options.replica!.subscribeLiveConnection((state) => {
						listener(state === 'reconnecting' ? 'reconnecting' : 'online');
					})
			: undefined,
		execute: options.execute,
		subscribeLive: (channel, listener) => {
			let set = listeners.get(channel);
			if (set === undefined) {
				set = new Set();
				listeners.set(channel, set);
			}
			set.add(listener);
			return () => {
				set!.delete(listener);
			};
		},
		refresh: async (channel) => {
			const watch = options.channels?.[channel];
			if (watch?.refetch !== undefined) await watch.refetch();
			emit(channel, { type: 'history_gap', reason: 'refresh' });
		}
	};
}

/** Map a Distributed command rejection onto the UI command result. */
export function commandResultFromUnknown(commandId: string, error: unknown): UiCommandResult {
	const message = error instanceof Error ? error.message : 'Command failed';
	const code =
		typeof error === 'object' && error !== null && 'code' in error && typeof error.code === 'string'
			? error.code
			: 'COMMAND_FAILED';
	if (code.includes('REJECT') || code === 'FORBIDDEN' || code === 'REPLICA_COMMAND_REJECTED') {
		return { status: 'rejected', commandId, code, message };
	}
	return { status: 'failed', commandId, message };
}
