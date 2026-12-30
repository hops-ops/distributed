import { AIRFIELD_ZONE, BUTTON, PIT_RULES, PIT_WORLD, type PitInput, type PlayerFields } from '#mobpit';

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
