<script lang="ts">
	import { onDestroy } from 'svelte';

	import { authorize, bindDomainStore } from '../runtime/bind.js';
	import { resolveUiClient } from '../runtime/context.js';
	import type { AccessState } from '../runtime/models.js';
	import { createOptimisticRuneStore } from '../runtime/rune-store.js';
	import type { UiClient } from '../runtime/types.js';

	let {
		client,
		state: initial
	}: {
		client?: UiClient;
		state?: AccessState;
	} = $props();

	const resolved = resolveUiClient(client);
	const live = createOptimisticRuneStore(
		bindDomainStore(
			resolved,
			'access',
			initial ?? {
				orgs: [],
				currentOrgId: null,
				members: [],
				features: {},
				roles: []
			}
		)
	);
	onDestroy(() => live.destroy());

	async function change(event: Event) {
		const select = event.currentTarget as HTMLSelectElement;
		const orgId = select.value;
		const result = await live.store.mutate(
			'access.switchOrg',
			{ orgId },
			(state) => ({ ...state, currentOrgId: orgId }),
			{ authorize: authorize(resolved) }
		);
		if (result.status !== 'succeeded') select.value = live.value.currentOrgId ?? '';
	}
</script>

<label class="dui dui-stack">
	Organization
	<select class="dui-select" value={live.value.currentOrgId ?? ''} onchange={change}>
		{#each live.value.orgs as org (org.id)}
			<option value={org.id}>{org.name} · {org.role}</option>
		{/each}
	</select>
	{#if live.error}<span class="dui-error" role="alert">{live.error.message}</span>{/if}
</label>
