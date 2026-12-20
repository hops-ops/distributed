<script lang="ts">
	import { authorize, useDomainStore } from '../runtime/bind.js';
	import type { AccessState } from '../runtime/models.js';
	import type { UiClient } from '../runtime/types.js';

	let {
		client,
		state: initial
	}: {
		client?: UiClient;
		state?: AccessState;
	} = $props();

	const { resolved, live } = useDomainStore<AccessState>(
		() => client,
		'access',
		() => initial ?? {
			orgs: [],
			currentOrgId: null,
			members: [],
			features: {},
			roles: []
		}
	);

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
