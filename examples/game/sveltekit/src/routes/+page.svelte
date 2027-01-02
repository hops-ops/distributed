<script lang="ts">
	import { page } from '$app/state';
	import { enhance } from '$app/forms';
	import { registerDistributedReloadState } from '@hops-ops/distributed/sveltekit';
	import { onMount } from 'svelte';
	import { downloadEntry } from '$lib/entry.svelte.ts';
	import Transfer from '$lib/Transfer.svelte';
	import { BUNDLE_PATH } from '$arena/mobpit/avatars.ts';
	import { rendererScript, rendererWasm } from '$arena/mobpit/renderer-assets.ts';

	let { data } = $props();
	const city = $derived(page.url.searchParams.get('city'));
	const destination = $derived(city === '1' || city === '0' ? `/pit?city=${city}` : '/pit');
	const trip = $derived(city === '1' ? 'Visit Coppercross' : city === '0' ? 'Return to entrance' : '');
	let starting = $state(false);
	let name = $state('');
	onMount(() => {
		void downloadEntry().catch(() => { /* Transfer offers a retry. */ });
		if (!document.head.querySelector('meta[name="distributed-program"]')) return;
		return registerDistributedReloadState({
			key: 'mobpit.welcome',
			ready: () => !starting,
			scopeKey: () => data.session?.user ? 'signed-in' : 'visitor',
			state: [{
				key: 'player-name', fingerprint: 'v1',
				capture: () => name,
				restore: value => {
					if (!data.session?.user && !name && typeof value === 'string') name = value.slice(0, 16);
				}
			}]
		});
	});
</script>

<svelte:head>
	<title>Mob Pit</title>
	<link rel="preload" as="image" href="/dusk.webp" />
	<link rel="modulepreload" href={rendererScript} />
	<link rel="preload" as="fetch" href={rendererWasm} crossorigin="anonymous" />
	<link rel="preload" as="fetch" href={BUNDLE_PATH} crossorigin="anonymous" />
</svelte:head>

