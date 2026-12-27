import { trainingZone } from '$arena/mobpit/arms/yard-site.ts';
import { redirect } from '@sveltejs/kit';
import { loadDistributedLeaderboard } from '@hops-ops/distributed/sveltekit';
import { XpLeaderboardLeaderboard, type XpLeaderboardData } from '$distributed';
import { AIRFIELD_ZONE } from '#mobpit';
import { ENTRANCE, liveContent, roomsUrls, tickets } from '$lib/server/game';
import { graphqlUrl } from '$lib/server/distributed';

export const load = async (event) => {
	const joined = await tickets.resolve(event);
	if (joined === undefined) redirect(303, '/');
	// The XP board is server-ranked (Redis), not a replica query: load it
	// here so the first HTML has it; the component then follows `@live`.
	const session = await event.locals.auth();
	let board: XpLeaderboardData | undefined;
	try {
		board = await loadDistributedLeaderboard<XpLeaderboardData>(XpLeaderboardLeaderboard, { first: 5 }, {
			url: graphqlUrl(),
			auth: { accessToken: session?.accessToken ?? null },
			fetch: event.fetch
		});
	} catch (error) {
		console.error(`leaderboard SSR: ${error}`);
	}
	// The client starts on the world's live content (its packs are built in).
	const content = await liveContent();
	// Only the dedicated, public field and the entrance are selectable.
	// Arbitrary zone parameters still cannot replace the authenticated join.
	const airfield = event.url.searchParams.get('airfield');
	const zone = airfield === '1' ? AIRFIELD_ZONE
		: airfield === '0' && joined.zone === AIRFIELD_ZONE ? ENTRANCE : joined.zone;
	return {
		// Accept only the two named training destinations. A raw zone
		// parameter is never used for signed-in admission.
		zone: trainingZone(event.url.searchParams) ?? zone,
		contentVersion: content?.version ?? '',
		roomsUrls: roomsUrls(),
		principal: joined.principal,
		board
	};
};
