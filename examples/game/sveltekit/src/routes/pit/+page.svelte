<script lang="ts">
 import { onMount } from 'svelte';
 import { beforeNavigate } from '$app/navigation';
 import { gameTicketSource } from '@hops-ops/distributed/sveltekit/game';
 import { AIRFIELD_ZONE } from '#mobpit';
 import { setPitHost } from '$arena/mobpit/host.ts';
 import Transfer from '$lib/Transfer.svelte';
 import { takeEntry, transfer } from '$lib/entry.svelte.ts';
 import { rendererScript } from '$arena/mobpit/renderer-assets.ts';
 import '$arena/shared/style.css';
 import '$arena/mobpit/style.css';
 import MyStats from '$lib/pit/MyStats.svelte';
 import Leaderboard from '$lib/pit/Leaderboard.svelte';

 let { data } = $props();
 const city = { market: '/pit?city=1', entrance: '/pit?city=0' };
 const atField = $derived(data.zone === AIRFIELD_ZONE);
 let statsOpen = $state(false);
 let failure = $state('');
 let stage = $state('Loading the game');

 // The renderer owns its canvas and input handlers for the document lifetime.
 beforeNavigate(({ to, willUnload, cancel }) => {
  if (to && !willUnload) {
   cancel();
   location.assign(to.url);
  }
 });

 onMount(() => {
  let renderer: { stop(): void } | undefined;
  let disposed = false;
  async function enter() {
   const entry = await takeEntry();
   if (disposed) return;
   stage = 'Starting the renderer';
   setPitHost({
    entry,
    stage: message => { stage = message; },
    paused: () => statsOpen,
    fail: message => { failure = message; },
    zone: data.zone,
    training: true,
    city,
    contentVersion: data.contentVersion,
    roomOrigin: data.roomsUrls[0].replace(/^ws/, 'http'),
    principal: data.principal,
    name: data.session?.user?.name ?? data.principal,
    ticket: gameTicketSource(),
    url: zone => `${data.roomsUrls[0]}/zones/${encodeURIComponent(zone)}`,
    liveVersion: async () => (await (await fetch('/api/game/content')).json()).version
   });
   renderer = await import('$arena/mobpit/webgpu.ts');
   if (disposed) renderer.stop();
  }
  if (!('gpu' in navigator) || !import.meta.env.MOBPIT_RENDERER) {
   failure = !('gpu' in navigator)
    ? 'Mob Pit requires WebGPU. Open it in a WebGPU-enabled browser.'
    : 'Mob Pit renderer assets are missing. Rebuild the renderer before starting the app.';
   return;
  }
  void enter().catch(error => {
   // Transfer handles download failures with a file-specific retry.
   if (disposed || transfer.error) return;
   console.error('Mob Pit could not start', error);
   failure = 'The renderer could not load. Reload to retry.';
  });
  return () => {
   disposed = true;
   renderer?.stop();
  };
 });
</script>

<svelte:head>
 <title>Mob Pit</title>
  <link rel="preload" as="image" href="/dusk.webp" />
  <link rel="modulepreload" href={rendererScript} />
</svelte:head>

<div class="stage"><canvas id="stage"></canvas></div>
<p id="webgpu-status" class="webgpu-status" hidden></p>
{#if failure}
 <p class="webgpu-status" role="alert">{failure}</p>
{:else if stage}
 <Transfer full {stage}/>
{/if}

<details class="player-data" class:airfield={atField} bind:open={statsOpen}>
 <summary>Player stats</summary>
 {#if atField}
  <a href="/pit?airfield=0" data-sveltekit-reload>Return to Mob Pit</a>
  <p>Hold F at a pilot door, start with R and switch cameras with V. Land and stop before holding F to get out.</p>
 {:else}
  {#if data.city}
   <a href={city.entrance} data-sveltekit-reload>Return to entrance</a>
   <p>Coppercross · Press M for the street map. Find the red car north of the crossroads and press F beside it.</p>
   <p>With empty hands, tap Tab to focus on a pedestrian. J strikes and L grabs. After a grab, hold W and tap K to slam.</p>
  {:else}
   <a href={city.market} data-sveltekit-reload>Visit Coppercross</a>
  {/if}
  <a href="/pit?airfield=1" data-sveltekit-reload>Fly at Kestrel Sound</a>
 {/if}
 {#if !atField}
  <p>Draw a firearm with 1–5. With a firearm drawn, L opens the loadout. I shows the controls. H holsters.</p>
  <p>U opens equipment. Hold Space to chain strikes, Shift to guard or parry, and E to dodge. Hold Q to fly with Skyweave.</p>
  <p>With weapons holstered, press Z or click the left stick (L3) to blast the ground ahead. Dig a tunnel with Shift + X or LT + L3. Press Shift + Z for a demolition charge. Switch to first person with V to aim.</p>
 {/if}
 <MyStats />
 <Leaderboard me={data.principal} initial={data.board} />
</details>

<style>
 .player-data { position: fixed; bottom: 12px; right: 12px; z-index: 10; padding: 8px 12px; background: var(--panel); border-radius: 6px; }
 :global(.habitat-hidden) .player-data:not([open]) { display: none; }
 @media (min-width: 1121px) {
  :global(.habitat-play) .player-data { bottom: 64px; right: 30px; }
 }
 :global(body.fp-active) .player-data { bottom: auto; top: 12px; }
 .player-data[open] { max-height: calc(100dvh - 24px); overflow: auto; }
 .player-data.airfield { bottom: auto; top: 93px; max-height: calc(100vh - 125px); overflow: auto; }
 .player-data a { display: block; margin-top: 6px; }
 :global(body.fp-active) .player-data { bottom: auto; top: 12px; }
 .player-data[open] { max-height: calc(100dvh - 24px); overflow: auto; }
 .player-data p { max-width: 32ch; }
 summary { cursor: pointer; }
 a { color: #ffd166; }
</style>