{#snippet arrow()}
	<svg viewBox="0 0 28 20" width="28" height="20" fill="none" stroke="currentColor" stroke-width="1.7" aria-hidden="true"><path d="M1 10h25m-8-8 8 8-8 8"/></svg>
{/snippet}

<main>
	<div class="gate" inert={starting}>
		<div class="crest"><img src="/compass.svg" width="72" height="72" alt=""/></div>
		<h1>Mob Pit</h1>
		{#if data.session?.user}
			<p>Welcome back, <strong>{data.session.user.name}</strong></p>
			<a class="play" href={destination} data-testid="enter" onclick={(e) => { if (!e.ctrlKey && !e.metaKey && !e.shiftKey) starting = true; }}>{trip || 'Enter the world'} {@render arrow()}</a>
			<form method="POST" action="/signout"><button class="link">Sign out</button></form>
		{:else}
			{#if trip}<p>{trip}</p>{/if}
			{#if data.devAuth || data.guestAuth}
				<form method="POST" use:enhance={() => {
					starting = true;
					return async ({ update }) => {
						try { await update(); } finally { starting = false; }
					};
				}}>
					<input type="hidden" name="providerId" value={data.devAuth ? 'dev' : 'guest'} />
					<input type="hidden" name="redirectTo" value={destination} />
					<label for="name">Player name</label>
					<div class="name">
						<svg width="22" height="22" viewBox="0 0 24 24" stroke="currentColor" stroke-width="1.6" fill="none" aria-hidden="true"><circle cx="12" cy="8" r="4"/><path d="M4 21v-2c0-6.5 16-6.5 16 0v2Z"/></svg>
						<input id="name" name="username" bind:value={name} autocomplete="nickname" autocapitalize="none" spellcheck="false" placeholder="Choose a name" required minlength="3" maxlength="16"
							pattern="[A-Za-z][A-Za-z0-9_\-]{'{'}2,15{'}'}" title="Start with a letter. Use 3–16 letters, numbers, hyphens or underscores." />
					</div>
					<button class="play" disabled={starting} data-testid="signin">Play as guest {@render arrow()}</button>
					<small>{data.devAuth ? 'Use the same name to pick up where you left off.' : 'Guest progress stays with this browser session.'}</small>
				</form>
			{/if}
			{#if data.oidcAuth}
				<form method="POST" onsubmit={() => starting = true}>
					<input type="hidden" name="providerId" value="oidc" />
					<input type="hidden" name="redirectTo" value={destination} />
					<button class="link" data-testid="signin-oidc">Sign in with your account</button>
				</form>
			{:else if !data.devAuth && !data.guestAuth}
				<p>Sign-in is unavailable.</p>
			{/if}
			{#if page.url.searchParams.has('error')}<p role="alert">Sign-in failed. Please try again.</p>{/if}
		{/if}
	</div>
	<Transfer full={starting} stage={starting ? 'Starting your session' : ''} />
</main>

<style>
	main { min-height:100svh; display:grid; align-items:center; overflow:auto; background:linear-gradient(90deg,#020b17a1,transparent 62%),#061523 url('/dusk.webp') center center/cover; color:#fff3d9; font:500 16px/1.45 'DM Sans Variable',sans-serif; }
	.gate { width:clamp(340px,30vw,460px); text-align:center; margin:7vh 0 10vh 9vw; }
	.crest { display:flex; align-items:center; gap:15px; justify-content:center; }
	.crest::before,.crest::after { content:''; width:27%; height:1px; background:linear-gradient(90deg,transparent,#f6be68); }
	.crest::after { transform:rotate(180deg); }
	h1 { font:800 clamp(69px,6.2vw,95px)/1.1 Cinzel,serif; letter-spacing:-.055em; text-transform:uppercase; white-space:nowrap; margin:14px 0 42px; color:#fff1cc; background:linear-gradient(#fffbe9 22%,#ffdda1 76%,#df9a4b); background-clip:text; -webkit-text-fill-color:transparent; filter:drop-shadow(0 3px 8px #0007); }
	form { margin:0; }
	label { display:block; text-align:left; text-transform:uppercase; font-size:12px; font-weight:750; letter-spacing:.17em; margin-bottom:10px; color:#ffdd9c; }
	.name { display:flex; align-items:center; position:relative; }
	.name svg { position:absolute; left:19px; color:#ecd19b; pointer-events:none; }
	input,.play { display:flex; box-sizing:border-box; width:100%; height:58px; border-radius:7px; font:inherit; }
	input { font-size:17px; color:#fff8e9; background:#06111de6; border:1px solid #ebc68385; padding:0 18px 0 54px; }
	input::placeholder { color:#adb2b9; }
	button { cursor:pointer; }
	.play { justify-content:center; align-items:center; gap:17px; margin:15px 0; position:relative; border:1px solid #ffdfa2; background:linear-gradient(175deg,#ffe1a1,#f8b654); color:#211709; font-weight:800; font-size:18px; text-decoration:none; box-shadow:0 6px 24px #08040160; transition:filter .2s; }
	.play:hover { filter:brightness(1.12); }
	.play svg { transition:transform .2s; }
	.play:hover svg { transform:translateX(4px); }
	:focus-visible { outline:2px solid #ffdf92; outline-offset:4px; }
	small { font-size:14px; color:#d5d9dd; text-shadow:0 1px 4px #000; }
	.link { color:#ffdd98; font:inherit; padding:10px; margin-top:15px; border:none; background:none; text-decoration:underline; text-underline-offset:5px; }
	p { font-size:18px; overflow-wrap:anywhere; }
	@media(max-aspect-ratio: 5/4) {
		main { background-position:60% center; background-image:linear-gradient(90deg,#020b17ef, #041123a6 40%,transparent 80%),url('/dusk.webp'); }
		.gate { margin-left:5vw; }
	}
	@media(max-width:740px), (max-aspect-ratio: 4/5) {
		main { grid-template-rows:1fr auto; background-position:69% center; background-image:linear-gradient(transparent 12%,#03102033 30%,#040e1aec 65%,#030d19 100%),url('/dusk.webp'); }
		.gate { width:min(86vw,380px); margin:clamp(105px,32svh,440px) auto 28px; align-self:end; }
		h1 { font-size:clamp(52px,16vw,78px); margin:7px 0 24px; }
		.crest img { height:48px; width:48px; }
		small { font-size:13px; }
	}
	@media(prefers-reduced-motion:no-preference) {
		.gate { animation:rise .65s ease-out; }
		@keyframes rise { from { transform:translateY(12px); opacity:0; } }
	}
</style>
