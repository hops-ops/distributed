<script lang="ts">
	import { watchZones, type WatchState } from '@hops-ops/distributed/game';
	import { gameTicketSource, useGame } from '@hops-ops/distributed/sveltekit/game';
	import { CONTENT_PACKS, createMobpitClient, EVENTS, GATE_ROOM, PIT_WORLD, WEATHER, type StaleEvent } from '$lib/generated/mobpit/index.ts';
	import type { FreezeMessage } from '@hops-ops/distributed/game';
	import Leaderboard from '$lib/pit/Leaderboard.svelte';
	import MyStats from '$lib/pit/MyStats.svelte';
	import Rooms from '$lib/pit/Rooms.svelte';
	import Events from '$lib/pit/Events.svelte';
	import PitMenu from '$lib/pit/PitMenu.svelte';
	import CommunityHud from '$lib/community/CommunityHud.svelte';
	import { neighbourRooms, pitHandoffFrame, startPitLoop, startProximityWake } from '$lib/pit/loop';

	let { data } = $props();

	// Client built on mount (browser only), joins the server-chosen room,
	// closed on navigation. Tickets come from /api/game/ticket (session).
	// Rooms are celld objects: any entry point reaches any room (celld
	// forwards); the page rotates over the entry points it was given.
	let entry = 0;
	const game = useGame(
		() => {
			const typed = createMobpitClient({
				url: (zone) => `${data.roomsUrls[entry++ % data.roomsUrls.length]}/zones/${encodeURIComponent(zone)}`,
				ticket: gameTicketSource(),
				pingIntervalMs: 500,
				handoffRecovery: 'rejoin-source',
				inputDtMs: 1000 / 30,
				// One continuous world: keep predicting through doorways.
				prediction: { handoffFrame: pitHandoffFrame },
				// Live content: start on the world's version; a room that
				// requires a reload names the version (else ask the server).
				contentVersion: data.contentVersion,
				reloadContent: async (request) =>
					request.version ?? ((await (await fetch('/api/game/content')).json()) as { version: string }).version
			});
			// A Resume with a new version: the packs are built in, so patch
			// live (the room records it; no reload round trip).
			typed.client.on('resume', (zone, message) => {
				if (zone === typed.client.authority?.zoneId && message.version !== typed.client.contentVersion) {
					typed.client.setContentVersion(message.version);
				}
			});
			// The predicted step's context is the room (its seeded obstacles).
			let seed = PIT_WORLD.defaultSeed;
			const setRoom = () => {
				const m = /^pit\.(-?\d+)\.(-?\d+)$/.exec(typed.client.authority?.zoneId ?? '');
				if (m !== null) typed.prediction?.setContext({ seed, x: Number(m[1]), y: Number(m[2]) });
			};
			typed.client.on('authority', setRoom);
			typed.on('hello', (h) => {
				seed = h.seed;
				setRoom();
			});
			return typed;
		},
		{ zone: () => data.zone, events: EVENTS }
	);
	const hello = game.latest('hello');
	// The tiers above the own room (hood, borough, city); neighbours' are ignored.
	let world = $state<import('$lib/generated/mobpit/index.ts').WorldTiers | undefined>();
	game.on('world', (w, zoneId) => {
		if (zoneId === game.zone) world = w;
	});
	game.on('bossDown', (b, zoneId) => {
		if (zoneId === game.zone) toast(`${b.by} felled the boss — the hood is now tier ${b.hoodTier}`);
	});
	const saved = game.events('saved', { limit: 20 });
	// Your kills not settled yet. Entity ids are per room, so only kills in
	// your own room can be yours (the rooms next door are watched too).
	let mine = $state<string[]>([]);
	game.on('kill', (k, zoneId) => {
		if (zoneId === game.zone && k.killer === hello.current?.entity) mine = [k.key, ...mine].slice(0, 20);
	});
	game.on('hello', (h) => {
		game.client?.setControlledEntity(h.entity);
		if (h.restored) toast(`pit.${h.roomX}.${h.roomY}: restored from hibernation (${h.roomKills} kills here so far)`);
	});

	// ---- live content: freeze overlay with the change notes, pack, staleness ----
	let frozen = $state<FreezeMessage | undefined>();
	// Both follow the client (its version) and the room (Welcome / Resume).
	let contentVersion = $state('');
	let worldVersion = $state('');
	let staleNotice = $state<StaleEvent | undefined>();
	const packName = (version: string) => CONTENT_PACKS.find((p) => p.version === version)?.name ?? version;
	const pack = $derived(CONTENT_PACKS.find((p) => p.version === contentVersion) ?? CONTENT_PACKS[0]!);
	$effect(() => {
		const client = game.client;
		if (client === undefined) return;
		contentVersion = client.contentVersion;
		worldVersion = data.contentVersion;
		const offs = [
			client.on('freeze', (zone, message) => {
				if (zone === client.authority?.zoneId) frozen = message;
			}),
			client.on('resume', (zone, message) => {
				if (zone !== client.authority?.zoneId) return;
				frozen = undefined;
				worldVersion = message.version;
				toast(`World updated to ${packName(message.version)}${message.notes ? ` — ${message.notes}` : ''}`);
			}),
			client.on('authority', (_zone, welcome) => {
				worldVersion = welcome.contentVersion;
				staleNotice = undefined;
				if (!client.authority?.connection.frozen) frozen = undefined;
			})
		];
		const timer = setInterval(() => (contentVersion = client.contentVersion), 250);
		return () => {
			clearInterval(timer);
			for (const off of offs) off();
		};
	});
	game.on('stale', (notice, zoneId) => {
		if (zoneId === game.zone) staleNotice = notice;
	});
	// Dev admin: roll a pack out to every room (dev sign-in only).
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

	// Toasts (room restores, sleeps).
	let toasts = $state<{ id: number; text: string }[]>([]);
	let toastSeq = 0;
	function toast(text: string) {
		const id = ++toastSeq;
		toasts = [...toasts, { id, text }];
		setTimeout(() => (toasts = toasts.filter((t) => t.id !== id)), 6000);
	}

	// Debug overlay: the room object's own view (which celld node runs it —
	// celld decides; this only shows it).
	let debug = $state(false);
	type RoomInfo = { zone: string; node: string; isolate: string; activation: string; wakes: number; restored: boolean; players: number; hz: number; lateMs: { p50: number; p99: number } };
	let info = $state<RoomInfo | undefined>();
	$effect(() => {
		const zone = game.zone;
		if (!debug || zone === undefined) return;
		const http = (data.roomsUrls[0] ?? '').replace(/^ws/, 'http');
		let stop = false;
		const poll = async () => {
			while (!stop) {
				try {
					info = await (await fetch(`${http}/zones/${encodeURIComponent(zone)}/info`)).json();
				} catch {
					// the room's node is moving; keep the last view
				}
				await new Promise((r) => setTimeout(r, 1000));
			}
		};
		void poll();
		return () => (stop = true);
	});

	let menuOpen = $state(false);
	let panel = $state('Controls');
	let hp = $state<number>();
	const samples = ['Party', 'Match', 'Trade', 'Inventory', 'Mail'];
	const controls = [['WASD', 'Move'], ['Space', 'Strike'], ['E', 'Dash'], ['Q', 'Jump'], ['R', 'Shoot'], ['M', 'Menu']];
	let canvas = $state<HTMLCanvasElement>();
	let autoHunt = $state(false);
	let ghost = $state(false);
	let predict = $state(true);
	let firstPerson = $state(false);
	let compensated = $state(true);
	$effect(() => {
		const client = game.client;
		if (client === undefined || canvas === undefined) return;
		return startPitLoop(canvas, {
			client,
			hello: () => hello.current,
			blockInput: () => menuOpen,
			onHealth: (value) => (hp = value),
			autoHunt: () => autoHunt,
			ghost: () => ghost,
			world: () => world,
			firstPerson: () => firstPerson,
			compensated: () => compensated,
			tint: () => pack.tint,
			near: () => nearRooms
		});
	});
	$effect(() => game.client?.setPredictionEnabled(predict));

	// Network panel: prediction / reconciliation readout and the rooms'
	// network simulation (dev only: every room on celld delays its sockets).
	let net = $state({ pending: 0, ack: 0, corrections: 0, last: 0 });
	$effect(() => {
		const client = game.client;
		if (client === undefined) return;
		let corrections = 0;
		let last = 0;
		const off = client.on('correction', (c) => {
			corrections += 1;
			last = Math.hypot(c.errors.x ?? 0, c.errors.y ?? 0);
		});
		const timer = setInterval(() => {
			const p = client.predictor;
			net = { pending: p?.pending.length ?? 0, ack: p?.lastAck ?? 0, corrections, last };
		}, 250);
		return () => {
			clearInterval(timer);
			off();
		};
	});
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

	// Kills the zone reported that the cell has not acknowledged yet.
	const unsaved = $derived(mine.filter((key) => !saved.items.some((s) => s.key === key)).length);

	// The 8 rooms next door, watched as passive observers: their mobs are
	// drawn, a sleeping room is not woken (it shows nothing) — unless you
	// walk up to its doorway: "Wake rooms in reach" (N, on by default,
	// remembered) keeps the doorway rooms in reach awake.
	const WAKE_KEY = 'game-demos.mobpit.wake';
	let wakeRooms = $state(
		(() => {
			try {
				return typeof localStorage === 'undefined' || localStorage.getItem(WAKE_KEY) !== 'off';
			} catch {
				return true;
			}
		})()
	);
	$effect(() => {
		const on = wakeRooms;
		try {
			localStorage.setItem(WAKE_KEY, on ? 'on' : 'off');
		} catch {
			// Not remembered (private mode); still applied.
		}
	});
	$effect(() => {
		const toggle = (e: KeyboardEvent) => {
			// Not while typing (a focused checkbox still lets N through).
			const target = e.target as HTMLInputElement | null;
			const typing = target?.tagName === 'TEXTAREA' || (target?.tagName === 'INPUT' && target.type !== 'checkbox');
			if (menuOpen || e.code !== 'KeyN' || e.repeat || typing) return;
			wakeRooms = !wakeRooms;
		};
		window.addEventListener('keydown', toggle);
		return () => window.removeEventListener('keydown', toggle);
	});
	let nearRooms = $state<string[]>([]);
	let around = $state<Record<string, WatchState>>({});
	$effect(() => {
		const client = game.client;
		if (client === undefined) return;
		const watch = watchZones(client, neighbourRooms);
		const timer = setInterval(() => (around = Object.fromEntries(watch.states())), 500);
		const stopWake = startProximityWake(
			client,
			watch,
			() => wakeRooms,
			(near) => (nearRooms = [...near]),
			() => hello.current?.seed
		);
		return () => {
			stopWake();
			clearInterval(timer);
			watch.stop();
		};
	});
	const watching = $derived(Object.values(around).filter((s) => s === 'watching').length);
	const asleep = $derived(Object.values(around).filter((s) => s === 'asleep').length);
