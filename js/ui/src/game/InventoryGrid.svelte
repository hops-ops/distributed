<script lang="ts">
	import { useDomainStore } from '../runtime/bind.js';
	import type { InventoryState } from '../runtime/models.js';
	import type { UiClient } from '../runtime/types.js';

	let {
		client,
		state: initial
	}: {
		client?: UiClient;
		state?: InventoryState;
	} = $props();

	const { live } = useDomainStore<InventoryState>(
		() => client,
		'inventory',
		() => initial ?? { slots: 8, items: [] }
	);

	const slots = $derived(
		Array.from({ length: live.value.slots }, (_, slot) => live.value.items.find((item) => item.slot === slot))
	);
</script>

<section class="dui dui-card dui-stack" aria-label="Inventory">
	<h2>Inventory</h2>
	<div class="dui-grid">
		{#each slots as item, slot (slot)}
			<div class="dui-slot" aria-label={item ? `${item.name}, ${item.quantity}` : `Empty slot ${slot + 1}`}>
				{#if item}
					<strong>{item.name}</strong>
					<span class="dui-muted">×{item.quantity}</span>
				{/if}
			</div>
		{/each}
	</div>
</section>
