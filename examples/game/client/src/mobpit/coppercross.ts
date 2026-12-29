/** Market crossroads on the default world. The district extends two rooms
 * in each direction (game_sim::mobpit::city::block). */
export const MARKET = { x: 20, y: -60 } as const;
export const COPPERCROSS = `pit.${MARKET.x}.${MARKET.y}`;

export function inCoppercross(x: number, y: number): boolean {
	return Math.abs(x - MARKET.x) <= 2 && Math.abs(y - MARKET.y) <= 2;
}

export type CityTravel = { market: string; entrance: string };

/** Keep a standalone guest's renderer, name and options through both trips.
 * A signed-in host supplies its own authorised destinations instead. */
export function guestCityTravel(href: string): CityTravel {
	const url = new URL(href);
	const p = url.searchParams;
	for (const key of ['airfield', 'city', 'range', 'yard', 'warden', 'creator']) p.delete(key);
	p.set('zone', 'pit.0.0');
	const entrance = url.href;
	p.set('world', 'habitats');
	p.set('zone', COPPERCROSS);
	p.set('toward', 'north');
	return { market: url.href, entrance };
}

const bearings = ['N', 'NNE', 'NE', 'ENE', 'E', 'ESE', 'SE', 'SSE', 'S', 'SSW', 'SW', 'WSW', 'W', 'WNW', 'NW', 'NNW'];

/** North-up bearing from the player, independent of the map pointer. */
export function marketBearing(x: number, y: number, room: number) {
	const dx = MARKET.x * room - x, dy = MARKET.y * room - y;
	const metres = Math.hypot(dx, dy);
	const angle = Math.atan2(dx, dy);
	const compass = bearings[(16 + Math.round(angle * 8 / Math.PI)) % 16];
	const distance = metres >= 1000 ? (metres / 1000).toFixed(2) + ' km' : Math.round(metres) + ' m';
	return { angle, metres, label: metres < 6 ? 'Market' : compass + ' · ' + distance };
}
