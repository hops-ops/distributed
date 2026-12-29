import type { PendingInput } from '@hops-ops/distributed/game';
import { AIRFIELD_ZONE, BUTTON, PIT_RULES, PIT_WORLD, type PitInput, type PlayerFields } from '#mobpit';

type Motion = Pick<PlayerFields,
	'vx' | 'vy' | 'vz' | 'dash' | 'cd' | 'air' | 'held' | 'buf' | 'travel' | 'dead'>;

// At 30 Hz this is 400 ms of commands waiting for the room. Without
// backpressure even a stationary player can put thousands of idle frames
// ahead of a pet order. Keep sending twice a second through a long stall.
const BACKLOG = 12;
const REFRESH_MS = 500;

function idle(input: PitInput): boolean {
	return input.mx === 0 && input.my === 0 && input.shot === 0 && input.delayMs === 0 &&
		(input.buttons & ~BUTTON.explore) === 0;
}

/** The room no longer needs command steps to finish a move or a cooldown. */
export function settled(body: Motion, input: PitInput): boolean {
	return !body.vx && !body.vy && !body.vz && !body.air && !body.cd && !body.dash && !body.buf &&
		!body.held && !body.travel && !body.dead && idle(input);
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

/** Only collapse repeats. Always send a release, a change in exploration
 * mode and every step used to finish motion or advance the jump buffer. */
export function canSkipIdle(
	body: Motion, input: PitInput, pending: readonly PendingInput<PitInput>[] | undefined, sinceSendMs: number
): boolean {
	if (!pending || pending.length < BACKLOG || sinceSendMs >= REFRESH_MS) return false;
	// A stationary third-person player turns the camera locally. Aim and
	// all other actions set a button and must reach the room.
	const previous = pending[pending.length - 1].input;
	return settled(body, input) && idle(previous) && input.buttons === previous.buttons;
}
