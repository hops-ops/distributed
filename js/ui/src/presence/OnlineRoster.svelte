<script lang="ts">
	import { onDestroy } from 'svelte';

	import PresenceDot from './PresenceDot.svelte';
	import { bindDomainStore } from '../runtime/bind.js';
	import { resolveUiClient } from '../runtime/context.js';
	import type { PresenceMember, PresenceState } from '../runtime/models.js';
	import { createOptimisticRuneStore } from '../runtime/rune-store.js';
	import type { UiClient } from '../runtime/types.js';

	let {
		client,
		state: initial,
		emptyLabel = 'Nobody is here yet.',
		member: memberSnippet
	}: {
		client?: UiClient;
		state?: PresenceState;
		emptyLabel?: string;
		member?: import('svelte').Snippet<[PresenceMember]>;
	} = $props();

	const resolved = resolveUiClient(client);
	const seed: PresenceState = initial ?? {
		selfId: resolved.session().userId,
		members: []
	};
	const live = createOptimisticRuneStore(bindDomainStore(resolved, 'presence', seed));
	onDestroy(() => live.destroy());

	const members = $derived(live.value.members);
	const onlineCount = $derived(members.filter((member) => member.status !== 'offline').length);
</script>

<section class="dui dui-card dui-stack" aria-labelledby="dui-roster-title">
	<header class="dui-row">
		<h2 id="dui-roster-title">Online</h2>
		<span class="dui-muted">{onlineCount} here</span>
		{#if live.connection === 'reconnecting'}
			<span class="dui-muted" role="status">Reconnecting…</span>
		{/if}
	</header>
	{#if members.length === 0}
		<p class="dui-muted">{emptyLabel}</p>
	{:else}
		<ul class="dui-stack" style="list-style:none;padding:0;margin:0">
			{#each members as member (member.id)}
				<li class="dui-row">
					{#if memberSnippet}
						{@render memberSnippet(member)}
					{:else}
						<PresenceDot status={member.status} label="{member.name} is {member.status}" />
						<span>{member.name}</span>
						<span class="dui-muted">{member.status}</span>
					{/if}
				</li>
			{/each}
		</ul>
	{/if}
	{#if live.error}
		<p class="dui-error" role="alert">{live.error.message}</p>
	{/if}
</section>
