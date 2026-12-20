<script lang="ts">
	import { onDestroy } from 'svelte';

	import { authorize, bindDomainStore } from '../runtime/bind.js';
	import { resolveUiClient } from '../runtime/context.js';
	import type { SocialState } from '../runtime/models.js';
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

	async function toggle(kind: 'block' | 'mute') {
		const next = kind === 'block' ? !member?.blocked : !member?.muted;
		await live.store.mutate(
			kind === 'block' ? 'social.block' : 'social.mute',
			{ memberId, [kind === 'block' ? 'blocked' : 'muted']: next },
			(state) => ({
				...state,
				members: state.members.map((entry) =>
					entry.id === memberId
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
		aria-pressed={member?.muted ?? false}
		onclick={() => toggle('mute')}
	>
		{member?.muted ? 'Unmute' : 'Mute'}
	</button>
	<button
		class="dui-btn dui-btn-danger"
		type="button"
		aria-pressed={member?.blocked ?? false}
		onclick={() => toggle('block')}
	>
		{member?.blocked ? 'Unblock' : 'Block'}
	</button>
	{#if live.error}<span class="dui-error" role="alert">{live.error.message}</span>{/if}
</div>
