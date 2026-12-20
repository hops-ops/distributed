<script lang="ts">
	import BlockMuteToggle from './BlockMuteToggle.svelte';
	import FriendRequestButton from './FriendRequestButton.svelte';
	import type { SocialMember, SocialState } from '../runtime/models.js';
	import { OptimisticStore } from '../runtime/optimistic-store.js';
	import type { UiClient } from '../runtime/types.js';

	let {
		client,
		member,
		state,
		store,
		actions
	}: {
		client?: UiClient;
		member: SocialMember;
		state?: SocialState;
		store?: OptimisticStore<SocialState>;
		actions?: import('svelte').Snippet<[SocialMember]>;
	} = $props();
</script>

<article class="dui dui-card dui-stack" aria-labelledby="member-{member.id}">
	<header>
		<h3 id="member-{member.id}">{member.name}</h3>
		<p class="dui-muted">@{member.handle}{#if member.role} · {member.role}{/if}</p>
	</header>
	{#if member.bio}<p>{member.bio}</p>{/if}
	<div class="dui-row">
		{#if actions}
			{@render actions(member)}
		{:else}
			<FriendRequestButton {client} memberId={member.id} {state} {store} {member} />
			<BlockMuteToggle {client} memberId={member.id} {state} {store} {member} />
		{/if}
	</div>
</article>
