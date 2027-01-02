import type { PlayableArrivalMetrics } from '@hops-ops/distributed/game';
import { AIRFIELD_ZONE, BUTTON, PIT_RULES, PIT_WORLD, type PitInput, type PlayerFields } from '#mobpit';
import { WRESTLE } from './sparring/field-input.ts';

/** Use the same quiet stance while either renderer is preparing the
 * first view. A handoff is live play and keeps the player's real input. */
export const exploreIdle: PitInput = {
	mx: 0, my: 0, buttons: BUTTON.explore, yaw: 0, pitch: 0, shot: 0, delayMs: 0
};

type Motion = Pick<PlayerFields,
	'vx' | 'vy' | 'vz' | 'dash' | 'cd' | 'air' | 'held' | 'buf' | 'travel' | 'dead'>;

function idle(input: PitInput): boolean {
	return input.mx === 0 && input.my === 0 && input.shot === 0 && input.delayMs === 0 &&
		(input.buttons & ~BUTTON.explore) === 0;
}

/** The room no longer needs command steps to finish a move or a cooldown. */
export function settled(body: Motion, input: PitInput): boolean {
	return !body.vx && !body.vy && !body.vz && !body.air && !body.cd && !body.dash && !body.buf &&
		!body.held && !body.travel && !body.dead && idle(input);
}

type Stance = Motion & Pick<PlayerFields, 'drive' | 'motor'>;
const resting = (body: Stance) => !body.drive && !body.motor && settled(body, exploreIdle);

/** Only the first visit can coalesce idle samples before a body arrives.
 * Once it does, keep stepping until both sides agree it is at rest.
 * A reconnect starts a new arrival, even in the same room. */
export function startupIdleKey(
	body: Stance, server: Stance | undefined,
	arrival: Pick<PlayableArrivalMetrics<string>, 'id' | 'kind' | 'status'> | undefined,
	characterOpen: boolean
): string | undefined {
	if (!arrival || arrival.status === 'cancelled' || (arrival.kind === 'handoff' && arrival.status === 'pending')) return;
	if (!server && !(arrival.kind === 'initial' && arrival.status === 'pending')) return;
	if (!resting(body) || (server && !resting(server))) return;
	return `startup:${arrival.id}:${arrival.status}:${characterOpen}`;
}

/** A stationary street player near someone they could fight needs
 * an immediate press, not a queue of duplicate stance commands. Both
 * motors must already have stopped, including after a doorway crossing. */
export function streetIdleBacklog(
	body: Stance, server: Stance | undefined, input: PitInput,
	arrival: Pick<PlayableArrivalMetrics<string>, 'status'> | undefined
): 0 | undefined {
	if (arrival?.status === 'playable' && server && resting(body) && resting(server) && idle(input)) return 0;
}

/** Paired Play commands use the room's own animation tick. Send the
 * first release and a periodic keepalive, but a repeated neutral sample
 * cannot advance the fight. Guard, movement, attacks, openers and tagged
 * follow-ups still own their outgoing ticks. */
export function idleFightKey(body: Motion, input: PitInput, room: string | undefined): string | undefined {
	// A pending opener can also emit ordinary idle frames. Keep sending
	// those until the motor has stopped so a running approach still brakes.
	if (settled(body, input)) return `waiting:${room}:${input.buttons}`;
	const fight = BUTTON.bedOne | BUTTON.bedTwo | BUTTON.noComp | BUTTON.aim;
	if ((input.buttons & ~BUTTON.explore) !== fight || input.mx !== 1 || input.my !== 0 ||
		!input.delayMs || (input.shot !== WRESTLE && input.shot !== 0)) return;
	return `fight:${room}:${input.delayMs}:${input.shot}`;
}

const PASSAGE_END = PIT_WORLD.roomSize / 2 + PIT_WORLD.passage;

/** Whether to leave this command frame out until the room has answered.
 * At the input limit the client would refuse the command. Ask first, so that
 * taps and queued orders are kept for the next frame.
 * A room hands a player over inside the passage. One who is stopped at its
 * end is in the next room already, and what is sent from there runs behind
 * the doorway as real steps. A car is predicted along the road behind the
 * doorway and does not stop. The airfield is larger than a room and has no
 * doorways. */
export function waitsForRoom(
	{ x, y, vx, vy }: Pick<PlayerFields, 'x' | 'y' | 'vx' | 'vy'>, room: string | undefined, unanswered: number
): boolean {
	const stopped = (at: number, speed: number) => Math.abs(at) > PASSAGE_END - 0.01 && speed === 0;
	return unanswered >= PIT_RULES.inputCapacity ||
		unanswered > 0 && room !== AIRFIELD_ZONE && (stopped(x, vx) || stopped(y, vy));
}
