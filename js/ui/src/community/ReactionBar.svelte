<script lang="ts">
	import { authorize, useDomainStore } from '../runtime/bind.js';
	import type { CommunityPost, CommunityState } from '../runtime/models.js';
	import type { OptimisticStore } from '../runtime/optimistic-store.js';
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

	const { resolved, live } = useDomainStore<CommunityState>(
		() => client,
		'community',
		() => initial ?? { spaceId: 'space', categories: [], posts: [post] },
		() => store
	);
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
