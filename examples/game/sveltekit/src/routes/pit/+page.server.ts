import { COPPERCROSS, inCoppercross } from '$arena/mobpit/coppercross.ts';
import { trainingZone } from '$arena/mobpit/arms/yard-site.ts';
import { redirect } from '@sveltejs/kit';
import { loadDistributedLeaderboard } from '@hops-ops/distributed/sveltekit';
import { XpLeaderboardLeaderboard, type XpLeaderboardData } from '$distributed';
import { AIRFIELD_ZONE } from '#mobpit';
import { fightChoice } from '$arena/mobpit/sparring/destination.ts';
import { ENTRANCE, liveContent, parseRoom, roomsUrls, tickets } from '$lib/server/game';
import { graphqlUrl } from '$lib/server/distributed';

// Keep the named destinations explicit. A guest zone query must never
// replace the signed-in player's saved room.
function arrive(params: URLSearchParams, saved: string) {
	const practice = trainingZone(params);
	if (practice) return practice;
	const airfield = params.get('airfield');
	if (airfield === '1') return AIRFIELD_ZONE;
	if (airfield === '0' && saved === AIRFIELD_ZONE) return ENTRANCE;
	if (fightChoice(params)) return COPPERCROSS;
	if (params.get('city') === '1') return COPPERCROSS;
	if (params.get('city') === '0') return ENTRANCE;
	return saved;
}

export const load = async (event) => {
	const joined = await tickets.resolve(event);
	const params = event.url.searchParams;
	if (joined === undefined) {
		const city = fightChoice(params) ? '1' : params.get('city');
		redirect(303, city === '1' || city === '0' ? `/?city=${city}` : '/');
	}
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
	const zone = arrive(params, joined.zone);
	const room = parseRoom(zone);
	return {
		zone,
		city: room !== undefined && inCoppercross(...room),
		contentVersion: content?.version ?? '',
		roomsUrls: roomsUrls(),
		principal: joined.principal,
		board
	};
};
