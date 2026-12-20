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
		() => initial ?? { orgs: [], currentOrgId: null, members: [], features: {}, roles: ['member'] }
	);
	let email = $state('');
	let role = $state('member');

	async function submit(event: Event) {
		event.preventDefault();
		const value = email.trim();
		if (value.length === 0) return;
		const result = await live.store.mutate(
			'access.inviteMember',
			{ email: value, role },
			(state, commandId) => ({
				...state,
				members: [
					...state.members,
					{ id: `pending-${commandId}`, name: value, email: value, role }
				]
			}),
			{ authorize: authorize(resolved) }
		);
		if (result.status === 'succeeded' && email.trim() === value) email = '';
	}
</script>

<form class="dui dui-card dui-stack" onsubmit={submit} aria-label="Invite member">
	<label>
		Email
		<input class="dui-input" type="email" bind:value={email} required />
	</label>
	<label>
		Role
		<select class="dui-select" bind:value={role}>
			{#each live.value.roles as item (item)}
				<option value={item}>{item}</option>
			{/each}
		</select>
	</label>
	<button class="dui-btn dui-btn-primary" type="submit">Send invite</button>
	{#if live.error}<p class="dui-error" role="alert">{live.error.message}</p>{/if}
</form>
