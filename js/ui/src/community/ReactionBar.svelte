<script lang="ts">
	import { onDestroy } from 'svelte';

	import { authorize, bindDomainStore } from '../runtime/bind.js';
	import { resolveUiClient } from '../runtime/context.js';
	import type { CommunityPost, CommunityState } from '../runtime/models.js';
	import { OptimisticStore } from '../runtime/optimistic-store.js';
	import { createOptimisticRuneStore } from '../runtime/rune-store.js';
	import type { UiClient } from '../runtime/types.js';

	let {
		client,
		post,
		state: initial,
		store
	}: {
		client?: UiClient;
		post: CommunityPost;
		state?: CommunityState;
		store?: OptimisticStore<CommunityState>;
	} = $props();

	const resolved = resolveUiClient(client);
	const live = createOptimisticRuneStore(
		store ??
			bindDomainStore(
				resolved,
				'community',
				initial ?? { spaceId: 'space', categories: [], posts: [post] }
			)
	);
	onDestroy(() => live.destroy());
	const current = $derived(live.value.posts.find((entry) => entry.id === post.id) ?? post);

	async function toggle(emoji: string) {
		await live.store.mutate(
			'community.toggleReaction',
			{ postId: post.id, emoji },
			(state) => ({
				...state,
				posts: state.posts.map((entry) =>
					entry.id === post.id
						? {
								...entry,
								reactions: entry.reactions.map((reaction) => {
									if (reaction.emoji !== emoji) return reaction;
									const reacted = !reaction.reacted;
									return {
										...reaction,
										reacted,
										count: Math.max(0, reaction.count + (reacted ? 1 : -1))
									};
								})
							}
						: entry
				)
			}),
			{ authorize: authorize(resolved) }
		);
	}
</script>

<div class="dui dui-row" role="group" aria-label="Reactions">
	{#each current.reactions as reaction (reaction.emoji)}
		<button
			class="dui-btn"
			type="button"
			aria-pressed={reaction.reacted}
			onclick={() => toggle(reaction.emoji)}
		>
			{reaction.emoji} {reaction.count}
		</button>
	{/each}
	{#if live.error}<span class="dui-error" role="alert">{live.error.message}</span>{/if}
</div>
