<script lang="ts">
	import { onDestroy } from 'svelte';

	import { authorize, bindDomainStore } from '../runtime/bind.js';
	import { resolveUiClient } from '../runtime/context.js';
	import type { CommunityState } from '../runtime/models.js';
	import { createOptimisticRuneStore } from '../runtime/rune-store.js';
	import type { UiClient } from '../runtime/types.js';

	let {
		client,
		state: initial,
		category = 'general'
	}: {
		client?: UiClient;
		state?: CommunityState;
		category?: string;
	} = $props();

	const resolved = resolveUiClient(client);
	const live = createOptimisticRuneStore(
		bindDomainStore(
			resolved,
			'community',
			initial ?? { spaceId: 'space', categories: ['general'], posts: [] }
		)
	);
	onDestroy(() => live.destroy());
	let body = $state('');
	let selected = $state(category);

	async function submit(event: Event) {
		event.preventDefault();
		const text = body.trim();
		if (text.length === 0) return;
		body = '';
		await live.store.mutate(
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
