<script lang="ts">
	import type { Snippet } from 'svelte';
	import type { CommercePlan } from './types.js';

	let {
		plans,
		selectedId = null,
		pending = false,
		onSelect,
		item,
		empty
	}: {
		plans: readonly CommercePlan[];
		selectedId?: string | null;
		pending?: boolean;
		onSelect: (planId: string) => void;
		item?: Snippet<[CommercePlan]>;
		empty?: Snippet;
	} = $props();
</script>

<section class="commerce-plan-selector" data-pending={pending}>
	{#if plans.length === 0}
		{#if empty}
			{@render empty()}
		{:else}
			<p class="commerce-muted">No plans available.</p>
		{/if}
	{:else}
		<ul>
			{#each plans as plan (plan.plan_id)}
				<li>
					{#if item}
						{@render item(plan)}
					{:else}
						<button
							type="button"
							disabled={pending || !plan.active}
							aria-pressed={selectedId === plan.plan_id}
							onclick={() => onSelect(plan.plan_id)}
						>
							{plan.name}
						</button>
					{/if}
				</li>
			{/each}
		</ul>
	{/if}
</section>
