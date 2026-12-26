import { PIT_WORLD as W, type StormChart, type StormPath, type StormPoint } from '#mobpit';
import type { StormReply } from '../mobpit/map-tiles.ts';

export type Room = { x: number; y: number };
const span = W.roomSize;
const limit = (v: number) => Math.max(-W.maxRoom, Math.min(W.maxRoom, v));

/** Native samples use decimetres relative to one room. Subtract signed
 * coordinates before scaling, even at the edge of the survey. */
export function nearest(chart: StormChart) {
	const p = chart.paths[0].points[0];
	const bearing = ['E', 'NE', 'N', 'NW', 'W', 'SW', 'S', 'SE'][(Math.round(Math.atan2(p.y, p.x) * 4 / Math.PI) + 8) % 8];
	return { distance: Math.round(Math.hypot(p.x, p.y) / 10), bearing };
}

function clearance({ points }: StormPath, x: number, y: number) {
	let closest = Infinity;
	for (let i = 1; i < points.length; ++i) {
		const a = points[i - 1], b = points[i];
		const dx = b.x - a.x, dy = b.y - a.y;
		const u = Math.max(0, Math.min(1, ((x - a.x) * dx + (y - a.y) * dy) / Math.max(1, dx * dx + dy * dy)));
		closest = Math.min(closest, Math.hypot(x - a.x - u * dx, y - a.y - u * dy));
	}
	return closest / 10;
}

/** Choose a viewpoint off the track. Leave room for the different spawn
 * points and for the vortex to travel during a cold admission. An old
 * forecast is never a safety guarantee. */
export function lookout({ chart, job }: StormReply): Room | undefined {
	let best: Room | undefined;
	let score = Infinity;
	for (const path of chart.paths) {
		const focus = path.points[3]; // fifteen seconds ahead
		const u = job.x + Math.round(focus.x / (span * 10));
		const v = job.y + Math.round(focus.y / (span * 10));
		for (let i = -2; i <= 2; ++i) for (let j = -2; j <= 2; ++j) {
			const x = u + i, y = v + j;
			if (limit(x) !== x || limit(y) !== y) continue;
			const dx = (x - job.x) * span * 10, dy = (y - job.y) * span * 10;
			const range = (p: StormPoint) => Math.hypot(p.x - dx, p.y - dy) / 10;
			const now = range(path.points[0]);
			if (now > 100 || now < 45 || range(focus) > 58) continue;
			if (chart.paths.some(other => clearance(other, dx, dy) < 31)) continue;
			const cost = Math.abs(now - 68) + 2 * Math.abs(range(focus) - 38) + 0.02 * Math.hypot(dx, dy) / 10;
			if (cost < score) {
				score = cost;
				best = { x, y };
			}
		}
		if (best) break;
	}
	return best;
}

export function conditions({ chart }: StormReply) {
	const wind = Math.hypot(chart.windX, chart.windY) / 10;
	const rain = Math.round(100 * chart.rain[(chart.rain.length - 1) / 2] / 255);
	const { distance, bearing } = nearest(chart);
	return { wind, rain, distance, bearing, peak: chart.peak };
}
