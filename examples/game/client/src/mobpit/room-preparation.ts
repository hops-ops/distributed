import type { PitRoomContext } from '#mobpit';

const keyOf = ({ seed, x, y }: PitRoomContext) => `${seed}:${x}:${y}`;

/** All four sides are passable. A closed side still has a doorway at the centre.
 * Only one strip outside the visible square is exposed per crossing. */
export function nextRooms(at: PitRoomContext, radius: number) {
	const jobs = [];
	for (const [dx, dy] of [[1, 0], [-1, 0], [0, 1], [0, -1]]) {
		for (let offset = -radius; offset <= radius; offset++) {
			const job = {
				seed: at.seed,
				x: at.x + dx * (radius + 1) + dy * offset,
				y: at.y + dy * (radius + 1) + dx * offset
			};
			jobs.push({ key: keyOf(job), job, priority: () => Math.abs(offset) });
		}
	}
	return jobs;
}
