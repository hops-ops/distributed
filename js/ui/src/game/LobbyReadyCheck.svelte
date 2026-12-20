<script lang="ts">
	import { onDestroy } from 'svelte';

	import { authorize, bindDomainStore } from '../runtime/bind.js';
	import { resolveUiClient } from '../runtime/context.js';
	import type { MatchState } from '../runtime/models.js';
	import { createOptimisticRuneStore } from '../runtime/rune-store.js';
	import type { UiClient } from '../runtime/types.js';

	let {
		client,
		state: initial
	}: {
		client?: UiClient;
		state?: MatchState;
	} = $props();

	const resolved = resolveUiClient(client);
	const live = createOptimisticRuneStore(
		bindDomainStore(
			resolved,
			'match',
			initial ?? { status: 'idle', queuedAt: null, proposal: null, countdownSeconds: 0, lobby: [] }
		)
	);
	onDestroy(() => live.destroy());

	const proposal = $derived(live.value.proposal);

	async function accept() {
		const proposalId = proposal?.id;
		if (proposalId === undefined) return;
		await live.store.mutate(
			'match.accept',
			{ proposalId },
			(state) => ({ ...state, status: 'ready', countdownSeconds: 5 }),
			{ authorize: authorize(resolved) }
		);
	}

	async function decline() {
		const proposalId = proposal?.id;
		if (proposalId === undefined) return;
		await live.store.mutate(
			'match.decline',
			{ proposalId },
			(state) => ({ ...state, status: 'idle', proposal: null, countdownSeconds: 0 }),
			{ authorize: authorize(resolved) }
		);
	}
</script>

<section class="dui dui-card dui-stack" aria-label="Lobby ready check">
	{#if live.value.status === 'ready'}
		<p role="status">Starting in {live.value.countdownSeconds}s</p>
	{:else if proposal !== null && (live.value.status === 'proposed' || live.value.status === 'queued')}
		<p>Match found. Accept to lock in.</p>
		<div class="dui-row">
			<button class="dui-btn dui-btn-primary" type="button" onclick={accept}>Accept</button>
			<button class="dui-btn" type="button" onclick={decline}>Decline</button>
		</div>
	{:else}
		<p class="dui-muted">No match proposal.</p>
	{/if}
	{#if live.error}<p class="dui-error" role="alert">{live.error.message}</p>{/if}
</section>
