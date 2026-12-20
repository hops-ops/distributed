<script lang="ts">
	import { onDestroy } from 'svelte';

	import { authorize, bindDomainStore } from '../runtime/bind.js';
	import { resolveUiClient } from '../runtime/context.js';
	import type { SocialMember, SocialState } from '../runtime/models.js';
	import { createOptimisticRuneStore } from '../runtime/rune-store.js';
	import type { UiClient } from '../runtime/types.js';

	let {
		client,
		memberId,
		state: initial
	}: {
		client?: UiClient;
		memberId: string;
		state?: SocialState;
	} = $props();

	const resolved = resolveUiClient(client);
	const live = createOptimisticRuneStore(
		bindDomainStore(resolved, 'social', initial ?? { selfId: resolved.session().userId, members: [] })
	);
	onDestroy(() => live.destroy());

	const member = $derived(live.value.members.find((entry) => entry.id === memberId));

	async function run(name: string, friendship: SocialMember['friendship']) {
		await live.store.mutate(
			name,
			{ memberId },
			(state) => ({
				...state,
				members: state.members.map((entry) =>
					entry.id === memberId ? { ...entry, friendship } : entry
				)
			}),
			{ authorize: authorize(resolved) }
		);
	}
</script>

<div class="dui dui-row">
	{#if member?.friendship === 'friends'}
		<button class="dui-btn" type="button" onclick={() => run('social.removeFriend', 'none')}>
			Remove friend
		</button>
	{:else if member?.friendship === 'outgoing'}
		<button class="dui-btn" type="button" onclick={() => run('social.cancelFriend', 'none')}>
			Cancel request
		</button>
	{:else if member?.friendship === 'incoming'}
		<button class="dui-btn dui-btn-primary" type="button" onclick={() => run('social.acceptFriend', 'friends')}>
			Accept request
		</button>
	{:else}
		<button class="dui-btn dui-btn-primary" type="button" onclick={() => run('social.requestFriend', 'outgoing')}>
			Add friend
		</button>
	{/if}
	{#if live.error}<span class="dui-error" role="alert">{live.error.message}</span>{/if}
</div>
