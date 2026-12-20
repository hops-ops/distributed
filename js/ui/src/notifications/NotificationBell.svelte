<script lang="ts">
	import { onDestroy } from 'svelte';

	import NotificationFeed from './NotificationFeed.svelte';
	import { authorize, bindDomainStore } from '../runtime/bind.js';
	import { resolveUiClient } from '../runtime/context.js';
	import type { NotificationState } from '../runtime/models.js';
	import { createOptimisticRuneStore } from '../runtime/rune-store.js';
	import type { UiClient } from '../runtime/types.js';

	let {
		client,
		state: initial
	}: {
		client?: UiClient;
		state?: NotificationState;
	} = $props();

	const resolved = resolveUiClient(client);
	const live = createOptimisticRuneStore(
		bindDomainStore(resolved, 'notifications', initial ?? { items: [] })
	);
	onDestroy(() => live.destroy());

	let open = $state(false);
	const unread = $derived(live.value.items.filter((item) => !item.read).length);

	async function markAll() {
		await live.store.mutate('notifications.markAllRead', {}, (state) => ({
			items: state.items.map((item) => ({ ...item, read: true }))
		}), { authorize: authorize(resolved) });
	}
</script>

<div class="dui dui-bell">
	<button
		class="dui-btn"
		type="button"
		aria-expanded={open}
		aria-controls="dui-notification-feed"
		aria-label={unread === 0 ? 'Notifications' : `Notifications, ${unread} unread`}
		onclick={() => (open = !open)}
	>
		Notifications
		{#if unread > 0}<span class="dui-badge">{unread}</span>{/if}
	</button>
	{#if open}
		<div id="dui-notification-feed">
			<NotificationFeed {client} state={live.value} store={live.store} />
			<button class="dui-btn" type="button" onclick={markAll} disabled={unread === 0}>
				Mark all read
			</button>
		</div>
	{/if}
</div>
