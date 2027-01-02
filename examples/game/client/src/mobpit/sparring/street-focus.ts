import { DOWN, EVADE, GRAB, GUARD, HEAVY, LEFT, LIGHT, RIGHT, UP, type Status } from './moves.ts';
import { MODIFIER, type FieldInput } from './field-input.ts';

export interface Pedestrian {
	id: number;
	x: number;
	y: number;
	z: number;
	vx: number;
	vy: number;
	distance: number;
	hp: number;
	hostile: boolean;
	running?: boolean;
	stumble?: number;
	knockdown?: number;
	available: boolean;
	visible: boolean;
}

export interface Point { x: number; y: number }

export const angle = (rad: number) => Math.atan2(Math.sin(rad), Math.cos(rad));

/** The third-person lens has a 0.8 radian vertical field. A fixed
 * shoulder angle puts the target outside a portrait view. Budget about
 * 60% of the half-width for their centre and leave room for a stride.
 * Use conservative depth for a tilted camera and a subject off axis. */
export function shoulderAngle(desired: number, gap: number, zoom: number, aspect: number) {
	const depth = 0.8 * zoom + 0.75 * gap;
	const width = 0.62 * Math.tan(0.4) * aspect * depth;
	return Math.min(desired, width / Math.max(0.01, gap));
}

/** Allow the landing to turn clear of obstacles before adjusting the
 * view. A full quarter-turn takes just under half a second. Ground
 * exchanges need a slower adjustment than the initial approach. */
export function pairedOrbitRate(action: string, age: number, focused = false) {
	switch (action) {
		// Keep the last few degrees of a focus turn as a punch starts.
		// The camera is also the aim for a free strike, so leave it alone.
		case 'Jab': case 'Cross': case 'Hook': case 'Uppercut':
		case 'BodyShot': case 'Knee': case 'Kick': return focused ? 3.2 : 0;
		case 'Reach': case 'Shoot': case 'Clinch': return 2.2;
		case 'Slam': case 'Reap': case 'Hip': case 'Shoulder': case 'Double':
			return age >= 15 ? 1.3 : 0;
		case 'Mount': case 'Control': case 'Ground': case 'Bridge': return 1.3;
		default: return 0;
	}
}

export function orbitStep(error: number, rate: number, dt: number) {
	if (Math.abs(error) <= 0.015) return 0;
	return Math.sign(error) * Math.min(rate * dt, Math.abs(error) * (1 - Math.exp(-10 * dt)));
}

/** A clean grip can turn into an end-on view when the pair pivots
 * to clear a wall. Measure either end of their shared axis, since a
 * throw can swap who is closest. Leave a clear view alone. */
export function gripCorrection(yaw: number, heading: number, shoulder: number, reveal = 0.84) {
	const offset = angle(2 * (yaw - heading)) / 2;
	if (Math.abs(offset) >= reveal) return 0;
	const side = Math.abs(offset) < 0.08 ? shoulder : Math.sign(offset);
	return side * reveal - offset;
}

/** Camera focus is independent of provocation. Prefer the person nearest
 * the sight line. Stick direction can pick a different person on a strike. */
export function choosePerson(people: Pedestrian[], me: Point, toward: Point, reach = 5, direct = false) {
	let best: Pedestrian | undefined, score = -Infinity;
	const length = Math.hypot(toward.x, toward.y) || 1;
	for (const p of people) {
		if (!p.available || p.stumble || p.knockdown || p.distance > reach) continue;
		const dot = ((p.x - me.x) * toward.x + (p.y - me.y) * toward.y) / (length * Math.max(0.01, p.distance));
		if (direct && p.distance > 1.2 && dot < 0.15) continue;
		if (!direct && !p.visible) continue;
		const value = dot - p.distance * (direct ? 0.35 : 0.14) + (p.hostile ? 0.1 : 0);
		if (value > score || value === score && p.id < best!.id) {
			best = p;
			score = value;
		}
	}
	return best;
}

export function landedThrow(s: Status) {
	return s.lead === 0 && s.event.kind === 'Landed' && s.event.who === 0 && s.event.action === s.action[0] &&
		['Hip', 'Shoulder', 'Slam', 'Reap'].includes(s.action[0]);
}

