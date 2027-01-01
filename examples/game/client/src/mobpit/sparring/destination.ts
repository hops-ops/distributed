/** Keep old bookmarks in the city. The animation lab is a separate tool. */
const visits = new Set(['street', 'spar', 'practice', 'counter', 'sword', 'waves']);

export function fightChoice(params: URLSearchParams) {
	return visits.has(params.get('fight') ?? '');
}
