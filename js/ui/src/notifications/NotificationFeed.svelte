<script lang="ts">
	import { onDestroy } from 'svelte';

	import { authorize, bindDomainStore } from '../runtime/bind.js';
	import { resolveUiClient } from '../runtime/context.js';
	import type { NotificationItem, NotificationState } from '../runtime/models.js';
	import { OptimisticStore } from '../runtime/optimistic-store.js';
	import { createOptimisticRuneStore } from '../runtime/rune-store.js';
	import type { UiClient } from '../runtime/types.js';

	let {
		client,
		state: initial,
		store,
		item: itemSnippet
	}: {
		client?: UiClient;
		state?: NotificationState;
		store?: OptimisticStore<NotificationState>;
		item?: import('svelte').Snippet<[NotificationItem]>;
	} = $props();

	const resolved = resolveUiClient(client);
	const live = createOptimisticRuneStore(
		store ?? bindDomainStore(resolved, 'notifications', initial ?? { items: [] })
	);
	onDestroy(() => live.destroy());

	async function markRead(id: string) {
		await live.store.mutate(
			'notifications.markRead',
			{ id },
			(state) => ({
				items: state.items.map((item) => (item.id === id ? { ...item, read: true } : item))
			}),
			{ authorize: authorize(resolved) }
		);
	}

	async function dismiss(id: string) {
		await live.store.mutate(
			'notifications.dismiss',
			{ id },
			(state) => ({ items: state.items.filter((item) => item.id !== id) }),
			{ authorize: authorize(resolved) }
		);
	}
</script>

<section class="dui dui-card dui-stack" aria-label="Notification feed">
	{#if live.connection === 'reconnecting'}
		<p class="dui-muted" role="status">Reconnecting…</p>
	{/if}
	{#if live.value.items.length === 0}
		<p class="dui-muted">No notifications.</p>
	{:else}
		<ul class="dui-stack" style="list-style:none;padding:0;margin:0">
			{#each live.value.items as item (item.id)}
				<li class="dui-card" data-read={item.read}>
					{#if itemSnippet}
						{@render itemSnippet(item)}
					{:else}
					<strong>{item.title}</strong>
					<p class="dui-muted">{item.body}</p>
					{/if}
					<div class="dui-row">
						{#if !item.read}
							<button class="dui-btn" type="button" onclick={() => markRead(item.id)}>Mark read</button>
						{/if}
						<button class="dui-btn dui-btn-danger" type="button" onclick={() => dismiss(item.id)}>
							Dismiss
						</button>
					</div>
				</li>
			{/each}
		</ul>
	{/if}
	{#if live.error}
		<p class="dui-error" role="alert">{live.error.message}</p>
	{/if}
</section>
