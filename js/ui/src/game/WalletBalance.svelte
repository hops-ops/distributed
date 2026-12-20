<script lang="ts">
	import { onDestroy } from 'svelte';

	import { bindDomainStore } from '../runtime/bind.js';
	import { resolveUiClient } from '../runtime/context.js';
	import type { WalletState } from '../runtime/models.js';
	import { createOptimisticRuneStore } from '../runtime/rune-store.js';
	import type { UiClient } from '../runtime/types.js';

	let {
		client,
		state: initial
	}: {
		client?: UiClient;
		state?: WalletState;
	} = $props();

	const resolved = resolveUiClient(client);
	const live = createOptimisticRuneStore(
		bindDomainStore(resolved, 'wallet', initial ?? { currency: 'gold', balance: 0, pending: 0 })
	);
	onDestroy(() => live.destroy());
</script>

<p class="dui dui-card" aria-label="Wallet balance">
	<strong>{live.value.balance}</strong>
	<span class="dui-muted">{live.value.currency}</span>
	{#if live.value.pending > 0}<span class="dui-muted">({live.value.pending} pending)</span>{/if}
</p>
