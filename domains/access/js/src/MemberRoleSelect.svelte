<script lang="ts">
	import { requireRole } from '#ui/auth.js';
	import { useDomainStore } from '#ui/bind.js';
	import type { AccessState } from './models.js';
	import type { UiClient } from '#ui/types.js';

	let {
		client,
		memberId,
		state: initial
	}: {
		client?: UiClient;
		memberId: string;
		state?: AccessState;
	} = $props();

	const { resolved, live } = useDomainStore<AccessState>(
		() => client,
		'access',
		() => initial ?? { orgs: [], currentOrgId: null, members: [], features: {}, roles: ['member'] }
	);
	const member = $derived(live.value.members.find((entry) => entry.id === memberId));

	async function change(event: Event) {
		const select = event.currentTarget as HTMLSelectElement;
		const role = select.value;
		const id = memberId;
		const result = await live.store.mutate(
			'access.setRole',
			{ memberId: id, role },
			(state) => ({
				...state,
				members: state.members.map((entry) => (entry.id === id ? { ...entry, role } : entry))
			}),
			{ authorize: () => requireRole(resolved.session(), ['admin', 'moderator']) }
		);
		if (result.status !== 'succeeded') select.value = member?.role ?? '';
	}
</script>

<label class="dui">
	<span class="dui-sr">Role for {member?.name ?? memberId}</span>
	<select class="dui-select" value={member?.role ?? ''} onchange={change}>
		{#each live.value.roles as role (role)}
			<option value={role}>{role}</option>
		{/each}
	</select>
	{#if live.error}<span class="dui-error" role="alert">{live.error.message}</span>{/if}
</label>
