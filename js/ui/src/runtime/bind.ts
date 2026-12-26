import { requireAuthenticated } from './auth.js';
import { OptimisticStore, type OptimisticStoreOptions } from './optimistic-store.js';
import type { UiClient } from './types.js';
import { onDestroy, untrack } from 'svelte';
import { resolveUiClient } from './context.js';
import { createOptimisticRuneStore } from './rune-store.js';

export function seedChannel<TState>(client: UiClient, channel: string, fallback: TState): TState {
	const value = client.read?.(channel);
	return value === undefined ? fallback : (value as TState);
}

export function bindDomainStore<TState>(
	client: UiClient,
	channel: string,
	initial: TState,
	reduceLive?: OptimisticStoreOptions<TState>['reduceLive']
): OptimisticStore<TState> {
	return new OptimisticStore(domainOptions(client, channel, initial, reduceLive));
}

/** Mount one channel per component. Props seed the initial snapshot, then the
 * live client supplies updates. Shared stores stay owned by their parent. */
export function useDomainStore<TState>(
	client: () => UiClient | undefined,
	channel: string,
	seed: (client: UiClient) => TState,
	shared?: () => OptimisticStore<TState> | undefined
) {
	const resolved = resolveUiClient(untrack(client));
	const live = untrack(() => createOptimisticRuneStore(
		shared?.() ?? domainOptions(resolved, channel, seed(resolved))
	));
	onDestroy(() => live.destroy());
	return { resolved, live };
}

function domainOptions<TState>(
	client: UiClient,
	channel: string,
	initial: TState,
	reduceLive?: OptimisticStoreOptions<TState>['reduceLive']
): OptimisticStoreOptions<TState> {
	return {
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
	};
}

export function authorize(client: UiClient) {
	return () => requireAuthenticated(client.session());
}
