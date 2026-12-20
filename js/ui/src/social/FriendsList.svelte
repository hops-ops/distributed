<script lang="ts">
	import { onDestroy } from 'svelte';

	import MemberCard from './MemberCard.svelte';
	import { bindDomainStore } from '../runtime/bind.js';
	import { resolveUiClient } from '../runtime/context.js';
	import type { SocialState } from '../runtime/models.js';
	import { createOptimisticRuneStore } from '../runtime/rune-store.js';
	import type { UiClient } from '../runtime/types.js';

	let {
		client,
		state: initial
	}: {
		client?: UiClient;
		state?: SocialState;
	} = $props();

	const resolved = resolveUiClient(client);
	const live = createOptimisticRuneStore(
		bindDomainStore(resolved, 'social', initial ?? { selfId: resolved.session().userId, members: [] })
	);
	onDestroy(() => live.destroy());
	const friends = $derived(live.value.members.filter((member) => member.friendship === 'friends'));
</script>

<section class="dui dui-stack" aria-label="Friends">
	{#if friends.length === 0}
		<p class="dui-muted">No friends yet.</p>
	{:else}
		{#each friends as member (member.id)}
			<MemberCard {client} {member} state={live.value} store={live.store} />
		{/each}
	{/if}
</section>
