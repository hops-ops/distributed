<script lang="ts">
	import { onDestroy } from 'svelte';

	import PresenceDot from '../presence/PresenceDot.svelte';
	import { authorize, bindDomainStore } from '../runtime/bind.js';
	import { resolveUiClient } from '../runtime/context.js';
	import type { PartyState } from '../runtime/models.js';
	import { createOptimisticRuneStore } from '../runtime/rune-store.js';
	import type { UiClient } from '../runtime/types.js';

	let {
		client,
		state: initial
	}: {
		client?: UiClient;
		state?: PartyState;
	} = $props();

	const resolved = resolveUiClient(client);
	const live = createOptimisticRuneStore(
		bindDomainStore(
			resolved,
			'party',
			initial ?? { partyId: null, members: [], invites: [], selfId: resolved.session().userId }
		)
	);
	onDestroy(() => live.destroy());
	const selfId = $derived(live.value.selfId ?? resolved.session().userId);
	const self = $derived(live.value.members.find((member) => member.id === selfId));

	async function ready() {
		const next = !(self?.ready ?? false);
		await live.store.mutate(
			'party.ready',
			{ ready: next },
			(state) => ({
				...state,
				members: state.members.map((member) =>
					member.id === selfId ? { ...member, ready: next } : member
				)
			}),
			{ authorize: authorize(resolved) }
		);
	}

	async function kick(memberId: string) {
		await live.store.mutate(
			'party.kick',
			{ memberId },
			(state) => ({ ...state, members: state.members.filter((member) => member.id !== memberId) }),
			{ authorize: authorize(resolved) }
		);
	}

	async function leave() {
		await live.store.mutate(
			'party.leave',
			{},
			(state) => ({ ...state, partyId: null, members: [] }),
			{ authorize: authorize(resolved) }
		);
	}
</script>

<section class="dui dui-card dui-stack" aria-label="Party roster">
	<header class="dui-row">
		<h2>Party</h2>
		{#if live.connection === 'reconnecting'}<span class="dui-muted" role="status">Reconnecting…</span>{/if}
	</header>
	{#if live.value.members.length === 0}
		<p class="dui-muted">You are not in a party.</p>
	{:else}
		<ul class="dui-stack" style="list-style:none;padding:0;margin:0">
			{#each live.value.members as member (member.id)}
				<li class="dui-row">
					<PresenceDot status={member.ready ? 'online' : 'away'} label="{member.name} {member.ready ? 'ready' : 'not ready'}" />
					<span>{member.name}{#if member.leader} · leader{/if}</span>
					<span class="dui-muted">{member.ready ? 'Ready' : 'Waiting'}</span>
					{#if self?.leader && member.id !== selfId}
						<button class="dui-btn dui-btn-danger" type="button" onclick={() => kick(member.id)}>Kick</button>
					{/if}
				</li>
			{/each}
		</ul>
		<div class="dui-row">
			<button class="dui-btn dui-btn-primary" type="button" onclick={ready}>
				{self?.ready ? 'Unready' : 'Ready'}
			</button>
			<button class="dui-btn" type="button" onclick={leave}>Leave party</button>
		</div>
	{/if}
	{#if live.error}<p class="dui-error" role="alert">{live.error.message}</p>{/if}
</section>
