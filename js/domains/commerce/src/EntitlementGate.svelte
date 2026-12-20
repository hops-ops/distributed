<script lang="ts">
	import type { Snippet } from 'svelte';

	let {
		entitlements,
		requires,
		children,
		fallback
	}: {
		entitlements: readonly string[];
		requires: string;
		children?: Snippet;
		fallback?: Snippet;
	} = $props();

	const allowed = $derived(entitlements.includes(requires));
</script>

<div class="commerce-entitlement-gate" data-entitlement={requires} data-allowed={allowed}>
	{#if allowed}
		{#if children}
			{@render children()}
		{/if}
	{:else if fallback}
		{@render fallback()}
	{:else}
		<p class="commerce-muted">This feature requires {requires}.</p>
	{/if}
</div>
