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

	async function toggle(kind: 'block' | 'mute') {
		const id = memberId;
		const current = live.value.members.find((entry) => entry.id === id);
		const next = kind === 'block' ? !current?.blocked : !current?.muted;
		await live.store.mutate(
			kind === 'block' ? 'social.block' : 'social.mute',
			{ memberId: id, [kind === 'block' ? 'blocked' : 'muted']: next },
			(state) => ({
				...state,
				members: state.members.map((entry) =>
					entry.id === id
						? kind === 'block'
							? { ...entry, blocked: next, friendship: next ? 'blocked' : 'none' }
							: { ...entry, muted: next }
						: entry
				)
			}),
			{ authorize: authorize(resolved) }
		);
	}
</script>

<div class="dui dui-row">
	<button
		class="dui-btn"
		type="button"
		aria-pressed={currentMember?.muted ?? false}
		onclick={() => toggle('mute')}
	>
		{currentMember?.muted ? 'Unmute' : 'Mute'}
	</button>
	<button
		class="dui-btn dui-btn-danger"
		type="button"
		aria-pressed={currentMember?.blocked ?? false}
		onclick={() => toggle('block')}
	>
		{currentMember?.blocked ? 'Unblock' : 'Block'}
	</button>
	{#if live.error}<span class="dui-error" role="alert">{live.error.message}</span>{/if}
</div>
