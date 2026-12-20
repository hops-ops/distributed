<script lang="ts">
	import { untrack } from 'svelte';
	import {
		createDefaultWorld,
		createMemoryUiClient,
		provideDistributedUi
	} from '@hops-ops/distributed-ui';
	import { OnlineRoster, PresenceDot } from '@hops-ops/distributed-ui/presence';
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
		zone,
		players = []
	}: {
		principal: string;
		displayName: string;
		zone?: string;
		players?: readonly { id: string; name: string }[];
	} = $props();

	const seed = untrack(() => {
		const world = structuredClone(createDefaultWorld(principal));
		return {
			...world,
			presence: {
				selfId: principal,
				members: [
					{ id: principal, name: displayName, status: 'online' as const },
					...players
						.filter((player) => player.id !== principal)
						.map((player) => ({ id: player.id, name: player.name, status: 'online' as const }))
				]
			},
			engagement: {
				...world.engagement,
				leaderboard: world.engagement.leaderboard.map((row) =>
					row.memberId === 'user-self' ? { ...row, memberId: principal, name: displayName } : row
				)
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

	const self = $derived(client.world().presence.members.find((member) => member.id === principal));
</script>

<section class="dui-stack" data-testid="community-hud">
	<div class="dui-row">
		<PresenceDot status={self?.status ?? 'online'} label="{displayName} is in {zone ?? 'the pit'}" />
		<strong>{displayName}</strong>
		<span class="dui-muted">{zone ?? 'joining'}</span>
	</div>
	<PartyInviteBanner {client} state={client.world().party} />
	<OnlineRoster {client} state={client.world().presence} />
	<PartyRoster {client} state={client.world().party} />
	<MatchQueueButton {client} state={client.world().match} />
	<LobbyReadyCheck {client} state={client.world().match} />
	<TradeWindow {client} state={client.world().trade} />
	<InventoryGrid {client} state={client.world().inventory} />
	<WalletBalance {client} state={client.world().wallet} />
	<PlayerMailInbox {client} state={client.world().mail} />
</section>
