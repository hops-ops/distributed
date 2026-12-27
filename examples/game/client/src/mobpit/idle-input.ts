import type { PendingInput } from '@hops-ops/distributed/game';
import { BUTTON, type PitInput, type PlayerFields } from '#mobpit';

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

/** Only collapse repeats. Always send a release, a change in exploration
 * mode and every step used to finish motion or advance the jump buffer. */
export function canSkipIdle(
	body: Motion, input: PitInput, pending: readonly PendingInput<PitInput>[] | undefined, sinceSendMs: number
): boolean {
	if (!pending || pending.length < BACKLOG || sinceSendMs >= REFRESH_MS) return false;
	if (body.vx || body.vy || body.vz || body.air || body.cd || body.dash || body.buf ||
		body.held || body.travel || body.dead) return false;
	// A stationary third-person player turns the camera locally. Aim and
	// all other actions set a button and must reach the room.
	const previous = pending[pending.length - 1].input;
	return idle(input) && idle(previous) && input.buttons === previous.buttons;
}
