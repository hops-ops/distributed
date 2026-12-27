import type { EntityFields, FieldValue, RenderedEntity } from '@hops-ops/distributed/game';
import { aircraftFields, isAircraft, isPlayer, playerFields } from '#mobpit';

export interface FlightGlue {
	flightStepFields(state: Float64Array, input: Float64Array, reports: Float64Array, seed: number): Float64Array;
	flightInstruments(state: Float64Array, reports: Float64Array, seed: number): Float64Array;
}

export const words = (state: EntityFields) => [
	Number(state.motor ?? 0), Number(state.attitude ?? 0), Number(state.course ?? 0), Number(state.boarding ?? 0)
];
export function flightState(packed: Float64Array, fields: EntityFields): Float64Array {
	return new Float64Array([...packed, ...words(fields)]);
}
export function unpackPilot(next: Float64Array): Record<string, FieldValue> {
	return { motor: next[13], attitude: next[14], course: next[15], boarding: next[16] };
}

/** The hold meter is local. Wait for a room snapshot before moving the pilot
 * between the apron and a seat, or committing to shutdown. In particular a
 * delayed input queue cannot complete a climb while another pilot wins a
 * claim, or eject the player when the server still has them airborne. */
export function needsDoorConfirmation(current: number, next: number): boolean {
	const phase = (next >> 4) & 15;
	return (current & 15) !== (next & 15) ||
		(phase === 4 || phase === 5) && phase !== ((current >> 4) & 15);
}

/** Keep a single world report per tail number when a claim crosses a parked
 * snapshot. A pilot occupies that same craft until both feet are back down. */
export function stands(rendered: readonly RenderedEntity[], local: string | undefined): Float64Array {
	const slots = new Map<number, number[]>();
	for (const e of rendered) {
		if (e.stale) continue;
		if (isAircraft(e)) {
			const a = aircraftFields(e);
			if (!slots.has(a.slot)) slots.set(a.slot, [a.slot, a.x, a.y, a.z, a.heading, 0]);
		} else if (isPlayer(e) && e.key !== local) {
			const p = playerFields(e);
			const slot = p.motor & 15;
			if (slot) slots.set(slot, [slot, p.x, p.y, p.z, signed(p.course) / 10000, 1]);
		}
	}
	return new Float64Array([...slots.values()].flat());
}
function signed(word: number): number { return (word << 16) >> 16; }

export function instrumentState(f: EntityFields, info: Float64Array) {
	const [motor, attitude, course] = words(f);
	const z = Number(f.z ?? 0);
	const vx = Number(f.vx ?? 0), vy = Number(f.vy ?? 0);
	const yaw = signed(course) / 10000;
	return {
		slot: motor & 15, phase: (motor >>> 4) & 15, ticks: (motor >>> 8) & 255,
		rpm: ((motor >>> 16) & 255) / 240, power: (motor >>> 24) / 240,
		pitch: signed(attitude) / 16384, bank: (attitude >> 16) / 16384,
		x: Number(f.x ?? 0), y: Number(f.y ?? 0), z, yaw,
		heading: ((Math.round(90 - yaw * 180 / Math.PI) % 360) + 360) % 360,
		vx, vy, speed: Math.hypot(vx, vy),
		climb: Number(f.vz ?? 0), height: Math.max(0, z - info[1]), air: !!f.air,
		door: info[0], boundary: !!info[2], closest: info[3], distance: info[4], bearing: info[5],
		anchors: info.subarray(6)
	};
}
export type Instruments = ReturnType<typeof instrumentState>;
