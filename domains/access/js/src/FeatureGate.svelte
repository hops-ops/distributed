<script lang="ts">
	import type { Snippet } from 'svelte';

	let {
		enabled,
		feature,
		features,
		children,
		fallback
	}: {
		enabled?: boolean;
		feature?: string;
		features?: Readonly<Record<string, boolean>>;
		children?: Snippet;
		fallback?: Snippet;
	} = $props();

	const on = $derived(
		enabled ??
			(feature !== undefined &&
			features !== undefined &&
			Object.hasOwn(features, feature) &&
			features[feature] === true)
	);
</script>

{#if on}
	{#if children}{@render children()}{/if}
{:else if fallback}
	{@render fallback()}
{:else}
	<p class="dui dui-muted" role="status">This feature is not available.</p>
{/if}
