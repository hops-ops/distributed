<script lang="ts">
	import '../app.css';
	import '$lib/styles/chrome.css';
	import { browser } from '$app/environment';
	import { createReplicaDiagnostics } from '@hops-ops/distributed/replica';
	import { page } from '$app/state';
	import { reloadScope } from '$lib/session';
	import { onDestroy, untrack } from 'svelte';
	import type { Snippet } from 'svelte';
	import {
		createPageDataSessionSource,
		distributedReloadLifecycle,
		type SveltekitDistributedPageData,
		type SveltekitReplicaHydration
	} from '@hops-ops/distributed/sveltekit';
	import { DISTRIBUTED_BOUNDARY_OPERATIONS, provideDistributed } from '$distributed';

	import AuthRefresh from '$lib/components/shared/AuthRefresh.svelte';
	import Navbar from '$lib/components/shared/header/Navbar.svelte';

	import type { LayoutData } from './$types';

	let { data, children }: { data: LayoutData; children: Snippet } = $props();

	let updateFailed = $state(false);
	let outcomeUnknown = $state(false);
	let commandsReady = $state(false);
	// Anonymous sign-in forms must accept input before hydration.
	const commandsPaused = $derived(Boolean(data.session?.user) && !commandsReady);
	$effect(() => {
		const lifecycle = distributedReloadLifecycle();
		function refreshCommandReadiness() {
			try {
				lifecycle.assertDispatchOpen();
				commandsReady = true;
			} catch {
				commandsReady = false;
			}
		}
		refreshCommandReadiness();
		const timer = window.setInterval(refreshCommandReadiness, 100);
		return () => window.clearInterval(timer);
	});
	function retryUpdate() {
		updateFailed = false;
		distributedReloadLifecycle().retryUpdate?.();
	}
	function reportOutcomes(event: Event) {
		outcomeUnknown = (event as CustomEvent<{ state: string }[]>).detail.some(({ state }) =>
			!['succeeded', 'atomic', 'succeeded_pending_projection'].includes(state));
	}
	$effect(() => {
		const failed = () => { updateFailed = true; };
		window.addEventListener('distributed:update-failed', failed);
		window.addEventListener('distributed:command-outcomes', reportOutcomes);
		return () => {
			window.removeEventListener('distributed:update-failed', failed);
			window.removeEventListener('distributed:command-outcomes', reportOutcomes);
		};
	});
	const initialData = untrack(() => data);
	const pageData = createPageDataSessionSource<SveltekitDistributedPageData>(initialData);
	let appliedHydration: SveltekitReplicaHydration | undefined =
		initialData.distributed;
	let hydrationTimer: ReturnType<typeof setTimeout> | undefined;
	const lifecycleDemoState: { value: string } =
		browser && (globalThis as typeof globalThis & Record<string, unknown>)
			.__distributedReloadState !== undefined
			? (globalThis as typeof globalThis & Record<string, unknown>)
					.__distributedReloadState as { value: string }
			: { value: 'initial' };
	if (browser) {
		const diagnostics = globalThis as typeof globalThis & Record<string, unknown>;
		diagnostics.__distributedReloadState = lifecycleDemoState;
	}

	const replicaDiagnostics = browser && (globalThis as typeof globalThis & Record<string, unknown>).__captureReplicaDiagnostics === true
		? createReplicaDiagnostics() : undefined;
	if (replicaDiagnostics) {
		(globalThis as typeof globalThis & Record<string, unknown>).__replicaDiagnosticSnapshot = () => replicaDiagnostics.snapshot();
	}
	const client = provideDistributed({
		...(replicaDiagnostics ? { replica: { diagnostics: replicaDiagnostics } } : {}),
		boundaries: DISTRIBUTED_BOUNDARY_OPERATIONS,
		session: pageData.session,
		browser,
		reload: {
			scopeKey: () => reloadScope(data.session),
			state: [
				{
					key: 'e2e-ui.lifecycle-demo',
					fingerprint: 'v1',
					capture: () => lifecycleDemoState.value,
					restore: (value) => {
						if (typeof value === 'string') lifecycleDemoState.value = value;
					}
				}
			]
		},
		...(initialData.distributed !== undefined &&
		initialData.distributedAuthority !== undefined
			? {
					hydration: initialData.distributed,
					authority: initialData.distributedAuthority
				}
			: {})
	});

	function applyPageData(next: SveltekitDistributedPageData) {
		pageData.set(next);
		if (
			next.distributed === undefined ||
			next.distributedAuthority === undefined ||
			next.distributed === appliedHydration
		) {
			return;
		}

		appliedHydration = next.distributed;
		if (hydrationTimer !== undefined) clearTimeout(hydrationTimer);
		// Session listeners fence an old credential in the microtask queue.
		// Apply the separately-authorized navigation seed after that fence.
		// Same-scope hydrate merges into the warm replica (framework policy):
		// confirmed keys omitted from this route seed are retained.
		hydrationTimer = setTimeout(() => {
			hydrationTimer = undefined;
			client.hydrate(next.distributed!, next.distributedAuthority!);
		}, 0);
	}

	$effect(() => applyPageData(data));

	$effect(() => {
		if (!browser || !data.session?.user) return;
		const retention = client.retainLocation(
			{
				id: 'root-active-page',
				pathname: page.url.pathname,
				kind: 'page'
			},
			{
				search: page.url.searchParams,
				session: data.session,
				props: data
			}
		);
		return () => retention.release();
	});

	function prefetchLink(event: PointerEvent) {
		if (!browser || !data.session?.user) return;
		const target = event.target;
		if (!(target instanceof Element)) return;
		const anchor = target.closest('a[href]');
		if (!(anchor instanceof HTMLAnchorElement)) return;
		const targetUrl = new URL(anchor.href, page.url);
		if (targetUrl.origin !== page.url.origin) return;
		void client.prefetchLocation(targetUrl.pathname, {
			search: targetUrl.searchParams,
			session: data.session,
			props: data
		}).catch(() => undefined);
	}

	onDestroy(() => {
		if (hydrationTimer !== undefined) clearTimeout(hydrationTimer);
		client.destroy();
	});

</script>

<svelte:window onpointerover={prefetchLink} />
<!-- Refresh uses its seed as scope evidence; keep newer local command state. -->
<AuthRefresh onRefresh={(next) => pageData.set(next)} />
<Navbar />
<main>
	{#if updateFailed || outcomeUnknown}
		<aside role="alert">
			{#if updateFailed}
				Couldn’t update this tab. <button onclick={retryUpdate}>Retry update</button>
			{:else}
				An earlier action couldn’t be confirmed. Check its status before trying again.
				<button onclick={() => outcomeUnknown = false}>Dismiss</button>
			{/if}
		</aside>
	{/if}
	<fieldset class="command-content" disabled={commandsPaused} inert={commandsPaused} aria-busy={commandsPaused}>
		{@render children()}
	</fieldset>
</main>

<style>
	.command-content { display: contents; }
	aside {
		position: fixed;
		inset: auto 1rem 1rem;
		z-index: 1001;
		padding: 1rem;
		color: var(--wf-paper);
		background: var(--wf-ink);
		text-align: center;
	}
	aside button {
		color: inherit;
		text-decoration: underline;
		cursor: pointer;
	}
	main {
		position: relative;
		min-height: 100vh;
	}
</style>
