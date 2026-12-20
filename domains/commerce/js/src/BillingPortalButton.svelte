<script lang="ts">
	import type { Snippet } from 'svelte';

	let {
		pending = false,
		onOpen,
		label
	}: {
		pending?: boolean;
		onOpen: () => void;
		label?: Snippet;
	} = $props();
</script>

<div class="commerce-portal-button">
	<button type="button" disabled={pending} onclick={onOpen}>
		{#if label}
			{@render label()}
		{:else}
			Manage billing
		{/if}
	</button>
</div>
