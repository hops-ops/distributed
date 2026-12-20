<script lang="ts">
	import { useDomainStore } from '../runtime/bind.js';
	import type { WalletState } from '../runtime/models.js';
	import type { UiClient } from '../runtime/types.js';

	let {
		client,
		state: initial
	}: {
		client?: UiClient;
		state?: WalletState;
	} = $props();

	const { live } = useDomainStore<WalletState>(
		() => client,
		'wallet',
		() => initial ?? { currency: 'gold', balance: 0, pending: 0 }
	);
</script>

<p class="dui dui-card" aria-label="Wallet balance">
	<strong>{live.value.balance}</strong>
	<span class="dui-muted">{live.value.currency}</span>
	{#if live.value.pending > 0}<span class="dui-muted">({live.value.pending} pending)</span>{/if}
</p>
