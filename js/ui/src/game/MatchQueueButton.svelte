<script lang="ts">
	import { authorize, useDomainStore } from '../runtime/bind.js';
	import type { MatchState } from '../runtime/models.js';
	import type { UiClient } from '../runtime/types.js';

	let {
		client,
		state: initial
	}: {
		client?: UiClient;
		state?: MatchState;
	} = $props();

	const { resolved, live } = useDomainStore<MatchState>(
		() => client,
		'match',
		() => initial ?? { status: 'idle', queuedAt: null, proposal: null, countdownSeconds: 0, lobby: [] }
	);

	const canQueue = $derived(live.value.status === 'idle' || live.value.status === 'queued');

	async function toggle() {
		if (!canQueue) return;
		if (live.value.status === 'queued') {
			await live.store.mutate(
				'match.cancel',
				{},
				(state) => ({ ...state, status: 'idle', queuedAt: null }),
				{ authorize: authorize(resolved) }
			);
			return;
		}
		await live.store.mutate(
			'match.join',
			{},
			(state) => ({ ...state, status: 'queued', queuedAt: new Date().toISOString() }),
			{ authorize: authorize(resolved) }
		);
	}
</script>

<div class="dui dui-row">
	<button class="dui-btn dui-btn-primary" type="button" onclick={toggle} disabled={!canQueue || live.pending.length > 0}>
		{live.value.status === 'queued' ? 'Cancel queue' : 'Find match'}
	</button>
	<span class="dui-muted" role="status">{live.value.status}</span>
	{#if live.error}<span class="dui-error" role="alert">{live.error.message}</span>{/if}
</div>
