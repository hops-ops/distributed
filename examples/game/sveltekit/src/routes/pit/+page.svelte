<script lang="ts">
	import { onMount } from 'svelte';
	import { beforeNavigate } from '$app/navigation';
	import { gameTicketSource } from '@hops-ops/distributed/sveltekit/game';
	import { setPitHost } from '$arena/mobpit/host.ts';
	import type { MobPitClient } from '$arena/mobpit/client.ts';
	import '$arena/shared/style.css';
	import '$arena/mobpit/style.css';
	import { CONTENT_PACKS } from '#mobpit';
	import Leaderboard from '$lib/pit/Leaderboard.svelte';
	import MyStats from '$lib/pit/MyStats.svelte';
	import Rooms from '$lib/pit/Rooms.svelte';
	import Events from '$lib/pit/Events.svelte';
	import PitMenu from '$lib/pit/PitMenu.svelte';
	import CommunityHud from '$lib/community/CommunityHud.svelte';

	let { data } = $props();
	let canvas: HTMLCanvasElement;
	let controls: HTMLDivElement;
	let stats: HTMLDivElement;
	const rooms = new Map<string, { node: string; status: string; players: number }>();
	let gpuAvailable = $state(false);
	const bindings = [
		['WASD', 'Move'], ['Space', 'Strike'], ['R / Click', 'Fire laser'],
		['Q', 'Jump'], ['E', 'Dash'], ['V', 'First person'], ['M / Esc', 'Menu']
	];
	let menuOpen = $state(false);
	let panel = $state('Controls');
	let error = $state('');
	let renderer = $state('');
	let status = $state('connecting');
	let zone = $state('');
	let near = $state<string[]>([]);
	let pending = $state(0);
	let rtt = $state<number>();
	let world = $state<ReturnType<MobPitClient['world']>>();
	let content = $state<ReturnType<MobPitClient['content']>>();
	const samples = ['Party', 'Match', 'Trade', 'Inventory', 'Mail'];
	const packName = (version: string) => CONTENT_PACKS.find((p) => p.version === version)?.name ?? version;

	// The game owns the WebGPU/WebGL context, input and frame loop for the
	// document's lifetime. Leave through a full navigation, like the Vite pages.
	beforeNavigate(({ to, willUnload, cancel }) => {
		if (!willUnload && to) {
			cancel();
			location.assign(to.url);
		}
	});

	onMount(() => {
		let game: MobPitClient | undefined;
		let entry = 0;
		const attach = (pit: MobPitClient) => { game = pit; };
		const fail = (message: string) => { error = message; };
		setPitHost({
			zone: data.zone,
			contentVersion: data.contentVersion,
			roomOrigin: data.roomsUrls[0].replace(/^ws/, 'http'),
			rooms,
			stats,
			url: (room) => `${data.roomsUrls[entry++ % data.roomsUrls.length]}/zones/${encodeURIComponent(room)}`,
			ticket: gameTicketSource(),
			liveVersion: async () => (await (await fetch('/api/game/content')).json()).version,
			controls,
			paused: () => menuOpen,
			attach,
			fail
		});

		async function start() {
			const requested = new URL(location.href).searchParams.get('renderer');
			// Some browsers expose navigator.gpu without an available adapter.
			const gpu = (navigator as Navigator & { gpu?: { requestAdapter(): Promise<unknown> } }).gpu;
			gpuAvailable = Boolean(import.meta.env.MOBPIT_WEBGPU && await gpu?.requestAdapter().catch(() => null));
			renderer = requested === 'babylon' || !gpuAvailable ? 'babylon' : 'webgpu';
			if (renderer === 'webgpu') await import('$arena/mobpit/webgpu.ts');
			else await import('$arena/mobpit/main.ts');
		}
		void start().catch((e) => fail(String(e)));
		const timer = setInterval(() => {
			if (!game) return;
			const connection = game.client.authority?.connection;
			status = connection?.state ?? 'connecting';
			zone = game.room() ?? data.zone;
			near = [...game.near()];
			pending = game.unsaved.size;
			rtt = connection?.clock.synced ? Math.round(connection.clock.rtt) : undefined;
			content = game.content();
			world = game.world();
		}, 200);
		return () => {
			clearInterval(timer);
			clearTimeout(simTimer);
			game?.close();
		};
	});
	let adminOk = $state(false);
	let rolloutNotes = $state('');
	let rolloutStatus = $state('');
	$effect(() => {
		fetch('/api/dev/rollout')
			.then((r) => (adminOk = r.ok))
			.catch(() => (adminOk = false));
	});
	async function rollout(version: string) {
		rolloutStatus = 'rolling out…';
		const r = await fetch('/api/dev/rollout', {
			method: 'POST',
			headers: { 'content-type': 'application/json' },
			body: JSON.stringify({ version, notes: rolloutNotes || undefined })
		});
		rolloutStatus = r.ok ? `rolling out ${packName(version)}: every room freezes, then resumes on it` : `failed (${r.status}) ${await r.text()}`;
	}

	let sim = $state({ latencyMs: 0, jitterMs: 0, loss: 0 });
	let simStatus = $state('');
	$effect(() => {
		fetch('/api/dev/netsim')
			.then(async (r) => (r.ok ? (sim = await r.json()) : (simStatus = `dev routes off (${r.status})`)))
			.catch(() => (simStatus = 'unavailable'));
	});
	let simTimer: ReturnType<typeof setTimeout> | undefined;
	function pushSim() {
		clearTimeout(simTimer);
		simTimer = setTimeout(async () => {
			const r = await fetch('/api/dev/netsim', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(sim) });
			simStatus = r.ok ? 'applied to every room' : `failed (${r.status})`;
		}, 150);
	}

