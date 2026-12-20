<script lang="ts">
	import { onDestroy } from 'svelte';

	import { authorize, bindDomainStore } from '../runtime/bind.js';
	import { resolveUiClient } from '../runtime/context.js';
	import type { SocialMember, SocialState } from '../runtime/models.js';
	import { OptimisticStore } from '../runtime/optimistic-store.js';
	import { createOptimisticRuneStore } from '../runtime/rune-store.js';
	import type { UiClient } from '../runtime/types.js';

	let {
		client,
		memberId,
		state: initial,
		store,
		member
	}: {
		client?: UiClient;
		memberId: string;
		state?: SocialState;
		store?: OptimisticStore<SocialState>;
		member?: SocialMember;
	} = $props();

	const resolved = resolveUiClient(client);
	const live = createOptimisticRuneStore(
		store ??
			bindDomainStore(
				resolved,
				'social',
				initial ?? {
					selfId: resolved.session().userId,
					members: member === undefined ? [] : [member]
				}
			)
	);
	onDestroy(() => live.destroy());

	const currentMember = $derived(live.value.members.find((entry) => entry.id === memberId));

	async function run(name: string, friendship: SocialMember['friendship']) {
		const id = memberId;
		await live.store.mutate(
			name,
			{ memberId: id },
			(state) => ({
				...state,
				members: state.members.map((entry) =>
					entry.id === id ? { ...entry, friendship } : entry
				)
			}),
			{ authorize: authorize(resolved) }
		);
	}
</script>

<div class="dui dui-row">
	{#if currentMember?.friendship === 'friends'}
		<button class="dui-btn" type="button" onclick={() => run('social.removeFriend', 'none')}>
			Remove friend
		</button>
	{:else if currentMember?.friendship === 'outgoing'}
		<button class="dui-btn" type="button" onclick={() => run('social.cancelFriend', 'none')}>
			Cancel request
		</button>
	{:else if currentMember?.friendship === 'incoming'}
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
