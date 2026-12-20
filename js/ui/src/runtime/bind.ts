import { requireAuthenticated } from './auth.js';
import { OptimisticStore } from './optimistic-store.js';
import type { UiClient } from './types.js';

export function bindDomainStore<TState>(
	client: UiClient,
	channel: string,
	initial: TState,
	reduceLive?: (state: TState, event: { type: string; payload?: unknown }) => TState
): OptimisticStore<TState> {
	return new OptimisticStore<TState>({
		initial,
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
