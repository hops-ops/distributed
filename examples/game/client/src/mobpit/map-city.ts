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

// Flat, elevated, damaged and occupied parking rows from game_sim::mobpit::street. Only show
// vehicles the room actually advertises, even when a bay starts occupied.
const vehicles = ['Car', 'Truck', 'Motorcycle', 'Bicycle', 'Moped', 'Skateboard', 'Inline skates', 'Car', 'Truck', 'Car'];
export type ParkedRide = { x: number; y: number; yaw: number; name: string };

export function parkedRides(bytes: Uint8Array): ParkedRide[] {
	const spots: ParkedRide[] = [];
	const size = bytes[0] === 1 ? 7 : bytes[0] === 2 ? 9 : bytes[0] === 3 ? 13 : bytes[0] === 4 ? 14 : bytes[0] === 5 ? 19 : 0;
	if (!size || bytes.length > 1 + 250 * size || (bytes.length - 1) % size) return spots;
	const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
	for (let i = 1; i < bytes.length; i += size) {
		const slot = bytes[i] - 1;
		if (slot < 0 || slot >= 250) continue;
		spots.push({
			x: view.getInt16(i + 1, true) / 1000,
			y: view.getInt16(i + 3, true) / 1000,
			yaw: (view.getUint16(i + 5, true) & 16383) * Math.PI / 8192,
			name: size === 19 && bytes[i + 14] ? 'Taxi' : vehicles[slot % vehicles.length]
		});
	}
	return spots;
}

export function rideNear(rides: readonly ParkedRide[] | undefined, x: number, y: number, radius: number) {
	let closest: ParkedRide | undefined;
	for (const ride of rides ?? []) {
		const distance = Math.hypot(ride.x - x, ride.y - y);
		if (distance <= radius) {
			closest = ride;
			radius = distance;
		}
	}
	return closest;
}

export function drawStreet(ctx: CanvasRenderingContext2D, x: number, y: number, scale: number, half: number,
	rides: readonly ParkedRide[] | undefined, paved = true) {
	ctx.save();
	ctx.translate(x, y);
	ctx.scale(scale, scale);
	const cross = (r: number, color: string) => {
		ctx.fillStyle = color;
		ctx.fillRect(-r, -half, 2 * r, half * 2);
		ctx.fillRect(-half, -r, 2 * half, 2 * r);
	};
	if (paved) {
		// Each neighbour supplies the other half of the back street.
		ctx.strokeStyle = '#405359';
		ctx.lineWidth = 2.65;
		const rim = half - ctx.lineWidth / 2;
		ctx.strokeRect(-rim, -rim, rim * 2, rim * 2);
		cross(4.36, '#9b9b87');
		cross(3.06, '#243c43');
	}
	if (paved && scale > 1.8) {
		for (let side = 0; side < 4; side++) {
			ctx.fillStyle = '#e9d49699';
			for (let i = 6; i < half; i += 4) ctx.fillRect(i, -0.1, 2, 0.2);
			if (scale > 3) {
				ctx.fillStyle = '#e8efe685';
				for (let i = -2.6; i < 2.6; i += 0.7) ctx.fillRect(4.06, i, 1.4, 0.36);
			}
			ctx.rotate(Math.PI / 2);
		}
	}
	for (const ride of rides ?? []) {
		const car = ride.name === 'Car' || ride.name === 'Taxi' || ride.name === 'Truck';
		const small = ride.name === 'Inline skates' || ride.name === 'Skateboard';
		const length = Math.max(3.2 / scale, car ? ride.name === 'Truck' ? 5.7 : 4.3 : small ? 1 : 1.9);
		const width = Math.max(2.1 / scale, car ? 1.8 : 0.75);
		ctx.save();
		ctx.translate(ride.x, -ride.y);
		ctx.rotate(-ride.yaw);
		ctx.fillStyle = '#071a1e';
		ctx.fillRect(-length / 2 - 0.2, -width / 2 - 0.2, length + 0.4, width + 0.4);
		ctx.fillStyle = ride.name === 'Taxi' ? '#ffea36' : car ? '#ffc36b' : '#73f5dc';
		ctx.fillRect(-length / 2, -width / 2, length, width);
		if (car && scale > 1.8) {
			ctx.fillStyle = '#624529';
			ctx.fillRect(length * 0.14, -width * 0.42, length * 0.18, width * 0.84);
		}
		ctx.restore();
	}
	ctx.restore();
}