/** Without a lock, a deliberate turn and new strike can leave the
 * current target on contact. Preserve a straight combo, grip choices
 * and the mount button, and never redirect a press while being hit. */
export function redirectStrike(
	s: Status, keys: number, rival: number, people: Pedestrian[], me: Point, toward: Point
) {
	if (!(keys & (LIGHT | HEAVY)) || s.mount || s.event.kind !== 'Landed' ||
		s.event.who !== 0 || s.event.action !== s.action[0]) return;
	const down = landedThrow(s);
	if (!down && (s.lead !== null || !['Jab', 'Cross', 'Hook', 'BodyShot', 'Uppercut'].includes(s.action[0]))) return;
	const length = Math.hypot(toward.x, toward.y);
	if (length < 76) return;
	const dot = (p: Pedestrian) => ((p.x - me.x) * toward.x + (p.y - me.y) * toward.y) /
		(length * Math.max(0.01, p.distance));
	const first = people.find(p => p.id === rival);
	const threshold = !down && first ? Math.max(0.82, dot(first) + 0.32) : 0.82;
	const aimed = people.filter(p => p.id !== rival && dot(p) >= threshold);
	return choosePerson(aimed, me, toward, 2.5, true);
}

/** A flick moves in screen order, wrapping across the back of the orbit. */
export function cyclePerson(people: Pedestrian[], me: Point, current: number, direction: number) {
	const allowed = people.filter(p => p.available && (p.id === current || !p.stumble && !p.knockdown && p.distance <= 5));
	const heading = (p: Point) => Math.atan2(p.y - me.y, p.x - me.x);
	allowed.sort((a, b) => heading(b) - heading(a) || a.id - b.id);
	const index = allowed.findIndex(p => p.id === current);
	return allowed[(index + Math.sign(direction) + allowed.length) % allowed.length];
}

/** Send an intended heading, never a requested destination. The room
 * chooses how much of the turn and landing will actually fit. */
export function throwHeading(bits: number, forward: Point) {
	const x = Number(!!(bits & RIGHT)) - Number(!!(bits & LEFT));
	const y = Number(!!(bits & UP)) - Number(!!(bits & DOWN));
	return Math.atan2(y * forward.y - x * forward.x, y * forward.x + x * forward.y);
}

/** A run has to precede the press. Auto-closing an ordinary jab should
 * never promote it to a running strike. The room rechecks the approach. */
export function runningToward(me: Point & { vx?: number; vy?: number }, p: Point, move?: Point) {
	const dx = p.x - me.x, dy = p.y - me.y, gap = Math.hypot(dx, dy);
	if (gap < 0.85 || gap > 2.5 || (me.vx ?? 0) * dx + (me.vy ?? 0) * dy <= 3.25 * gap) return false;
	if (!move) return true;
	const input = Math.hypot(move.x, move.y);
	return input > 78 && move.x * dx + move.y * dy > 0.73 * input * gap;
}

/** Brake only the part of the input that would take one body through
 * another. Sidesteps, retreat and the normal motor's acceleration survive. */
export function approachLimit(me: Point, people: Pedestrian[], lock: number, mx: number, my: number, landing?: number) {
	for (const p of people) {
		const fallen = p.id === landing || p.knockdown || p.stumble;
		if (!p.available && !fallen) continue;
		const dx = p.x - me.x, dy = p.y - me.y, gap = Math.hypot(dx, dy);
		if (gap < 0.001 || gap > 1.45) continue;
		const toward = (mx * dx + my * dy) / gap;
		const room = gap - (fallen ? 0.8 : p.id === lock ? 0.86 : 0.66);
		const excess = toward - Math.max(0, room * 240);
		if (excess <= 0) continue;
		if (fallen) {
			// Redirect the stride along the clearer side of a fallen
			// body. Walking straight out of a throw must not brake to
			// zero, move through their torso, or accelerate the stick.
			const side = (my * dx - mx * dy) / gap;
			const forward = toward - excess;
			const across = Math.sign(side || 1) * Math.sqrt(Math.max(0, mx * mx + my * my - forward * forward));
			mx = (forward * dx - across * dy) / gap;
			my = (forward * dy + across * dx) / gap;
			continue;
		}
		mx -= excess * dx / gap;
		my -= excess * dy / gap;
	}
	const axis = (v: number) => Math.max(-127, Math.min(127, Math.round(v)));
	return { mx: axis(mx), my: axis(my) };
}

