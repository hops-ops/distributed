/** Shared client-only contracts for Distributed UI bindings. */

export type UiAuthStatus = 'anonymous' | 'authenticated' | 'forbidden' | 'expired';

export type UiSession = Readonly<{
	userId: string | null;
	displayName: string | null;
	role: string | null;
	tenantId: string | null;
	status: UiAuthStatus;
}>;

export type UiConnectionState = 'online' | 'reconnecting' | 'offline';

export type UiLiveKind =
	| 'snapshot'
	| 'delta'
	| 'history_gap'
	| 'reconnect'
	| 'connection'
	| 'heartbeat';

export type UiLiveEvent<TPayload = unknown> = Readonly<{
	type: UiLiveKind;
	/** Idempotency key for duplicate delivery. Snapshots may omit it. */
	eventId?: string;
	revision?: string;
	payload?: TPayload;
	connection?: UiConnectionState;
	reason?: string;
}>;

export type UiCommandRequest<TInput = unknown> = Readonly<{
	commandId: string;
	name: string;
	input: TInput;
}>;

export type UiCommandSuccess<TOutput = unknown> = Readonly<{
	status: 'succeeded';
	commandId: string;
	output?: TOutput;
}>;

export type UiCommandRejection = Readonly<{
	status: 'rejected';
	commandId: string;
	code: string;
	message: string;
}>;

export type UiCommandFailure = Readonly<{
	status: 'failed';
	commandId: string;
	message: string;
}>;

export type UiCommandResult<TOutput = unknown> =
	| UiCommandSuccess<TOutput>
	| UiCommandRejection
	| UiCommandFailure;

export type UiErrorState = Readonly<{
	code: string;
	message: string;
	commandId?: string;
}>;

export type UiUnsubscribe = () => void;

export type UiReadModel<TState> = Readonly<{
	get(): TState;
	subscribe(listener: (state: TState) => void): UiUnsubscribe;
	refresh(): Promise<void>;
}>;

/**
 * Host-supplied client surface. Generated Distributed queries, mutations and
 * the causal replica plug in through adapters; tests and demos can supply an
 * in-memory implementation.
 */
export type UiClient = Readonly<{
	session(): UiSession;
	subscribeSession?(listener: (session: UiSession) => void): UiUnsubscribe;
	connection(): UiConnectionState;
	subscribeConnection?(listener: (state: UiConnectionState) => void): UiUnsubscribe;
	execute<TInput, TOutput = unknown>(
		request: UiCommandRequest<TInput>
	): Promise<UiCommandResult<TOutput>>;
	subscribeLive?(
		channel: string,
		listener: (event: UiLiveEvent) => void
	): UiUnsubscribe;
	refresh?(channel: string): Promise<void>;
	/** Current confirmed read model for a channel, when the host can supply it. */
	read?(channel: string): unknown;
}>;

export type OptimisticPatch<TState> = Readonly<{
	commandId: string;
	apply(state: TState): TState;
}>;
