<script lang="ts">
	import { untrack } from 'svelte';
	import {
		createDefaultWorld,
		createMemoryUiClient,
		provideDistributedUi
	} from '@hops-ops/distributed-ui';
	import { OnlineRoster } from '@hops-ops/distributed-ui/presence';
	import {
		InventoryGrid,
		LobbyReadyCheck,
		MatchQueueButton,
		PartyInviteBanner,
		PartyRoster,
		PlayerMailInbox,
		TradeWindow,
		WalletBalance
	} from '@hops-ops/distributed-ui/game';
	import '@hops-ops/distributed-ui/styles.css';

	let {
		principal,
		displayName,
		panel
	}: {
		principal: string;
		displayName: string;
		panel: string;
	} = $props();

	const seed = untrack(() => {
		const world = createDefaultWorld(principal);
		return {
			...world,
			presence: {
				selfId: principal,
				members: [{ id: principal, name: displayName, status: 'online' as const }]
			}
		};
	});

	const client = createMemoryUiClient({
		session: {
			userId: untrack(() => principal),
			displayName: untrack(() => displayName),
			role: 'member',
			tenantId: 'mobpit',
			status: 'authenticated'
		},
		world: seed
	});
	provideDistributedUi(client);
</script>

<div class="dui-stack" data-testid="community-hud">
	{#if panel === 'Party'}
		<PartyInviteBanner {client} state={client.world().party} />
		<OnlineRoster {client} state={client.world().presence} />
		<PartyRoster {client} state={client.world().party} />
	{:else if panel === 'Match'}
		<MatchQueueButton {client} state={client.world().match} />
		<LobbyReadyCheck {client} state={client.world().match} />
	{:else if panel === 'Trade'}
		<TradeWindow {client} state={client.world().trade} />
	{:else if panel === 'Inventory'}
		<WalletBalance {client} state={client.world().wallet} />
		<InventoryGrid {client} state={client.world().inventory} />
	{:else if panel === 'Mail'}
		<PlayerMailInbox {client} state={client.world().mail} />
	{/if}
</div>
