<script lang="ts">
	import MemberCard from './MemberCard.svelte';
	import { useDomainStore } from '../runtime/bind.js';
	import type { SocialState } from '../runtime/models.js';
	import type { UiClient } from '../runtime/types.js';

	let {
		client,
		state: initial
	}: {
		client?: UiClient;
		state?: SocialState;
	} = $props();

	const { live } = useDomainStore<SocialState>(
		() => client,
		'social',
		resolved => initial ?? { selfId: resolved.session().userId, members: [] }
	);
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
