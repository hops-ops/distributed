import { PIT_WORLD } from '#mobpit';
import { avatarSeed } from '../avatars.ts';
import type { Vec3 } from '../client.ts';
import type { SoundCue } from '../habitat-sound.ts';
import type { Drawn } from '../webgpu.ts';
import type { Status } from './moves.ts';

type Side = 0 | 1;
type Part = 'face' | 'chest' | 'hips' | 'hands';
type FightCue = Extract<SoundCue, `fight${string}`>;
export type PlaceSound = (cue: FightCue, point: Vec3, kind: number, level: number, ear?: Vec3) => void;

export interface FightSoundEvent {
	tick: number;
	name: FightCue;
	side: Side;
	part: Part;
	level: number;
	kind: number;
}

export interface FightSoundActor {
	key: string;
	/** The player's appearance follows them to the next room. */
	look?: number;
	/** Feet in world coordinates, with Z up. */
	fallback: Vec3;
}

// At 30 Hz, 12 ticks cover a short coalesced update without replaying
// feedback well into recovery. Newly visible pairs keep the tighter limit.
const FRESH_TICKS = 5;
const WATCHED_TICKS = 12;
const OBSERVATION_GAP = 18;

const floor = new Set(['Double', 'Hip', 'Reap', 'Shoulder', 'Slam', 'Sprawl', 'Bridge']);
const body = new Set(['BodyShot', 'Knee', 'Kick', 'Lift', 'Clothesline']);
const heavy = new Set(['Uppercut', 'Hook', 'Lift', 'Shoot', 'Clothesline', 'Double', 'Hip',
	'Reap', 'Shoulder', 'Slam', 'Sprawl', 'Bridge', 'Whip']);

/** A small breath at the point of exertion. Paired moves use their impact
 * age (the active window), while solo moves use their initial contact age. */
function effortAge(state: Status, side: Side): number | undefined {
	const action = state.action[side];
	if (state.lead !== null && state.lead !== side) return;
	// Lift and Kick describe one push kick. Exhale once during Lift.
	if (action === 'Kick') return;
	const contact = state.cue[side] ?? state.active[side]?.[0];
	if (contact == null) return;
	// Throws involve lifting or rotating a partner well before landing.
	return floor.has(action) || action === 'Whip' ? Math.min(8, contact - 4) : Math.max(0, contact - 4);
}

function continues(previous: Status | undefined, state: Status, side: Side) {
	return previous?.action[side] === state.action[side] && previous.lead === state.lead &&
		previous.age[side] <= state.age[side];
}

/** An observed wind-up crossing its own contact is stronger evidence of
 * freshness than the age of room feedback alone. Hit-stop counts in the
 * room clock but leaves the move age at the scoring frame. */
function watchedContact(previous: Status | undefined, state: Status, side: Side): boolean {
	if (!previous || state.tick - previous.tick > OBSERVATION_GAP || previous.tick >= state.event.tick) return false;
	const contact = state.active[side]?.[0] ?? state.cue[side];
	return state.action[side] === state.event.action && continues(previous, state, side) &&
		contact != null && previous.age[side] < contact && state.age[side] >= contact;
}

/** Shared eligibility for confirmed audio and controller feedback. The
 * grip may close and immediately enter a buffered throw between snapshots. */
export function freshFightContact(previous: Status | undefined, state: Status, watching = true): boolean {
	const e = state.event;
	if (state.armed || !e.serial || e.tick > state.tick ||
		(previous && (state.tick <= previous.tick || e.serial <= previous.event.serial))) return false;
	const who = e.who as Side;
	if (who !== 0 && who !== 1) return false;
	const elapsed = state.tick - e.tick;
	if (e.kind === 'Gripped') {
		if (state.lead !== who) return false;
		const action = state.action[who];
		if (action === 'Clinch' && elapsed <= (state.window?.[0] ?? FRESH_TICKS)) return true;
		// A new grip must be witnessed crossing the Reach contact.
		// Cold feedback from a throw or a long-held grip is stale.
		const paired = action === 'Clinch' || action === 'Knee' || action === 'Whip' || floor.has(action);
		return !!(watching && previous && paired && elapsed <= WATCHED_TICKS &&
			state.tick - previous.tick <= OBSERVATION_GAP && previous.tick < e.tick &&
			previous.action[who] === 'Reach' && previous.cue[who] != null &&
			previous.age[who] < previous.cue[who] && state.age[who] <= elapsed);
	}
	if (elapsed <= FRESH_TICKS) return true;
	const impact = e.kind === 'Landed' || e.kind === 'Blocked' || e.kind === 'Parried';
	const attacker = e.kind === 'Parried' ? (1 - who) as Side : who;
	return watching && impact && elapsed <= WATCHED_TICKS && watchedContact(previous, state, attacker);
}

