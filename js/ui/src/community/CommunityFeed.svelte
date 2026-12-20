<script lang="ts">
	import { onDestroy } from 'svelte';

	import CommentThread from './CommentThread.svelte';
	import PostComposer from './PostComposer.svelte';
	import ReactionBar from './ReactionBar.svelte';
	import { bindDomainStore } from '../runtime/bind.js';
	import { resolveUiClient } from '../runtime/context.js';
	import type { CommunityPost, CommunityState } from '../runtime/models.js';
	import { createOptimisticRuneStore } from '../runtime/rune-store.js';
	import type { UiClient } from '../runtime/types.js';

	let {
		client,
		state: initial,
		category
	}: {
		client?: UiClient;
		state?: CommunityState;
		category?: string;
		post?: import('svelte').Snippet<[CommunityPost]>;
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
	const posts = $derived(
		category === undefined
			? live.value.posts
			: live.value.posts.filter((post) => post.category === category)
	);
</script>

<section class="dui dui-stack" aria-label="Community feed">
	{#if live.connection === 'reconnecting'}
		<p class="dui-muted" role="status">Reconnecting…</p>
	{/if}
	<PostComposer {client} state={live.value} {category} store={live.store} />
	{#each posts as post (post.id)}
		<article class="dui dui-card dui-stack">
			<header class="dui-row">
				<strong>{post.authorName}</strong>
				<span class="dui-muted">{post.category}</span>
				{#if post.pending}<span class="dui-muted">publishing…</span>{/if}
			</header>
			<p>{post.body}</p>
			<ReactionBar {client} {post} state={live.value} store={live.store} />
			<CommentThread {client} {post} state={live.value} store={live.store} />
		</article>
	{/each}
	{#if live.error}<p class="dui-error" role="alert">{live.error.message}</p>{/if}
</section>