</script>

<svelte:head><title>Mob Pit</title></svelte:head>

<div class="stage">
	<canvas id="stage" data-renderer={renderer} bind:this={canvas} tabindex="-1" aria-label="Mob Pit arena"></canvas>
</div>
{#if error || data.gqlError}
	<div class="notice" role="alert">
		{error || data.gqlError}
		{#if renderer === 'webgpu'}<a data-sveltekit-reload href="/pit?renderer=babylon">Use Babylon</a>{/if}
	</div>
{:else if status !== 'open'}
	<div class="notice">Joining the pit…</div>
{/if}
<main>
	<PitMenu bind:open={menuOpen} bind:panel onresume={() => canvas.focus()}>
		<section hidden={!samples.includes(panel)} data-testid="community">
			<small>Local demo · Sample data resets on reload. Other players won’t see changes.</small>
			<CommunityHud principal={data.principal} displayName={data.session?.user?.name ?? data.principal} panel={menuOpen ? panel : ''} />
		</section>
		<section hidden={panel !== 'Controls'}>
			<div class="identity">
				<strong data-testid="user">{data.session?.user?.name ?? data.principal}</strong>
				<span data-testid="zone">{zone}</span>
				<span data-testid="status">{status}</span>
			</div>
			<div class="renderers">
				<a data-sveltekit-reload href="/pit?renderer=babylon" aria-current={renderer === 'babylon' ? 'page' : undefined}>Babylon</a>
				{#if gpuAvailable}
					<a data-sveltekit-reload href="/pit?renderer=webgpu" aria-current={renderer === 'webgpu' ? 'page' : undefined}>WebGPU</a>
				{/if}
			</div>
			<div class="bindings">
				{#each bindings as [key, label]}
					<div><span>{label}</span> <kbd>{key}</kbd></div>
				{/each}
			</div>
			<small>Drag to orbit. In first person, click to capture the mouse.</small>
			<div bind:this={controls}></div>
		</section>
		<section hidden={panel !== 'Scores'}>
			<h2>Your progress</h2>
			<MyStats />
			<div>Saving <b data-testid="unsaved">{pending}</b></div>
			<h2>Top players</h2>
			<Leaderboard me={data.principal} initial={data.board} />
		</section>
		<section hidden={panel !== 'World'}>
			<h2>Current borough</h2>
			{#if world}
				<div>Hood {world.hoodX},{world.hoodY} · Tier <b data-testid="hood-tier">{world.hoodTier}</b></div>
			{/if}
			<Events />
			<h2>Nearby rooms</h2>
			<Rooms here={zone} {near} onrooms={(rows) => {
				rooms.clear();
				for (const row of rows) rooms.set(row.zone_id, row);
			}} />
		</section>
		<section hidden={panel !== 'Network'}>
			<h2>Connection</h2>
			<div bind:this={stats} class="stats"></div>
			<h2>Simulate latency</h2>
			<p>Round trip <b data-testid="rtt">{rtt ?? '—'}</b> ms</p>
			<label>latency <input type="range" min="0" max="300" step="5" bind:value={sim.latencyMs} oninput={pushSim} data-testid="latency" /> {sim.latencyMs} ms</label>
			<label>jitter <input type="range" min="0" max="100" step="1" bind:value={sim.jitterMs} oninput={pushSim} /> {sim.jitterMs} ms</label>
			<label>loss <input type="range" min="0" max="0.2" step="0.01" bind:value={sim.loss} oninput={pushSim} /> {Math.round(sim.loss * 100)}%</label>
			<small data-testid="netsim-status">{simStatus}</small>
		</section>
		<section hidden={panel !== 'Content'}>
			<h2>World updates</h2>
			{#if content}
				<div>Pack <b data-testid="content" data-version={content.version}>{content.pack.name}</b> · World <b data-testid="world-content">{packName(content.worldVersion)}</b></div>
			{/if}
			{#if adminOk}
				<input aria-label="Change notes" placeholder="change notes (default: the pack's)" bind:value={rolloutNotes} data-testid="rollout-notes" />
				{#each CONTENT_PACKS as p (p.version)}
					<button onclick={() => rollout(p.version)} data-testid="rollout-{p.version || 'classic'}">Roll out {p.name}</button>
				{/each}
				<small data-testid="rollout-status">{rolloutStatus}</small>
			{/if}
		</section>
	</PitMenu>
</main>

<style>
	main { --edge: clamp(12px, 2vw, 24px); --gold: #ffcb72; font: 14px/1.45 system-ui, sans-serif; position: fixed; top: 0; right: 0; z-index: 10; }
	main :global(.trigger) { white-space: nowrap; }
	main :global(.hud) { position: static; background: none; width: auto; padding: 0; margin-top: 1rem; overflow: visible; }
	main :global(.hud h1) { display: none; }
	main :global(.hud .hint) { color: #c4d2de; }
	main :global(.hud .controls) { display: grid; gap: 0.35rem; margin: 1rem 0; }
	.bindings, .stats :global(dl) { display: grid; grid-template-columns: 1fr 1fr; gap: 0.55rem 1.4rem; }
	.bindings div { display: flex; justify-content: space-between; align-items: center; gap: 0.35rem; }
	.bindings kbd { background: #253541; padding: 0.2rem 0.45rem; border-radius: 4px; font: 600 12px monospace; }
	.stats :global(dl) { font: 12px/1.5 monospace; grid-template-columns: 1fr auto; overflow-wrap: anywhere; }
	.stats :global(dd) { margin: 0; text-align: right; }
	@media (max-width: 520px) { .bindings { grid-template-columns: 1fr; } }
	:global(.pit-facts) { display: none; }
	:global(.pit-xp) { width: min(460px, 45vw); }
	.identity, .renderers { display: flex; gap: 1rem; align-items: center; flex-wrap: wrap; margin-bottom: 0.8rem; }
	.identity span { color: #a9bfcc; font: 12px monospace; }
	a { color: #ffcb72; }
	a[aria-current] { color: white; text-decoration: none; }
	.notice { position: fixed; top: 25%; left: 50%; transform: translateX(-50%); z-index: 11; background: #101b24ed; padding: 1rem; }
	section > small { display: block; margin: 0.6rem 0 1rem; color: #bed0db; }
	h2 { font-size: 1.05rem; margin: 1rem 0 0.5rem; }
	label { display: block; margin: 0.75rem 0; }
	input, button { accent-color: #ffcb72; }
	button, input:not([type='range']) { color: inherit; background: #192c39; padding: 0.5rem; border: 1px solid #425966; border-radius: 4px; margin: 0.3rem 0; }
	@media (max-width: 740px) {
		:global(.pit-rooms) { display: none; }
		:global(.pit-xp) { width: calc(100% - 24px); }
	}
</style>