</script>

<main>
	<canvas bind:this={canvas} tabindex="-1" aria-label="Mob Pit arena"></canvas>
	<div class="vitals">
		<svg viewBox="0 0 32 36" aria-hidden="true">
			<path fill="#ffcb72" d="m16 0 15 6-2 18-13 12L3 24 1 6z"/>
			<path fill="#171e26" d="m16 4 11 5-2 13-9 9-9-9L5 9z"/>
			<path fill="#ffcb72" d="m16 7 3 5-1 7h4v2h-5v4h-2v-4h-5v-2h4l-1-7z"/>
		</svg>
		<div class="identity">
			<div><strong data-testid="user">{data.session?.user?.name ?? data.principal}</strong><small>{hp ?? '–'} HP</small></div>
			<div class="meter"><div class:low={(hp ?? 100) < 30} style:width="{hp ?? 0}%"></div></div>
		</div>
	</div>
	<div class="location">
		<span class:connected={game.status === 'open'}></span>
		<b data-testid="zone">{game.zone ?? 'Joining'}</b>
		{#if autoHunt}<small>Auto-hunt</small>{/if}
	</div>
	{#if game.error || data.gqlError}
		<div class="error" role="alert" data-testid={game.error ? 'error' : 'gql-error'}>{game.error || data.gqlError}</div>
	{:else if game.status !== 'open'}
		<div class="connecting">{game.status}…</div>
	{/if}
	<div class="hints" aria-hidden="true">
		{#each controls as [key, action]}<span><kbd>{key}</kbd> {action}</span>{/each}
	</div>
	<PitMenu bind:open={menuOpen} bind:panel onresume={() => canvas?.focus()}>
		<section hidden={!samples.includes(panel)} data-testid="community">
			<small>Local demo · Sample data resets on reload. Other players won’t see changes.</small>
			<CommunityHud principal={data.principal} displayName={data.session?.user?.name ?? data.principal} {panel} />
		</section>
		<section hidden={panel !== 'Controls'} data-testid="hud">
			{#each controls as [key, action]}<div class="binding">{action}<kbd>{key}</kbd></div>{/each}
			<small>Aim with the mouse. Click to shoot. Walk through a glowing gap to enter the next room.</small>
			<label><input type="checkbox" bind:checked={autoHunt} data-testid="autohunt" /> Auto-hunt</label>
		</section>
		<section hidden={panel !== 'Controls'} data-testid="ranged">
			<h2>Bow</h2>
			<label><input type="checkbox" bind:checked={firstPerson} data-testid="first-person" /> Rotate view with aim</label>
			<label><input type="checkbox" bind:checked={compensated} data-testid="compensated" /> Lag compensation</label>
			<small>In rotating view, click to lock the pointer. Yellow marks your shot prediction. Green or red shows the server result.</small>
		</section>
		<section hidden={panel !== 'Content'} data-testid="content-panel">
			<h2>World updates</h2>
			<div>pack <b data-testid="content" data-version={contentVersion}>{pack.name}</b> · world <b data-testid="world-content">{packName(worldVersion)}</b></div>
			{#if contentVersion !== worldVersion}
				<div class="stale" data-testid="stale">Your client runs {pack.name}; only the entrance ({GATE_ROOM}) lets you through — it updates you.{staleNotice ? ' (that doorway is closed to you)' : ''}</div>
			{/if}
			{#if adminOk}
				<input aria-label="Change notes" placeholder="change notes (default: the pack's)" bind:value={rolloutNotes} data-testid="rollout-notes" />
				{#each CONTENT_PACKS as p (p.version)}
					<button onclick={() => rollout(p.version)} data-testid="rollout-{p.version || 'classic'}">Roll out {p.name}</button>
				{/each}
				<small data-testid="rollout-status">{rolloutStatus}</small>
			{/if}
		</section>
		<section hidden={panel !== 'World'} data-testid="world">
			<h2>Current borough</h2>
			{#if world}
				<div>hood <b>{world.hoodX},{world.hoodY}</b> · tier <b data-testid="hood-tier">{world.hoodTier}</b> · boss <b data-testid="boss">{world.bossDown ? `down (${world.lastBy})` : 'standing'}</b></div>
				<div>borough <b>{world.boroughX},{world.boroughY}</b> · <b data-testid="weather">{WEATHER[world.weather]}</b> · {world.boroughBossesDown}/9 bosses down</div>
				<div data-testid="banner">{world.banner}</div>
				{#if world.event}
					<div class="event" data-testid="world-event">{world.event} in this borough</div>
				{/if}
			{:else}
				<div>…</div>
			{/if}
		</section>
		<section hidden={panel !== 'World'} data-testid="world-events">
			<h2>World events</h2>
			<!-- The boroughs read model (mobpit-service): SSR, then @live. -->
			<Events />
		</section>
		<section hidden={panel !== 'Network'} data-testid="network">
			<div>Connection <b data-testid="status">{game.status}</b> · <b data-testid="rtt">{game.rttMs ?? '–'}</b> ms</div>
			<div>Prediction <b data-testid="prediction">{game.predictionReady ? 'wasm' : 'loading'}</b></div>
			<label><input type="checkbox" bind:checked={predict} data-testid="predict" /> client prediction</label>
			<label><input type="checkbox" bind:checked={ghost} data-testid="ghost" /> server ghost</label>
			<div>pending inputs <b data-testid="pending">{net.pending}</b> · ack <b>{net.ack}</b></div>
			<div>corrections <b data-testid="corrections">{net.corrections}</b> (last {net.last.toFixed(3)} m)</div>
			<div>interest ring <b>{hello.current?.viewRadius ?? '–'}</b> m</div>
			<div>next door <b data-testid="watching">{watching}</b> watched · <b data-testid="asleep">{asleep}</b> asleep</div>
			<label><input type="checkbox" bind:checked={wakeRooms} data-testid="wake" /> wake rooms in reach (N)</label>
			<div>kept awake <b data-testid="near" data-rooms={nearRooms.join(' ')}>{wakeRooms ? nearRooms.join(', ') || 'none in reach' : 'off'}</b></div>
			<label>latency <input type="range" min="0" max="300" step="5" bind:value={sim.latencyMs} oninput={pushSim} data-testid="latency" /> {sim.latencyMs} ms</label>
			<label>jitter <input type="range" min="0" max="100" step="1" bind:value={sim.jitterMs} oninput={pushSim} /> {sim.jitterMs} ms</label>
			<label>loss <input type="range" min="0" max="0.2" step="0.01" bind:value={sim.loss} oninput={pushSim} /> {Math.round(sim.loss * 100)}%</label>
			<small data-testid="netsim-status">{simStatus}</small>
		</section>
		<section hidden={panel !== 'World'} data-testid="rooms">
			<h2>Rooms</h2>
			<!-- The zone status read model (mobpit-service zone_activities): SSR, then @live. -->
			<Rooms here={game.zone} {debug} near={nearRooms} ontoast={toast} />
			<label><input type="checkbox" bind:checked={debug} data-testid="debug" /> debug overlay</label>
			{#if debug && info && info.zone === game.zone}
				<div class="debug" data-testid="overlay" data-node={info.node}>
					celld object {info.zone}<br />
					node <b data-testid="node">{info.node || 'unknown'}</b> · isolate {info.isolate}<br />
					activation {info.activation} · wakes {info.wakes} · {info.restored ? 'restored' : 'fresh'}<br />
					{info.hz} Hz · late p50 {info.lateMs.p50.toFixed(1)} / p99 {info.lateMs.p99.toFixed(1)} ms
				</div>
			{/if}
		</section>
		<section hidden={panel !== 'Scores'} data-testid="settled">
			<h2>Your progress</h2>
			<!-- Settled progress: mobpit-service's player_stats read model
			     (projected from the Crawler cells' domain events): SSR, then @live. -->
			<MyStats />
			<div>saving <b data-testid="unsaved">{unsaved}</b></div>
			<h2>Top players</h2>
			<Leaderboard me={data.principal} initial={data.board} />
			{#each saved.items.slice(0, 3) as s (s.key)}
				<div class="saved">+{s.xp} XP saved ✓ <small>{s.waitedMs} ms</small></div>
			{/each}
		</section>
	</PitMenu>
</main>
{#if frozen}
	<div class="frozen" data-testid="frozen">
		<b>SYSTEM: an administrator has paused the world to update it to {packName(frozen.version)}.</b><br />{frozen.notes}
	</div>
{/if}
<div class="toasts" data-testid="toasts">
	{#each toasts as t (t.id)}<div class="toast">{t.text}</div>{/each}
</div>

<style>
	main {
		--edge: clamp(0.8rem, 2vw, 1.6rem);
		--gold: #ffcb72;
		--dui-accent: var(--gold);
		--dui-surface: #172630;
		--dui-surface-2: #20333e;
		--dui-border: #344651;
		--dui-muted: #acbec7;
		position: fixed; inset: 0; overflow: hidden; background: #0c141e; color: #f2f8fa;
	}
	canvas { display: block; width: 100%; height: 100%; outline: none; cursor: crosshair; }
	.vitals, .location, .hints { position: absolute; display: flex; align-items: center; pointer-events: none; }
	.vitals { left: var(--edge); top: var(--edge); gap: 0.7rem; background: #0b151eef; border: 1px solid #3a4a53; padding: 0.65rem 0.9rem; border-radius: 6px; }
	.vitals svg { width: 30px; }
	.identity { width: clamp(8rem, 12vw, 12rem); }
	.identity > div:first-child { display: flex; align-items: baseline; justify-content: space-between; gap: 0.5rem; }
	.identity strong { overflow: hidden; text-overflow: ellipsis; }
	.identity small { white-space: nowrap; color: #9df3cd; font: 600 0.72rem monospace; }
	.meter { margin-top: 0.4rem; background: #394753; height: 5px; transform: skew(-20deg); }
	.meter div { background: #6ce2b4; height: 100%; transition: width 150ms; }
	.meter .low { background: #ff7674; }
	.location, .hints, .error, .connecting, .toasts { left: 50%; transform: translateX(-50%); }
	.location { top: var(--edge); padding: 0.55rem 0.9rem; gap: 0.6rem; font: 0.8rem monospace; letter-spacing: 0.07em; text-transform: uppercase; background: #08131ec9; border-radius: 4px; }
	.location span { width: 6px; height: 6px; border-radius: 50%; background: var(--gold); }
	.location .connected { background: #6ce2b4; box-shadow: 0 0 8px #6ce2b4; }
	.hints { bottom: var(--edge); gap: 1.25rem; padding: 0.7rem 1.1rem; border-radius: 6px; background: #09121de0; color: #c1d1da; font-size: 0.78rem; }
	.hints span { white-space: nowrap; }
	kbd { display: inline-block; color: #f4f6fb; font: 600 0.72rem monospace; text-align: center; padding: 0.18rem 0.35rem; min-width: 0.7rem; background: #202d38; border: 1px solid #455561; border-bottom-width: 2px; border-radius: 4px; margin-right: 0.2rem; }
	.binding { display: flex; justify-content: space-between; padding-bottom: 0.42rem; border-bottom: 1px solid #283a45; }
	section:not([hidden]) { display: grid; gap: 0.65rem; overflow-wrap: anywhere; }
	section:not([hidden]) ~ section:not([hidden]) { margin-top: 1.5rem; }
	section label { display: flex; gap: 0.5rem; align-items: center; cursor: pointer; }
	section input { accent-color: var(--gold); }
	section input[type=range] { min-width: 0; flex: 1; }
	section input[placeholder], section button { font: inherit; color: inherit; background: #1c2f3a; border: 1px solid #374f5b; padding: 0.65rem; border-radius: 4px; }
	section button { cursor: pointer; }
	section button:hover { border-color: var(--gold); }
	section :global(h2), section :global(h3) { font-size: 1rem; margin: 0.2rem 0; }
	section small, .debug { color: #a9bdc8; font-size: 0.82rem; }
	.debug { font-family: monospace; }
	.saved { color: #94e3bd; }
	.event, .stale { color: var(--gold); }
	.toasts, .error, .connecting { position: fixed; top: 5.5rem; display: grid; gap: 0.4rem; pointer-events: none; }
	.toast, .error, .connecting, .frozen { text-align: center; padding: 0.6rem 1rem; border-radius: 5px; background: #132432ec; color: #dcf0fa; }
	.error { color: #ff9894; z-index: 1; }
	.frozen { position: fixed; top: 40%; left: 50%; transform: translateX(-50%); max-width: 32rem; pointer-events: none; }
	@media (max-width: 680px), (max-height: 460px) {
		.hints { display: none; }
		.location { top: auto; bottom: var(--edge); }
		.vitals { padding: 0.5rem; }
		.vitals svg { width: 23px; }
		.toasts { width: 84vw; }
	}
</style>
