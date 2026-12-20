<script lang="ts">
	import { onDestroy } from 'svelte';

	import { authorize, bindDomainStore } from '../runtime/bind.js';
	import { resolveUiClient } from '../runtime/context.js';
	import type { TradeState } from '../runtime/models.js';
	import { createOptimisticRuneStore } from '../runtime/rune-store.js';
	import type { UiClient } from '../runtime/types.js';

	let {
		client,
		state: initial
	}: {
		client?: UiClient;
		state?: TradeState;
	} = $props();

	const resolved = resolveUiClient(client);
	const live = createOptimisticRuneStore(
		bindDomainStore(
			resolved,
			'trade',
			initial ?? {
				tradeId: null,
				partnerName: null,
				mine: [],
				theirs: [],
				myLocked: false,
				theirLocked: false,
				myConfirmed: false,
				theirConfirmed: false,
				status: 'idle'
			}
		)
	);
	onDestroy(() => live.destroy());

	async function lock() {
		await live.store.mutate(
			'trade.lock',
			{ tradeId: live.value.tradeId },
			(state) => ({ ...state, myLocked: true, status: 'locked' }),
			{ authorize: authorize(resolved) }
		);
	}

	async function confirm() {
		await live.store.mutate(
			'trade.confirm',
			{ tradeId: live.value.tradeId },
			(state) => ({
				...state,
				myConfirmed: true,
				status: state.theirConfirmed ? 'completed' : 'locked'
			}),
			{ authorize: authorize(resolved) }
		);
	}

	async function cancel() {
		await live.store.mutate(
			'trade.cancel',
			{ tradeId: live.value.tradeId },
			(state) => ({ ...state, status: 'cancelled', myLocked: false, myConfirmed: false }),
			{ authorize: authorize(resolved) }
		);
	}
</script>

<section class="dui dui-card dui-stack" aria-label="Trade window">
	<h2>Trade {live.value.partnerName ? `with ${live.value.partnerName}` : ''}</h2>
	<div class="dui-row">
		<div>
			<h3>You {live.value.myLocked ? '(locked)' : ''}</h3>
			<ul>
				{#each live.value.mine as item (item.itemId)}
					<li>{item.name} × {item.quantity}</li>
				{/each}
			</ul>
		</div>
		<div>
			<h3>Them {live.value.theirLocked ? '(locked)' : ''}</h3>
			<ul>
				{#each live.value.theirs as item (item.itemId)}
					<li>{item.name} × {item.quantity}</li>
				{/each}
			</ul>
		</div>
	</div>
	<div class="dui-row">
		<button
			class="dui-btn"
			type="button"
			onclick={lock}
			disabled={live.value.myLocked || (live.value.status !== 'open' && live.value.status !== 'locked')}
		>
			Lock
		</button>
		<button
			class="dui-btn dui-btn-primary"
			type="button"
			onclick={confirm}
			disabled={!live.value.myLocked || live.value.myConfirmed || live.value.status === 'cancelled'}
		>
			Confirm
		</button>
		<button
			class="dui-btn dui-btn-danger"
			type="button"
			onclick={cancel}
			disabled={live.value.status === 'cancelled' || live.value.status === 'completed' || live.value.status === 'idle'}
		>
			Cancel
		</button>
	</div>
	<p class="dui-muted" role="status">{live.value.status}</p>
	{#if live.error}<p class="dui-error" role="alert">{live.error.message}</p>{/if}
</section>
