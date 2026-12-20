<script lang="ts">
	import type { Snippet } from 'svelte';
	import type { CommerceSubscription } from './types.js';

	let {
		subscription,
		pending = false,
		error = null,
		status
	}: {
		subscription: CommerceSubscription | null;
		pending?: boolean;
		error?: string | null;
		status?: Snippet<[CommerceSubscription | null]>;
	} = $props();
</script>

<article class="commerce-subscription-card" data-pending={pending}>
	{#if status}
		{@render status(subscription)}
	{:else if subscription}
		<h2>{subscription.plan}</h2>
		<p class="commerce-muted">{subscription.status}</p>
		{#if subscription.cancel_at_period_end}
			<p>Cancels at period end.</p>
		{/if}
	{:else}
		<p class="commerce-muted">No subscription.</p>
	{/if}
	{#if pending}
		<p class="commerce-muted">Updating…</p>
	{/if}
	{#if error}
		<p class="commerce-error">{error}</p>
	{/if}
</article>
