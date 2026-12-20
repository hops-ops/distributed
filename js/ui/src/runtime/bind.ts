import { requireAuthenticated } from './auth.js';
import { OptimisticStore } from './optimistic-store.js';
import type { UiClient } from './types.js';

export function seedChannel<TState>(client: UiClient, channel: string, fallback: TState): TState {
	const value = client.read?.(channel);
	return value === undefined ? fallback : (value as TState);
}

export function bindDomainStore<TState>(
	client: UiClient,
	channel: string,
	initial: TState,
	reduceLive?: (state: TState, event: { type: string; payload?: unknown }) => TState
): OptimisticStore<TState> {
	return new OptimisticStore<TState>({
		initial: seedChannel(client, channel, initial),
		client,
		channel,
		reduceLive:
			reduceLive ??
			((state, event) => {
				if (event.type === 'snapshot' && event.payload !== undefined) {
					return event.payload as TState;
				}
				return state;
			})
	});
}

export function authorize(client: UiClient) {
	return () => requireAuthenticated(client.session());
}
