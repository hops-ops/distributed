<script lang="ts">
	import { authorize, useDomainStore } from '../runtime/bind.js';
	import type { PartyState } from '../runtime/models.js';
	import type { UiClient } from '../runtime/types.js';

	let {
		client,
		state: initial
	}: {
		client?: UiClient;
		state?: PartyState;
	} = $props();

	const { resolved, live } = useDomainStore<PartyState>(
		() => client,
		'party',
		resolved => initial ?? { partyId: null, members: [], invites: [], selfId: resolved.session().userId }
	);

	async function accept(inviteId: string, partyId: string) {
		await live.store.mutate(
			'party.accept',
			{ inviteId, partyId },
			(state) => ({ ...state, invites: state.invites.filter((invite) => invite.id !== inviteId) }),
			{ authorize: authorize(resolved) }
		);
	}

	async function decline(inviteId: string) {
		await live.store.mutate(
			'party.decline',
			{ inviteId },
			(state) => ({ ...state, invites: state.invites.filter((invite) => invite.id !== inviteId) }),
			{ authorize: authorize(resolved) }
		);
	}
</script>

{#if live.value.invites.length > 0}
	<section class="dui dui-card dui-stack" aria-live="polite" aria-label="Party invites">
		{#each live.value.invites as invite (invite.id)}
			<div class="dui-row">
				<span>{invite.fromName} invited you to a party.</span>
				<button class="dui-btn dui-btn-primary" type="button" onclick={() => accept(invite.id, invite.partyId)}>
					Accept
				</button>
				<button class="dui-btn" type="button" onclick={() => decline(invite.id)}>Decline</button>
			</div>
		{/each}
		{#if live.error}<p class="dui-error" role="alert">{live.error.message}</p>{/if}
	</section>
{/if}