export type Attempt = { id: number; keys: number; running: boolean; until: number; sent?: number; retried?: boolean;
	step?: Point & { at: number; blockedMs: number };
	opener?: number;
	queued?: { keys: number; yaw: number } };

// Reserve up to three ticks of travel for a departing walker. Zero
// hands the command to the room, which checks the actual position.
export function entryStrength(a: Attempt, p: Pedestrian, heading: Point, gap: number) {
	if (a.running) return gap > 1.48 ? 127 : 0;
	const reach = a.retried ? 0.87 : a.keys & GRAB ? (a.keys & MODIFIER ? 1.2 : 1.01) : 0.95;
	const retreat = p.vx * heading.x + p.vy * heading.y;
	const range = Math.max(0.8, reach - Math.min(0.15, Math.max(0, retreat * 0.1)));
	if (gap <= range) return 0;
	// Brake relative to the pedestrian. The usual minimum drive (74)
	// alone matches the 2.9 m/s step away from a fight. Leave 1.5 m/s
	// to close on them, up to the normal motor's 5 m/s at full stick.
	const catchUp = (retreat + 1.5) * 127 / 5;
	return Math.min(127, Math.max(catchUp, 74 + 100 * (gap - range)));
}

/** A car can roll into an otherwise clear approach. Give control back
 * promptly if the player stops making actual steps. A moving target
 * alone is not evidence that the player can get past the obstacle. */
export function approachBlocked(attempt: Attempt, me: Point, now: number) {
	const p = attempt.step;
	if (!p || Math.hypot(me.x - p.x, me.y - p.y) >= 0.18) {
		attempt.step = { x: me.x, y: me.y, at: now, blockedMs: 0 };
		return false;
	}
	// No samples arrive during a compositor stall. Credit at most
	// three room ticks per sample. The overall approach still expires
	// on the wall clock even if the browser stops drawing altogether.
	p.blockedMs += Math.min(100, now - p.at);
	p.at = now;
	return p.blockedMs >= 460;
}

type StreetContact = { rival: number; action: number; mobile: boolean };
const STRIKE = LIGHT | HEAVY | GRAB, ACTIONS = STRIKE | GUARD | EVADE;

/** A mobile windup can precede the first attack frame. Seeing the person
 * is not an acknowledgement of a command we haven't sent. */
export function attemptDisposition(attempt: Attempt | undefined, row: StreetContact) {
	if (!attempt) return 'keep';
	if (attempt.id === row.rival && (!row.mobile || attempt.sent !== undefined)) return 'accepted';
	return row.mobile ? 'keep' : 'abandon';
}

/** A pending approach can proceed during any mobile windup. Once guard
 * was sent, its release still needs an explicit frame for that action. */
export function contactInput(
	row: StreetContact, attempt: Attempt | undefined, locked: number, keys: number, guardAction: number | undefined
) {
	if (!row.mobile || guardAction === row.action && !(keys & ACTIONS)) return 'play';
	if (attempt || locked && locked !== row.rival && keys & STRIKE) return 'approach';
	return keys & ACTIONS ? 'play' : 'walk';
}

/** Refusing a move also invalidates its buffered follow-ups after the
 * opening attack has been acknowledged. Only a reach retry keeps them. */
export function refuseAttempt(
	reason: number, attempt: Attempt | undefined, now: number, input: Pick<FieldInput, 'discardActions' | 'restoreAttack'>
): Attempt | undefined {
	if (reason === 2 && attempt?.sent !== undefined && !attempt.retried && attempt.keys & STRIKE) {
		const retry = { ...attempt, running: false, sent: undefined, retried: true, until: now + 760 };
		delete retry.step;
		delete retry.opener;
		if (retry.queued) {
			input.restoreAttack(retry.queued.keys);
			delete retry.queued;
		}
		return retry;
	}
	input.discardActions();
}
