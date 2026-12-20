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
	let draft = $state('');

	async function submit(event: Event) {
		event.preventDefault();
		const body = draft.trim();
		if (body.length === 0) return;
		const postId = post.id;
		const result = await live.store.mutate(
			'community.createComment',
			{ postId, body },
			(state, commandId) => ({
				...state,
				posts: state.posts.map((entry) =>
					entry.id === postId
						? {
								...entry,
								comments: [
									...entry.comments,
									{
										id: `pending-${commandId}`,
										authorId: resolved.session().userId ?? 'anon',
										authorName: resolved.session().displayName ?? 'You',
										body,
										createdAt: new Date().toISOString(),
										pending: true
									}
								]
							}
						: entry
				)
			}),
			{ authorize: authorize(resolved) }
		);
		if (result.status === 'succeeded') {
			if (draft.trim() === body) draft = '';
			const confirmed = live.store.getSnapshot().confirmed;
			live.store.replaceConfirmed({
				...confirmed,
				posts: confirmed.posts.map((entry) =>
					entry.id === postId
						? {
								...entry,
								comments: entry.comments.map((comment) =>
									comment.id === `pending-${result.commandId}` ? { ...comment, pending: false } : comment
								)
							}
						: entry
				)
			});
		}
	}
</script>

<section class="dui dui-stack" aria-label="Comments">
	<ul class="dui-stack" style="list-style:none;padding:0;margin:0">
		{#each current.comments as comment (comment.id)}
			<li>
				<strong>{comment.authorName}</strong>
				{#if comment.pending}<span class="dui-muted"> sending…</span>{/if}
				<p>{comment.body}</p>
			</li>
		{/each}
	</ul>
	<form class="dui-stack" onsubmit={submit}>
		<label>
			<span class="dui-sr">Comment</span>
			<textarea class="dui-textarea" bind:value={draft} rows="2" placeholder="Write a comment"></textarea>
		</label>
		<button class="dui-btn dui-btn-primary" type="submit">Comment</button>
	</form>
	{#if live.error}<p class="dui-error" role="alert">{live.error.message}</p>{/if}
</section>
