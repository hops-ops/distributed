<script lang="ts">
	import { onDestroy } from 'svelte';

	import { bindDomainStore } from '../runtime/bind.js';
	import { resolveUiClient } from '../runtime/context.js';
	import type { EngagementState, LeaderboardRow } from '../runtime/models.js';
	import { createOptimisticRuneStore } from '../runtime/rune-store.js';
	import type { UiClient } from '../runtime/types.js';

	let {
		client,
		state: initial,
		selfId,
		row: rowSnippet
	}: {
		client?: UiClient;
		state?: EngagementState;
		selfId?: string | null;
		row?: import('svelte').Snippet<[LeaderboardRow]>;
	} = $props();

	const resolved = resolveUiClient(client);
	const live = createOptimisticRuneStore(
		bindDomainStore(
			resolved,
			'engagement',
			initial ?? {
				points: 0,
				level: 1,
				streakDays: 0,
				streakActiveToday: false,
				leaderboard: []
			}
		)
	);
	onDestroy(() => live.destroy());
	let sessionUserId = $state(resolved.session().userId);
	$effect(() => {
		sessionUserId = resolved.session().userId;
		return resolved.subscribeSession?.((session) => {
			sessionUserId = session.userId;
		});
	});
	const me = $derived(selfId ?? sessionUserId);
</script>

<section class="dui dui-card" aria-label="Leaderboard">
	{#if live.connection === 'reconnecting'}
		<p class="dui-muted" role="status">Reconnecting…</p>
	{/if}
	<ol class="dui-stack" style="list-style:none;padding:0;margin:0">
		{#each live.value.leaderboard as entry (entry.memberId)}
			<li class="dui-row" data-self={entry.memberId === me ? 'true' : 'false'}>
				{#if rowSnippet}
					{@render rowSnippet(entry)}
				{:else}
					<span>#{entry.rank}</span>
					<strong>{entry.name}</strong>
					<span class="dui-muted">{entry.points} pts · L{entry.level}</span>
				{/if}
			</li>
		{/each}
	</ol>
</section>
