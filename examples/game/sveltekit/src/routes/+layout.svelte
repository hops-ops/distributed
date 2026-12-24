<script lang="ts">
	import { browser } from '$app/environment';
	import { page } from '$app/state';
	import { onDestroy, untrack } from 'svelte';
	import {
		createPageDataSessionSource,
		type SveltekitDistributedPageData,
		type SveltekitReplicaHydration
	} from '@hops-ops/distributed/sveltekit';
	import { DISTRIBUTED_BOUNDARY_OPERATIONS, provideDistributed } from '$distributed';

	let { data, children } = $props();

	// One `$distributed` client for this authorization lifecycle: SSR seed
	// first, then HTTP + the `@live` WebSocket straight to mobpit-service with
	// the session's Bearer (no cookies).
	const initial = untrack(() => data);
	const pageData = createPageDataSessionSource<SveltekitDistributedPageData>(initial);
	let applied: SveltekitReplicaHydration | undefined = initial.distributed;
	const client = provideDistributed({
		boundaries: DISTRIBUTED_BOUNDARY_OPERATIONS,
		session: pageData.session,
		browser,
		...(initial.graphqlUrl ? { url: initial.graphqlUrl } : {}),
		...(initial.distributed !== undefined && initial.distributedAuthority !== undefined
			? { hydration: initial.distributed, authority: initial.distributedAuthority }
			: {})
	});

	let hydrationTimer: ReturnType<typeof setTimeout> | undefined;
	$effect(() => {
		pageData.set(data);
		if (data.distributed === undefined || data.distributedAuthority === undefined || data.distributed === applied) return;
		applied = data.distributed;
		const seed = data.distributed;
		const authority = data.distributedAuthority;
		// Apply a navigation seed after the session fence (same-scope merge).
		if (hydrationTimer !== undefined) clearTimeout(hydrationTimer);
		hydrationTimer = setTimeout(() => client.hydrate(seed, authority), 0);
	});

	$effect(() => {
		if (!browser || !data.session?.user) return;
		const retained = client.retainLocation(
			{ id: 'active-page', pathname: page.url.pathname, kind: 'page' },
			{ search: page.url.searchParams, session: data.session, props: data }
		);
		return () => retained.release();
	});

	onDestroy(() => {
		if (hydrationTimer !== undefined) clearTimeout(hydrationTimer);
		client.destroy();
	});
</script>

{@render children()}

<style>
	:global(body) { margin: 0; background: #0c141e; color: #edf5f5; font: 14px/1.4 system-ui, sans-serif; }
</style>
