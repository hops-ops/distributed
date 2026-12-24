<script lang="ts">
 import { onMount } from 'svelte';
 import { gameTicketSource } from '@hops-ops/distributed/sveltekit/game';
 import { setWebGpuHost } from '$arena/mobpit/host.ts';
 import '$arena/shared/style.css';
 import '$arena/mobpit/style.css';
 import MyStats from '$lib/pit/MyStats.svelte';
 import Leaderboard from '$lib/pit/Leaderboard.svelte';

 let { data } = $props();
 let failure = $state('');

 onMount(() => {
  let renderer: typeof import('$arena/mobpit/webgpu.ts') | undefined;
  let disposed = false;
  setWebGpuHost({
   zone: data.zone,
   contentVersion: data.contentVersion,
   principal: data.principal,
   name: data.session?.user?.name ?? data.principal,
   ticket: gameTicketSource(),
   url: zone => `${data.roomsUrls[0]}/zones/${encodeURIComponent(zone)}`,
   liveVersion: async () => (await (await fetch('/api/game/content')).json()).version
  });
  void import('$arena/mobpit/webgpu.ts').then(module => {
   renderer = module;
   if (disposed) renderer.stop();
  }).catch(() => {
   failure = 'The WebGPU renderer could not load. Reload to retry.';
  });
  return () => {
   disposed = true;
   renderer?.stop();
  };
 });
</script>

<svelte:head><title>Mob Pit · WebGPU</title></svelte:head>

<div class="stage"><canvas id="stage"></canvas></div>
<p id="webgpu-status" class="webgpu-status" hidden></p>
{#if failure}<p class="webgpu-status" role="alert">{failure}</p>{/if}

<details class="player-data">
 <summary>Player stats</summary>
 <MyStats />
 <Leaderboard me={data.principal} initial={data.board} />
</details>

<style>
 .player-data { position: fixed; bottom: 12px; right: 12px; z-index: 10; padding: 8px 12px; background: var(--panel); border-radius: 6px; }
 summary { cursor: pointer; }
</style>
