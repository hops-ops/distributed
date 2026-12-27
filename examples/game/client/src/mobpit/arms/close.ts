// A closing strike only steers normal input. The room checks the reach,
// arc and cover at contact. No target id or displacement goes on the wire.
import { MOVES } from './moves.ts';
import type { Sought } from './pad-aim.ts';
import { clear, type Point } from './sight.ts';

const CARRY_SECONDS = 0.4;
const inArc = (eye: Point, t: Sought, yaw: number) =>
	Math.cos(Math.atan2(t.z - eye.z, t.x - eye.x) - yaw) >= Math.cos(MOVES.strikeArc);
const visible = (eye: Point, t: Sought) => clear(eye, { x: t.x, y: t.y + t.height * 0.7, z: t.z });
const distance = (eye: Point, target: Point) => Math.hypot(target.x - eye.x, target.z - eye.z);

export class CloseStrike {
	private carrying?: { key: string; from: Point; until: number; ready: boolean };
	private last = -Infinity;

	cancel() {
		this.carrying = undefined;
	}

	begin(time: number, eye: Point, yaw: number, targets: readonly Sought[]) {
		if (this.carrying || time - this.last < MOVES.strikeRest) return;
		this.last = time;
		let best = MOVES.lungeFind;
		for (const t of targets) {
			const d = distance(eye, t);
			if (d > best || !inArc(eye, t, yaw) || !visible(eye, t)) continue;
			this.carrying = { key: t.key, from: eye, until: time + CARRY_SECONDS, ready: false };
			best = d;
		}
	}

	advance(time: number, eye: Point, yaw: number, targets: readonly Sought[], contact: boolean) {
		const l = this.carrying;
		if (!l) return { strike: contact };
		l.ready ||= contact;
		const t = targets.find((candidate) => candidate.key === l.key);
		if (t && time < l.until && distance(eye, l.from) < MOVES.lungeCarry - 0.1 && inArc(eye, t, yaw) && visible(eye, t)) {
			const d = distance(eye, t);
			if (d > MOVES.strikeReach * 0.6 + t.radius) {
				return {
					strike: false,
					stick: {
						mx: Math.round((127 * (t.x - eye.x)) / d),
						my: Math.round((127 * (t.z - eye.z)) / d)
					}
				};
			}
		}
		this.cancel();
		return { strike: l.ready };
	}
}
