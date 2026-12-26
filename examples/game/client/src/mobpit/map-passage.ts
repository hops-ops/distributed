import { PIT_WORLD } from '#mobpit';
import { waterReading, type WaterReading } from './map-survey.ts';
import { surveyableRoom } from './map-topography.ts';

export type Passage = { x: number; y: number; axis: 'x' | 'y' };
type Height = number | null;
type Section = { heights: Height[]; rims: Map<number, number>; surface: WaterReading[] };
type Profile = { along: Section; across: Section; water: 'flooded' | 'mixed' | 'dry' | 'gap'; ice: 'none' | 'mixed' | 'frozen' };

const size = PIT_WORLD.roomSize;
const extent = 5;

/** The middle of the closest shared side, including unwalled sides. */
export function nearestPassage(x: number, y: number): Passage | undefined {
	const rx = Math.floor(x / size + 0.5), ry = Math.floor(y / size + 0.5);
	if (!surveyableRoom(rx, ry)) return undefined;
	let best: Passage | undefined;
	let distance = Infinity;
	for (const [dx, dy] of [[0, 1], [0, -1], [1, 0], [-1, 0]]) {
		if (!surveyableRoom(rx + dx, ry + dy)) continue;
		const gx = (rx + dx / 2) * size, gy = (ry + dy / 2) * size;
		const d = Math.hypot(x - gx, y - gy);
		if (d < distance) {
			distance = d;
			best = { x: gx, y: gy, axis: dx ? 'x' : 'y' };
		}
	}
	return best;
}

function trace(read: (distance: number) => Height | undefined, water: (distance: number) => WaterReading): Section | undefined {
	const heights: Height[] = [];
	const rims = new Map<number, number>();
	const surface: WaterReading[] = [];
	for (let d = -extent; d <= extent; d += 0.5) {
		const h = read(d);
		if (h === undefined) return undefined;
		const previous = heights.at(-1);
		if (h === null && previous != null) {
			// A node belongs to the cell on its positive side. The preceding
			// half metre still has a floor right up to this trench edge.
			const middle = read(d - 0.25);
			if (middle === undefined) return undefined;
			if (middle !== null) rims.set(heights.length, 2 * middle - previous);
		}
		heights.push(h);
		surface.push(water(d));
	}
	return { heights, rims, surface };
}

/** Both centre lines run along edges of the half-metre collision lattice.
 * Between consecutive heights the bed is linear, including at the cut. */
export function passageProfile(
	passage: Passage,
	heightAt: (x: number, y: number) => Height | undefined,
	waterAt: (x: number, y: number) => WaterReading = (x, y) => waterReading(undefined, x, y)
): Profile | undefined {
	const { x, y, axis } = passage;
	const east = trace(d => heightAt(x + d, y), d => waterAt(x + d, y));
	const north = trace(d => heightAt(x, y + d), d => waterAt(x, y + d));
	if (!east || !north) return undefined;
	const [along, across] = axis === 'x' ? [east, north] : [north, east];
	const wet = along.heights.filter((h,i) => h !== null && h < along.surface[i]!.level).length;
	const frozen = along.heights.filter((h,i) => h !== null && h < along.surface[i]!.level && along.surface[i]!.ice).length;
	const water = along.heights.includes(null) ? 'gap' : wet === along.heights.length ? 'flooded' : wet ? 'mixed' : 'dry';
	return { along, across, water, ice: !frozen ? 'none' : frozen === wet ? 'frozen' : 'mixed' };
}

// Both sections use the same vertical scale. Draw water behind the bed so
// a sloping bank cuts the waterline exactly between adjacent sample points.
// Missing terrain breaks both fills. A hole cannot hold a column of water.
function section({ heights, rims, surface }: Section, top: number, bottom: number, label: string): string {
	const up = (h: number) => +(4 + 36 * (top - h) / (top - bottom)).toFixed(2);
	const x = (i: number) => 160 * i / (heights.length - 1);
	let layers = '';
	for (let start = 0; start < heights.length; start++) {
		if (heights[start] === null) continue;
		let end = start;
		const points = [];
		while (end < heights.length && heights[end] !== null) {
			points.push(`${x(end)} ${up(heights[end]!)}`);
			end++;
		}
		const rim = rims.get(end);
		if (rim !== undefined) points.push(x(end) + ' ' + up(rim));
		if (points.length >= 2) {
			const a = x(start);
			const edge = points.join(' L');
			const waterline = Array.from({ length: points.length }, (_, i) => {
				const index = start + i;
				return x(index) + ' ' + up(surface[index]!.level);
			}).join(' L');
			layers += `<path d="M${waterline} V46 H${a}Z" fill="#238898"/>
				<path d="M${waterline}" fill="none" stroke="#82ead9" stroke-width="1.5"/>
				<path d="M${edge} V46 H${a}Z" fill="#435b42"/>
				<path d="M${edge}" fill="none" stroke="#bbca88" stroke-width="1.25"/>`;
		}
		for (let i = start; i < end - 1; i++) {
			const a = surface[i]!, b = surface[i + 1]!;
			if (a.ice && b.ice && heights[i]! < a.level && heights[i + 1]! < b.level)
				layers += `<path d="M${x(i)} ${up(a.level)} L${x(i + 1)} ${up(b.level)}" stroke="#ccebf0" stroke-width="2.5"/>`;
		}
		start = end;
	}
	const centre = heights[Math.floor(heights.length / 2)];
	if (centre != null) {
		const y = up(centre);
		layers += `<path d="M80 0 V${y}" stroke="#ffe3a3" stroke-dasharray="2 2"/>
			<circle cx="80" cy="${y}" r="2.5" fill="#ffe3a3" stroke="#152d29"/>`;
	}
	return `<div>${label}<svg viewBox="0 0 160 46" preserveAspectRatio="none" aria-hidden="true">${layers}</svg></div>`;
}

export function drawPassage(target: HTMLElement, gate: Passage, profile: Profile) {
	const { water, along, across, ice } = profile;
	const sample = [...along.heights, ...across.heights, ...along.rims.values(), ...across.rims.values()].filter(h => h !== null);
	const surfaceLevels = [...along.surface, ...across.surface].map(s => s.level);
	const top = Math.max(0, ...surfaceLevels, ...sample);
	const bottom = Math.min(Math.min(...surfaceLevels) - 0.1, ...sample);
	const title = ice === 'frozen' && water === 'flooded' ? 'Frozen passage' : { flooded: 'Flooded passage', mixed: 'Wet and dry', dry: 'Dry passage', gap: 'Gap in the bed' }[water];
	const depths = along.heights.map((h,i) => h === null || h >= along.surface[i]!.level ? 0 : Math.max(1, Math.round((along.surface[i]!.level - h) * 100)));
	const min = Math.min(...depths), max = Math.max(...depths);
	const range = min === max ? max : `${min}–${max}`;
	const summary = water === 'gap' || !max ? '10 m' : `10 m · ${range} cm deep${ice === 'mixed' ? ' · patchy ice' : ice === 'frozen' && water !== 'flooded' ? ' · ice' : ''}`;
	const [through, cross] = gate.axis === 'x' ? ['W–E', 'S–N'] : ['S–N', 'W–E'];
	target.innerHTML = `<div class="chart-summary"><strong>${title}</strong>${summary}</div>
		<div class="chart-sections">${section(along, top, bottom, 'Along · ' + through)}
		${section(across, top, bottom, 'Across · ' + cross)}</div>`;
}
