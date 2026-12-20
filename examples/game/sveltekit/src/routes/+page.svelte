<script lang="ts">
	let { data } = $props();
</script>

<main>
	<section>
		<img src="/crest.svg" alt="" width="54" height="61" />
		<h1>Mob Pit</h1>
		{#if data.gqlError}<p role="alert" data-testid="gql-error">{data.gqlError}</p>{/if}
		{#if data.session?.user}
			<p>Signed in as <strong data-testid="user">{data.session.user.name}</strong></p>
			<a href="/pit" data-testid="enter">Enter the pit</a>
			<form method="POST" action="/signout"><button class="signout">Sign out</button></form>
		{:else}
			<form method="POST">
				<input type="hidden" name="providerId" value="dev" />
				<input type="hidden" name="redirectTo" value="/pit" />
				<label for="player">Player name</label>
				<input id="player" name="username" autocomplete="username" autocapitalize="none" required
					placeholder="alice" pattern="[a-z][a-z0-9_\-]{'{'}2,15{'}'}"
					title="3–16 lowercase letters, numbers, underscores or hyphens, starting with a letter" />
				<button data-testid="signin">Enter the pit</button>
				<small>Local game · Pick a name to join or resume.</small>
			</form>
		{/if}
	</section>
</main>

<style>
	main {
		min-height: 100dvh; display: grid; place-items: center;
		background: radial-gradient(ellipse at center, transparent 10%, #09121beb 75%),
			linear-gradient(#acdfff0d 1px, transparent 1px) center / 42px 42px,
			linear-gradient(90deg, #acdfff0d 1px, transparent 1px) center / 42px 42px, #132d30;
	}
	section { width: min(82vw, 21rem); text-align: center; padding: 2rem 0; }
	h1 { font-size: clamp(3rem, 12vw, 4.2rem); line-height: 1; font-weight: 950; letter-spacing: -0.04em; margin: 0.75rem 0 2rem; text-transform: uppercase; font-style: italic; }
	form { display: grid; gap: 0.65rem; }
	label { font-weight: 600; text-align: left; }
	button, input, a { box-sizing: border-box; display: block; width: 100%; border-radius: 5px; padding: 0.9rem; font: inherit; font-size: 1rem; }
	button, a { border: 0; background: #ffcb72; color: #10202a; font-weight: 750; cursor: pointer; text-decoration: none; }
	button:hover, a:hover { background: #ffdb9d; }
	input { border: 1px solid #476069; background: #0c141e; color: inherit; }
	small, .signout { color: #a8c0ca; background: none; font-size: 0.85rem; }
	.signout:hover { background: none; color: white; }
</style>
