// Keep these addresses, scale and floor in step with game_sim::mobpit::arms::yard.
export const YARD = { zoneX: -29324, zoneY: -49066, x: 0, y: 0, floor: 2, scaleX: 0.6, scaleY: 0.9 } as const;
export const LANE = { zoneX: -29325, zoneY: -49066 } as const;
export const YARD_ZONE = `pit.${YARD.zoneX}.${YARD.zoneY}`;
export const RANGE_ZONE = `pit.${LANE.zoneX}.${LANE.zoneY}`;
export type Destination = 'yard' | 'range' | 'field';
export const trainingZone = (p: URLSearchParams) =>
	p.get('range') === '1' ? RANGE_ZONE : p.get('yard') === '1' ? YARD_ZONE : undefined;
export const destination = (zone?: string): Destination =>
	zone === YARD_ZONE ? 'yard' : zone === RANGE_ZONE ? 'range' : 'field';

// Keep the selected world, named guest and accessibility options when returning.
export function travelUrl(href: string, place: Destination) {
	const url = new URL(href);
	const p = url.searchParams;
	p.delete('yard');
	p.delete('range');
	p.delete('warden');
	p.delete('creator');
	if (place !== 'field') p.set(place, '1');
	// A pinned entry zone becomes stale after walking through a doorway.
	p.delete('zone');
	p.delete('city');
	p.set('fps', '1');
	return url;
}

export function visit(place: Destination) {
	location.assign(travelUrl(location.href, place));
}

// Cover points in the original design's metre grid. Mirror them across
// the centre and scale with the obstacles, keeping the route graph intact.
export const NODES: [number, number][] = [];
for (const [x, y] of [
	[-25, 0],
	[-17.3, -4],
	[-13, -12.6],
	[-13, -15.4],
	[-10, 7],
	[-8, 7],
	[-20, 11.2],
	[-20, 16.6],
	[-8, -9.8],
	[-8, -6.2],
	[-4.5, 10.2],
	[-2.4, -3],
	[-2.4, 3],
	[0, 6.4],
	[-23.5, -9.6],
	[-12, 0],
	[-5, -16],
	[-26, 16],
	[-14, 17.5]
]) {
	NODES.push([x * YARD.scaleX, y * YARD.scaleY], [-x * YARD.scaleX, -y * YARD.scaleY]);
}
