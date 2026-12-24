<script lang="ts">
	import type { Snippet } from 'svelte';

	let { open = $bindable(false), panel = $bindable('Controls'), children, onresume }: {
		open: boolean;
		panel: string;
		children: Snippet;
		onresume: () => void;
	} = $props();

	const groups = [
		{ name: 'Game', items: ['Controls', 'World', 'Scores'] },
		{ name: 'Local demos', items: ['Party', 'Match', 'Inventory', 'Trade', 'Mail'] },
		{ name: 'Developer', items: ['Network', 'Content'] }
	];
	let dialog: HTMLDialogElement;
	let body: HTMLDivElement;

	function show() {
		if (document.pointerLockElement) document.exitPointerLock();
		dialog.showModal();
		open = true;
	}

	function shortcut(e: KeyboardEvent) {
		if (e.repeat || e.altKey || e.ctrlKey || e.metaKey || e.defaultPrevented) return;
		if (e.target instanceof HTMLElement && e.target.closest('input, select, textarea, [contenteditable]')) return;
		if (e.code === 'KeyM' || (e.code === 'Escape' && !dialog.open)) {
			e.preventDefault();
			if (dialog.open) dialog.close();
			else show();
		}
	}
</script>

<svelte:window onkeydown={shortcut} />
<button class="trigger" aria-haspopup="dialog" aria-expanded={open} data-testid="menu" onclick={show}>
	<svg viewBox="0 0 20 20" aria-hidden="true"><path d="M2 4h16M2 10h16M2 16h16" /></svg>
	Menu
</button>
<dialog bind:this={dialog} aria-label="Game menu" onclose={() => { open = false; onresume(); }}>
	<div class="shell">
		<header>
			<a data-sveltekit-reload href="/">Mob Pit</a>
			<button aria-label="Return to game" onclick={() => dialog.close()}>
				Resume
				<svg viewBox="0 0 20 20" aria-hidden="true"><path d="m4 4 12 12M16 4 4 16" /></svg>
			</button>
		</header>
		<nav aria-label="Menu sections">
			{#each groups as group}
				<div class="group">
					<span>{group.name}</span>
					{#each group.items as item}
						<button aria-current={panel === item ? 'page' : undefined}
							onclick={() => { panel = item; body.scrollTop = 0; }}>{item}</button>
					{/each}
				</div>
			{/each}
			<form method="POST" action="/signout"><button>Sign out</button></form>
		</nav>
		<div class="body" bind:this={body}>
			<h1>{panel}</h1>
			{@render children()}
		</div>
	</div>
</dialog>

<style>
	button, a { display: flex; align-items: center; gap: 0.7rem; font: inherit; font-weight: 600; color: inherit; cursor: pointer; border: 0; background: none; text-decoration: none; padding: 0.6rem 0.85rem; border-radius: 5px; }
	svg { width: 16px; height: 16px; fill: none; stroke: currentColor; stroke-width: 2; }
	.trigger { position: absolute; top: var(--edge); right: var(--edge); padding: 0.8rem 1rem; background: #0d161ef2; border: 1px solid #506268; box-shadow: 0 4px 12px #0004; }
	.trigger svg { color: var(--gold); }
	dialog { color: #edf5f5; background: #101b24; padding: 0; border: 1px solid #465962; border-radius: 12px; box-shadow: 0 30px 100px #0009; }
	dialog::backdrop { background: #03090fd1; }
	.shell { display: grid; grid-template: auto 1fr / 10.5rem minmax(0, 1fr); width: min(700px, 93vw); height: min(660px, 91dvh); }
	header { display: flex; justify-content: space-between; align-items: center; grid-column: 1/-1; padding: 0.6rem; border-bottom: 1px solid #2b3c47; }
	header a { text-transform: uppercase; font-weight: 900; font-style: italic; font-size: 1.12rem; letter-spacing: 0.07em; color: var(--gold); }
	nav { overflow: auto; background: #0c151d; padding: 1rem 0.65rem; }
	.group { display: grid; margin-bottom: 1rem; }
	span { font: 600 0.66rem/2 monospace; letter-spacing: 0.13em; text-transform: uppercase; color: #91a8b5; padding-left: 0.85rem; }
	button:hover, a:hover { background: #253745; }
	button[aria-current] { background: #ffc8631a; color: var(--gold); }
	.body { overflow: auto; overscroll-behavior: contain; padding: clamp(1rem, 3vw, 1.75rem); }
	h1 { font-size: 1.55rem; margin: 0 0 1rem; }
	@media (max-width: 590px), (max-height: 500px) {
		.shell { grid-template: auto auto minmax(0, 1fr) / 100%; }
		nav, .group { display: flex; white-space: nowrap; align-items: center; margin: 0; }
		nav { padding: 0.35rem; }
		span { display: none; }
		.group { border-right: 1px solid #344552; }
	}
</style>
