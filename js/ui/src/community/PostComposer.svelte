<script lang="ts">
	import { untrack } from 'svelte';
	import { authorize, useDomainStore } from '../runtime/bind.js';
	import type { CommunityState } from '../runtime/models.js';
	import type { OptimisticStore } from '../runtime/optimistic-store.js';
	import type { UiClient } from '../runtime/types.js';

	let {
		client,
		state: initial,
		category = 'general',
		store
	}: {
		client?: UiClient;
		state?: CommunityState;
		category?: string;
		store?: OptimisticStore<CommunityState>;
	} = $props();

	const { resolved, live } = useDomainStore<CommunityState>(
		() => client,
		'community',
		() => initial ?? { spaceId: 'space', categories: ['general'], posts: [] },
		() => store
	);
	let body = $state('');
	let selected = $state(untrack(() => category));

	async function submit(event: Event) {
		event.preventDefault();
		const text = body.trim();
		if (text.length === 0) return;
		const result = await live.store.mutate(
			'community.createPost',
			{ body: text, category: selected },
			(state, commandId) => ({
				...state,
				posts: [
					{
						id: `pending-${commandId}`,
						authorId: resolved.session().userId ?? 'anon',
						authorName: resolved.session().displayName ?? 'You',
						body: text,
						createdAt: new Date().toISOString(),
						category: selected,
						reactions: [
							{ emoji: '👍', count: 0, reacted: false },
							{ emoji: '🔥', count: 0, reacted: false }
						],
						comments: [],
						pending: true
					},
					...state.posts
				]
			}),
			{ authorize: authorize(resolved) }
		);
		if (result.status === 'succeeded') {
			if (body.trim() === text) body = '';
			live.store.replaceConfirmed({
				...live.store.getSnapshot().confirmed,
				posts: live.store.getSnapshot().confirmed.posts.map((post) =>
					post.id === `pending-${result.commandId}` ? { ...post, pending: false } : post
				)
			});
		}
	}
</script>

<form class="dui dui-card dui-stack" onsubmit={submit} aria-label="Create post">
	<label>
		Category
		<select class="dui-select" bind:value={selected}>
			{#each live.value.categories as item (item)}
				<option value={item}>{item}</option>
			{/each}
		</select>
	</label>
	<label>
		Post
		<textarea class="dui-textarea" bind:value={body} rows="3" placeholder="Share something with the community"></textarea>
	</label>
	<button class="dui-btn dui-btn-primary" type="submit">Publish</button>
	{#if live.error}<p class="dui-error" role="alert">{live.error.message}</p>{/if}
</form>
