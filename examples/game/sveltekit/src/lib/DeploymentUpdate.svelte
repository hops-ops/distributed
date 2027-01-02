<script lang="ts">
	import { onMount } from 'svelte';
	import { page } from '$app/state';
	import { distributedReloadLifecycle, registerDistributedReloadState } from '@hops-ops/distributed/sveltekit';

	let phase = $state<'idle' | 'available' | 'installing' | 'failed'>('idle');
	let approved = false;

	// The framework asks before staging and again before navigation. A player
	// may have entered a room or opened the fitting room during the download.
	function ready() {
		if (page.url.pathname === '/pit' && (!approved || document.querySelector('dialog[open]'))) {
			approved = false;
			phase = 'available';
			return false;
		}
		phase = 'installing';
		return true;
	}

	function install() {
		approved = page.url.pathname === '/pit';
		phase = 'installing';
		distributedReloadLifecycle().retryUpdate?.();
	}

	onMount(() => {
		if (!document.head.querySelector('meta[name="distributed-program"]')) return;
		const unregister = registerDistributedReloadState({ key: 'mobpit.play', ready });
		const superseded = () => {
			approved = false;
			phase = 'idle';
		};
		const failed = (event: Event) => {
			// A single-instance restart can briefly interrupt pointer reads.
			// Those retry automatically, even when there is no new build.
			const { phase: step } = (event as CustomEvent).detail;
			if (step === 'restore' || (step === 'target' && phase !== 'installing')) return;
			approved = false;
			phase = 'failed';
		};
		window.addEventListener('distributed:update-superseded', superseded);
		window.addEventListener('distributed:update-failed', failed);
		return () => {
			unregister();
			window.removeEventListener('distributed:update-superseded', superseded);
			window.removeEventListener('distributed:update-failed', failed);
		};
	});
</script>

{#if phase !== 'idle'}
	<aside class="deployment-update" aria-label="Game update">
		<img src="/compass.svg" width="30" height="30" alt="" />
		<span role="status">
			{phase === 'failed' ? 'Update interrupted' : phase === 'installing' ? 'Preparing update…' : 'Game update available'}
		</span>
		{#if phase !== 'installing'}
			<button onclick={install}>{phase === 'failed' ? 'Retry update' : 'Update & rejoin'}</button>
		{/if}
	</aside>
{/if}

<style>
	/* Leave the event banner and combat toasts visible below the prompt. */
	:global(body:has(.deployment-update) .pit-top) { padding-top: 70px; }
	aside {
		position: fixed;
		z-index: 60;
		top: max(16px, env(safe-area-inset-top));
		left: 50%;
		transform: translateX(-50%);
		display: flex;
		align-items: center;
		gap: 12px;
		width: max-content;
		max-width: 92vw;
		box-sizing: border-box;
		padding: 10px 14px;
		background: #071520f5;
		color: #fff1d4;
		border: 1px solid #e6b86799;
		border-radius: 10px;
		box-shadow: 0 6px 24px #0006;
		font: 600 14px/1.4 'DM Sans Variable', sans-serif;
	}
	button {
		color: #211709;
		background: #ffd185;
		border: 0;
		border-radius: 5px;
		cursor: pointer;
		padding: 9px 12px;
		font: inherit;
	}
	button:hover, button:focus-visible { background: #ffedbe; }
	@media (max-width: 480px) {
		aside { gap: 8px; padding: 6px 8px; font-size: 13px; }
		img { display: none; }
		button { flex-shrink: 0; }
	}
</style>
