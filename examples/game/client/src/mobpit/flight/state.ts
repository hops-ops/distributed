import type { EntityFields, FieldValue, RenderedEntity } from '@hops-ops/distributed/game';
import { aircraftFields, isAircraft, isPlayer, playerFields } from '#mobpit';

export interface FlightGlue {
	flightCruise(state: Float64Array, seed: number, destination: Float64Array, engage: boolean): Float64Array;
	flightStepFields(state: Float64Array, input: Float64Array, reports: Float64Array, seed: number): Float64Array;
	flightInstruments(state: Float64Array, reports: Float64Array, seed: number): Float64Array;
}

// The predictor and instruments share the same four trailing words, even
// when the base movement layout grows. Empty telemetry is the neutral pose.
const neutral = new Uint8Array();
export function words(state: EntityFields): number[] {
	const motor = Number(state.motor ?? 0);
	const data = state.instruments;
	if (!(data instanceof Uint8Array) || data.length !== 12) return [motor, 0, 0, 0];
	const view = new DataView(data.buffer, data.byteOffset, data.byteLength);
	return [motor, view.getUint32(0, true), view.getUint32(4, true), view.getUint32(8, true)];
}
export function flightState(packed: Float64Array, fields: EntityFields): Float64Array {
	return new Float64Array([...packed, ...words(fields)]);
}
export function unpackPilot(next: Float64Array): Record<string, FieldValue> {
	const [motor, attitude, course, boarding] = next.subarray(-4);
	if (!(attitude || course || boarding)) return { motor, instruments: neutral };
	const data = new Uint8Array(12);
	const view = new DataView(data.buffer);
	view.setUint32(0, attitude, true);
	view.setUint32(4, course, true);
	view.setUint32(8, boarding, true);
	return { motor, instruments: data };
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
			if (slot) slots.set(slot, [slot, p.x, p.y, p.z, signed(words(e.fields)[2]) / 10000, 1]);
		}
	}
	return new Float64Array([...slots.values()].flat());
}
function signed(word: number): number { return (word << 16) >> 16; }

export function instrumentState(f: EntityFields, info: Float64Array) {
	const [motor, attitude, course, entry] = words(f);
	const phase = (motor >>> 4) & 15;
	const ticks = (motor >>> 8) & 255;
	// During the climb the last word is a pair of signed foot offsets.
	const systems = phase === 3 || phase === 4 || phase === 6 ? entry : 0;
	const z = Number(f.z ?? 0);
	const vx = Number(f.vx ?? 0), vy = Number(f.vy ?? 0);
	const yaw = signed(course) / 10000;
	return {
		rotating: phase === 3 && !!f.air && ticks >= 16 && ticks <= 240,
		slot: motor & 15, phase, ticks: phase === 3 && f.air ? 0 : ticks,
		rpm: ((motor >>> 16) & 255) / 240, power: (motor >>> 24) / 240,
		pitch: signed(attitude) / 16384, bank: (attitude >> 16) / 10000,
		x: Number(f.x ?? 0), y: Number(f.y ?? 0), z, yaw,
		heading: ((Math.round(90 - yaw * 180 / Math.PI) % 360) + 360) % 360,
		vx, vy, speed: Math.hypot(vx, vy),
		climb: Number(f.vz ?? 0), height: Math.max(0, z - info[1]), air: !!f.air,
		door: info[0], boundary: !!info[2], closest: info[3], distance: info[4], bearing: info[5],
		windEast: info[6], windNorth: info[7], airspeed: info[8],
		drive: (systems & 255) / 240, damage: ((systems >>> 8) & 255) / 240,
		impact: ((systems >>> 16) & 255) / 240, stall: ((systems >>> 24) & 127) / 127,
		cut: !!(systems >>> 31), anchors: info.subarray(9)
	};
}
export type Instruments = ReturnType<typeof instrumentState>;