/** A confirmed contact in the local player's own pair. Incoming damage
 * already shakes the camera through the player's health change. */
export function outgoingFightTrauma(event: Status['event']): number {
	if (event.kind !== 'Landed' || event.who !== 0 || event.points <= 0) return 0;
	return 0.105 + 0.115 * Math.min(1, event.points / 28);
}

/** Translate newly confirmed room state into sounds at each actor. Ages
 * advance on simulation ticks, so repeated render frames and hit-stop cannot
 * replay an effort or impact. Old feedback may persist well into recovery. */
export function fightSoundEvents(previous: Status | undefined, state: Status, watching = true): FightSoundEvent[] {
	const events: FightSoundEvent[] = [];
	if (state.armed || (previous && state.tick <= previous.tick)) return events;

	const emit = (name: FightCue, side: Side, part: Part, level: number, kind = 0, tick = state.event.tick) =>
		events.push({ name, side, part, level, kind, tick });

	for (const side of [0, 1] as const) {
		const age = state.age[side], action = state.action[side];
		const threshold = effortAge(state, side);
		if (threshold === undefined || age > threshold + 3 || age >= (state.active[side]?.[0] ?? state.cue[side] ?? 0)) continue;
		if (continues(previous, state, side)) continue;
		// A breath can be cued as soon as the wind-up starts. The
		// renderer may pass its peak between network updates.
		const strong = heavy.has(action);
		emit('fightEffort', side, 'face', strong ? 0.85 : 0.51, strong ? 2 : 0, state.tick + threshold - age);
	}

	const e = state.event;
	if (!freshFightContact(previous, state, watching)) return events;
	// Landed and Blocked name the striker. Parried, Evaded, Reversed
	// and Escaped instead name the defender who performed the response.
	const who = e.who as Side;
	const other = (1 - who) as Side;

	switch (e.kind) {
		case 'Landed': {
			if (e.action === 'Whip') {
				emit('fightCloth', other, 'chest', 0.77, 1);
				break;
			}
			const grounded = floor.has(e.action);
			const strong = e.points >= 16 || state.health[other] === 0;
			// Let the jab, cross and hook build through a combination.
			const force = strong || e.points >= 13 ? 2 : e.points >= 9 ? 1 : 0;
			const level = strong ? 1 : [0.72, 0.84, 0.94][force];
			if (grounded) emit('fightFloor', other, 'hips', level);
			else if (body.has(e.action)) emit('fightBody', other, 'chest', level);
			else emit('fightFace', other, 'face', level, force);
			if (force === 2 || (grounded && force === 1)) {
				emit('fightHurt', other, 'face', strong ? 0.93 : 0.68, strong ? 2 : 0);
			}
			break;
		}
		case 'Blocked':
			emit('fightBlock', other, 'hands', 0.72);
			break;
		case 'Parried':
			emit('fightBlock', who, 'hands', 0.64);
			break;
		case 'Gripped':
			emit('fightCloth', other, 'chest', 0.72, 1);
			break;
		case 'Escaped':
		case 'Reversed':
			emit('fightCloth', who, 'chest', 0.68, 1);
			break;
		case 'Missed':
			emit('fightCloth', who, 'chest', 0.31);
			break;
		case 'Evaded':
			emit('fightCloth', other, 'chest', 0.31);
			break;
	}
	return events;
}

/** Resolve after the renderer synchronizes, since a throw can put the face
 * and hips metres away from the ordinary standing root at the same tick. */
