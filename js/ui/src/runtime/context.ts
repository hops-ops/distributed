import { getContext, setContext } from 'svelte';

import type { UiClient } from './types.js';

const UI_CLIENT_CONTEXT = Symbol.for('@hops-ops/distributed-ui/client');

export function provideDistributedUi(client: UiClient): UiClient {
	if (client === null || typeof client !== 'object' || typeof client.execute !== 'function') {
		throw new TypeError('provideDistributedUi requires a Distributed UI client');
	}
	setContext(UI_CLIENT_CONTEXT, client);
	return client;
}

export function useDistributedUi(): UiClient {
	const client = getContext<UiClient | undefined>(UI_CLIENT_CONTEXT);
	if (client === undefined) {
		throw new Error(
			'Distributed UI client is missing from the active Svelte component tree; call provideDistributedUi in a parent layout'
		);
	}
	return client;
}

export function resolveUiClient(client: UiClient | undefined): UiClient {
	return client ?? useDistributedUi();
}
