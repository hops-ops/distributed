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
	get(): { data?: unknown; complete?: boolean; live?: string; errors?: readonly { message: string }[] };
	subscribe(listener: (snapshot: unknown) => void): () => void;
	refresh?(): Promise<void>;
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

function snapshotEvent(snapshot: unknown): UiLiveEvent | undefined {
	const value = snapshot as { data?: unknown; complete?: boolean; live?: string };
	if (value.live === 'reconnecting') {
		return { type: 'connection', connection: 'reconnecting' };
	}
	if (value.complete === false) return undefined;
	return {
		type: 'snapshot',
		payload: value.data
	};
}

/**
 * Bind a Distributed replica, generated commands and session source to the
 * UI client contract. Live `reset` / gap frames should be forwarded by the
 * host as `history_gap` events on the matching channel.
 */
export function createReplicaUiClient(options: ReplicaUiAdapterOptions): UiClient {
	const listeners = new Map<string, Set<(event: UiLiveEvent) => void>>();
	const latest = new Map<string, UiLiveEvent>();
	const watchStops = new Map<string, () => void>();

	const emit = (channel: string, event: UiLiveEvent): void => {
		latest.set(channel, event);
		const set = listeners.get(channel);
		if (set === undefined) return;
		for (const listener of [...set]) listener(event);
	};

	const ensureWatch = (channel: string): void => {
		if (watchStops.has(channel)) return;
		const watch = options.channels?.[channel];
		if (watch === undefined) return;
		const stop = watch.subscribe((snapshot) => {
			const event = snapshotEvent(snapshot);
			if (event === undefined) return;
			if (event.type === 'snapshot' && latest.get(channel)?.type === 'connection') {
				emit(channel, { type: 'connection', connection: 'online' });
			}
			emit(channel, event);
		});
		watchStops.set(channel, stop);
		const current = snapshotEvent(watch.get());
		if (current !== undefined) latest.set(channel, current);
	};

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
		read: (channel) => latest.get(channel)?.payload,
		subscribeLive: (channel, listener) => {
			ensureWatch(channel);
			let set = listeners.get(channel);
			if (set === undefined) {
				set = new Set();
				listeners.set(channel, set);
			}
			set.add(listener);
			const current = latest.get(channel);
			if (current !== undefined) listener(current);
			return () => {
				set!.delete(listener);
				if (set!.size > 0) return;
				watchStops.get(channel)?.();
				watchStops.delete(channel);
			};
		},
		refresh: async (channel) => {
			const watch = options.channels?.[channel];
			if (watch?.refresh !== undefined) await watch.refresh();
			else if (watch?.refetch !== undefined) await watch.refetch();
			const current = watch === undefined ? undefined : snapshotEvent(watch.get());
			if (current !== undefined) emit(channel, current);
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
