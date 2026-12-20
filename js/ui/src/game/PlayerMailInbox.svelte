<script lang="ts">
	import { onDestroy } from 'svelte';

	import { authorize, bindDomainStore } from '../runtime/bind.js';
	import { resolveUiClient } from '../runtime/context.js';
	import type { MailState } from '../runtime/models.js';
	import { createOptimisticRuneStore } from '../runtime/rune-store.js';
	import type { UiClient } from '../runtime/types.js';

	let {
		client,
		state: initial
	}: {
		client?: UiClient;
		state?: MailState;
	} = $props();

	const resolved = resolveUiClient(client);
	const live = createOptimisticRuneStore(bindDomainStore(resolved, 'mail', initial ?? { messages: [] }));
	onDestroy(() => live.destroy());

	async function claim(id: string) {
		await live.store.mutate(
			'mail.claim',
			{ id },
			(state) => ({
				messages: state.messages.map((message) =>
					message.id === id ? { ...message, claimed: true } : message
				)
			}),
			{ authorize: authorize(resolved) }
		);
	}
</script>

<section class="dui dui-card dui-stack" aria-label="Mail inbox">
	<h2>Mail</h2>
	{#if live.value.messages.length === 0}
		<p class="dui-muted">Inbox empty.</p>
	{:else}
		<ul class="dui-stack" style="list-style:none;padding:0;margin:0">
			{#each live.value.messages as message (message.id)}
				<li class="dui-card">
					<strong>{message.subject}</strong>
					<p class="dui-muted">From {message.fromName}</p>
					<p>{message.body}</p>
					{#if message.attachment && !message.claimed}
						<button class="dui-btn dui-btn-primary" type="button" onclick={() => claim(message.id)}>
							Claim {message.attachment}
						</button>
					{:else if message.claimed}
						<span class="dui-muted">Claimed</span>
					{/if}
				</li>
			{/each}
		</ul>
	{/if}
	{#if live.error}<p class="dui-error" role="alert">{live.error.message}</p>{/if}
</section>