export function placeFightSound(event: FightSoundEvent, actors: readonly [FightSoundActor, FightSoundActor],
	sources: (key: string) => Float64Array) {
	const actor = actors[event.side], posed = sources(actor.key);
	const valid = posed.length === 16 && posed.every(Number.isFinite);
	let point: Vec3;
	if (valid) {
		const offset = { face: 1, chest: 4, hips: 7, hands: 10 }[event.part];
		point = [posed[offset], posed[offset + 1], posed[offset + 2]];
		if (event.part === 'hands') {
			point = [(point[0] + posed[13]) / 2, (point[1] + posed[14]) / 2, (point[2] + posed[15]) / 2];
		}
	} else {
		const height = { face: 1.62, chest: 1.22, hips: 0.75, hands: 1.15 }[event.part];
		point = [actor.fallback[0], actor.fallback[1], actor.fallback[2] + (event.name === 'fightFloor' ? 0.12 : height)];
	}
	const voice = event.name === 'fightEffort' || event.name === 'fightHurt';
	let kind = event.kind;
	if (voice) {
		const id = actor.look ?? avatarSeed(actor.key);
		const profile = valid ? Number(posed[0] === 1) : id & 1;
		// The appearance packs the model into bit zero. Use the next
		// three bits for pitch so both voices have the full range.
		kind |= profile | (((id >>> 1) & 7) << 2);
	}
	return { name: event.name, level: event.level, kind, point };
}

type Pair = [FightSoundActor, FightSoundActor];

function actor(row: Drawn): FightSoundActor {
	return {
		key: row.mine ? 'controlled' : row.k,
		look: row.look ?? (row.mine ? avatarSeed(row.k) : undefined),
		fallback: [row.rx * PIT_WORLD.roomSize + row.x, row.ry * PIT_WORLD.roomSize + row.y, row.z]
	};
}

type Queued = { events: FightSoundEvent[]; actors: Pair; tick: number };
type Poses = {
	fightSoundSources(key: string): Float64Array;
	fightSoundTick(key: string): number | undefined;
};

/** Follow the displayed pose between room updates. Only a confirmed
 * event can schedule an impact. Cancel an unfinished breath when the
 * move is interrupted or the pair leaves the scene. */
export class FightAudio {
	private pending = new Map<string, Queued>();
	private observed = new Map<string, number>();

	clear(key?: string) {
		if (key === undefined) {
			this.pending.clear();
			this.observed.clear();
		} else {
			this.pending.delete(key);
			this.observed.delete(key);
		}
	}

	observe(key: string, previous: Status | undefined, state: Status, owner: Drawn, resident: Drawn) {
		if (previous && previous.tick >= state.tick) return;
		// The field may have kept decoding snapshots while sound was
		// disabled. A cleared track cannot claim to have watched them.
		const watching = previous !== undefined && this.observed.get(key) === previous.tick;
		const events = fightSoundEvents(previous, state, watching);
		this.observed.set(key, state.tick);
		const prior = this.pending.get(key);
		if (prior && previous) {
			for (const e of prior.events) {
				if (e.name === 'fightEffort') {
					if (!continues(previous, state, e.side) || state.tick - e.tick > 3) continue;
				} else if (state.tick - e.tick > WATCHED_TICKS) continue;
				events.push(e);
			}
		}
		if (events.length) this.pending.set(key, { events, actors: [actor(owner), actor(resident)], tick: state.tick });
		else this.pending.delete(key);
	}

	play(view: Poses, emit: PlaceSound) {
		if (!this.pending.size) return;
		const poses = new Map<string, Float64Array>();
		const sources = (key: string) => {
			let pose = poses.get(key);
			if (!pose) {
				pose = view.fightSoundSources(key);
				poses.set(key, pose);
			}
			return pose;
		};
		// Listen from the player's head even as it dips below standing
		// height. The camera supplies the orientation in either view.
		let ear: Vec3 | undefined;
		for (const [key, pending] of this.pending) {
			const tick = view.fightSoundTick(key) ?? pending.tick;
			let keep = 0;
			for (const e of pending.events) {
				if (e.name !== 'fightEffort' && tick - e.tick > WATCHED_TICKS) continue;
				if (tick + 0.001 < e.tick) {
					pending.events[keep++] = e;
					continue;
				}
				if (!poses.has('controlled')) {
					const local = sources('controlled');
					if (local.length === 16 && local.every(Number.isFinite)) ear = [local[1], local[2], local[3]];
				}
				const { name, point, kind, level } = placeFightSound(e, pending.actors, sources);
				emit(name, point, kind, level, ear);
			}
			pending.events.length = keep;
			if (!keep) this.pending.delete(key);
		}
	}
}
