/** The compact map follows the landings. Opening the large chart still
 * shows the street network and the surrounding country. */
import type { CityLot, CitySolid, CityStair } from '#mobpit';
import { cityStanding } from './pieces.ts';

const levels = ['Gallery', 'Floor I', 'Floor II', 'Floor III', 'Floor IV', 'Floor V', 'Floor VI', 'Floor VII'];

export function floorAt(lots: readonly CityLot[], damage: Uint8Array | undefined, x: number, y: number, z: number) {
	for (const lot of lots) {
		const b = lot.bounds;
		if (x < b.x0 || x > b.x1 || y < b.y0 || y > b.y1 || z >= b.top || !cityStanding(damage, b.member)) continue;
		// Follow the last landing reached. Jumping, a half-turned staircase
		// or a broken flight must not hide an otherwise intact upper floor.
		let base = 0;
		let label = 'Ground';
		let down: CityStair | undefined;
		let up: CityStair | undefined;
		for (const stair of lot.stairs) {
			if (!cityStanding(damage, stair.landing)) continue;
			const intact = cityStanding(damage, stair.member);
			if (z + 0.04 >= stair.top) {
				label = levels[stair.floor] ?? `Floor ${stair.floor}`;
				base = stair.top;
				down = intact ? stair : undefined;
			} else {
				if (intact && Math.abs(stair.base - base) < 0.04) up = stair;
				break;
			}
		}
		return { lot, label, base, down, up };
	}
}

export type FloorPlan = NonNullable<ReturnType<typeof floorAt>>;

/** Finish the plan in room-local metres so identical flights work north,
 * south, east and west. The player and other actors use the same transform. */
export function drawFloor(ctx: CanvasRenderingContext2D, floor: FloorPlan, solids: readonly CitySolid[],
	damage: Uint8Array | undefined, scale: number, project: (x: number, y: number) => [number, number]) {
	const { lot: { bounds: b, stairs }, base, up, down } = floor;
	const box = (p: CitySolid, color: string) => {
		ctx.fillStyle = color;
		ctx.fillRect(...project(p.x0, p.y1), (p.x1 - p.x0) * scale, (p.y1 - p.y0) * scale);
	};
	ctx.save();
	box(b, '#254344');
	// The gallery crosses only the far end of the open hall.
	if (down?.floor === 0) {
		box(b, '#0f2226');
		for (const p of solids) {
			if (p.member === down.landing && Math.abs(p.top - base) < 0.04) box(p, '#254344');
		}
	}
	for (const p of solids) {
		if (p.base > base + 0.52 || p.top <= base + 0.52 || !cityStanding(damage, p.member)) continue;
		if (p.x1 <= b.x0 || p.x0 >= b.x1 || p.y1 <= b.y0 || p.y0 >= b.y1) continue;
		if (stairs.some(s => s.member === p.member)) continue;
		box(p, p.top - base > 2.3 ? '#ffe0a0' : '#9a8263');
	}
	const stair = (flight: CityStair, climb: boolean) => {
		const a = project(flight.fromX, flight.fromY);
		const b = project(flight.toX, flight.toY);
		const length = Math.hypot(b[0] - a[0], b[1] - a[1]);
		const tint = climb ? '#96f2d7' : '#ffd184';
		ctx.save();
		ctx.translate(...(climb ? a : b));
		ctx.save();
		ctx.rotate(Math.atan2(b[1] - a[1], b[0] - a[0]) + (climb ? 0 : Math.PI));
		// Consecutive flights often share a well. Paint only the near
		// half from each landing, leaving both directions legible.
		ctx.fillStyle = tint;
		for (let x = 0; x < length * 0.49; x += 5) ctx.fillRect(x, -9, 2, 18);
		ctx.beginPath();
		ctx.moveTo(20, -7);
		ctx.lineTo(28, 0);
		ctx.lineTo(20, 7);
		ctx.closePath();
		ctx.fill();
		ctx.restore();
		ctx.fillStyle = '#0c2023';
		ctx.fillRect(-16, -10, 32, 20);
		ctx.fillStyle = tint;
		ctx.font = 'bold 15px system-ui, sans-serif';
		ctx.textAlign = 'center';
		ctx.fillText(climb ? 'UP' : 'DN', 0, 5);
		ctx.restore();
	};
	if (up) stair(up, true);
	if (down) stair(down, false);
	ctx.restore();
}
