<script lang="ts">
	import { transfer } from './entry.svelte.ts';
	import '@fontsource/cinzel/latin-800.css';
	import '@fontsource-variable/dm-sans/wght.css';

	let { full = false, stage = '' }: { full?: boolean; stage?: string } = $props();
	const total = $derived(transfer.files.reduce((n, f) => n + f.size, 0));
	const received = $derived(transfer.files.reduce((n, f) => n + f.bytes, 0));
	const mb = (n: number) => (n / 1e6).toFixed(1);
	const active = $derived(transfer.files.find(f => !f.done));
	const status = $derived(transfer.error || (active ? 'Downloading ' + active.name.toLowerCase() : stage || 'Game files ready'));
</script>

<section class:full class:busy={full && transfer.ready} aria-label="Game loading">
	<div class="meter">
		{#if full}
			<img src="/compass.svg" alt="" width="52" height="52" />
			<h2>Mob Pit</h2>
		{/if}
		<div class="line">
			{#if !full}
				<svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" aria-hidden="true">
					<circle cx="12" cy="12" r="10"/>
					<path d={transfer.error ? 'M12 6v8m0 2v2' : transfer.ready ? 'M7 12l3.5 3.5L17 9' : 'M12 6v11m-5-5 5 5 5-5'}/>
				</svg>
			{/if}
			<strong role="status">{status}</strong>
			{#if transfer.error}<button onclick={() => location.reload()}>Retry</button>{:else}
				<span>{mb(received)} / {mb(total)} MB</span>
			{/if}
		</div>
		{#if full || !transfer.ready}
			<progress aria-label="Game files" max={total || 1} value={received}></progress>
		{/if}
		{#if full}
			{#each transfer.files as file}
				<div class="row" class:done={file.done}>
					<b aria-hidden="true">{file.done ? '✓' : '◇'}</b>{file.name}
					<span>{mb(file.bytes)} / {mb(file.size)} MB</span>
				</div>
			{/each}
		{/if}
	</div>
</section>

<style>
	section { position:fixed; right:3.4vw; bottom:5vh; color:#fff5df; z-index:3; font:500 14px/1.45 'DM Sans Variable', sans-serif; font-variant-numeric:tabular-nums; }
	.meter { background:#06111ce8; padding:14px 19px; border:1px solid #ffdb943d; border-radius:28px; box-shadow:0 4px 25px #0003; }
	.line,.row { display:flex; gap:10px; align-items:center; }
	strong { font-weight:600; }
	span { color:#dfdcd3; font-size:12px; margin-left:auto; padding-left:10px; white-space:nowrap; }
	svg,b { color:#ffd48d; flex:none; }
	button { background:none; color:#ffda90; border:none; font:inherit; cursor:pointer; text-decoration:underline; }
	progress { display:block; width:100%; height:3px; border:0; appearance:none; margin:10px 0 1px; background:#ffffff24; }
	progress::-webkit-progress-bar { background:transparent; }
	progress::-webkit-progress-value { background:#ffc76d; transition:width .15s; }
	progress::-moz-progress-bar { background:#ffc76d; }
	.full { inset:0; z-index:45; display:grid; align-items:center; overflow:auto; background:linear-gradient(90deg,#030c17ef, #061121a6 38%,transparent 75%), #06121e url('/dusk.webp') center/cover; }
	.full .meter { margin:5vh 0 5vh 9vw; width:min(415px,82vw); padding:0; box-shadow:none; background:none; border:none; }
	h2 { font:800 clamp(48px,6vw,80px)/1 Cinzel,serif; letter-spacing:-.04em; margin:18px 0 38px; text-transform:uppercase; }
	.full progress { margin:14px 0 23px; height:4px; }
	@media(prefers-reduced-motion:no-preference) {
		.busy progress { animation:pulse 1.6s ease-in-out infinite alternate; }
		@keyframes pulse { to { opacity:.45; } }
	}
	.row { font-size:14px; color:#ebe9de; padding:8px 0; }
	.done b { color:#a6dec0; }
	@media(max-width:740px) {
		section:not(.full) { position:relative; bottom:auto; right:auto; justify-self:center; width:fit-content; max-width:92vw; margin:0 auto 24px; font-size:12px; }
		.line { gap:7px; flex-wrap:wrap; }
		span { font-size:11px; padding:0; }
		.full { background-position:66% center; background-image:linear-gradient(#060d18a6,#030d19ef),url('/dusk.webp'); }
	}
</style>
