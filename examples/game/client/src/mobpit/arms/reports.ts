// The room sends the muzzle once per volley and repeats its coordinates
// with later contacts. A pellet can leave a crate or body on one tick
// and land on a different tick. Only an exit can continue into a report.
import type { ArmsHit, GunfireEvent } from '#mobpit';

type Point = Pick<ArmsHit, 'x' | 'y' | 'z'>;
type Tail = { from: Point; flown: number; exits: number };
type Trace = Tail & { hits: ArmsHit[] };
const EXIT = 7;

export class ReportedPaths {
	readonly #pending = new Map<string, { step: number; until: number; tails: Map<number, Tail> }>();

	clear() {
		this.#pending.clear();
	}

	read(zone: string, g: GunfireEvent) {
		const key = `${zone}/${g.source}/${g.by}/${g.shot}`;
		const now = performance.now();
		// The server retires a volley after 32 ticks at 30 Hz. Bound lost
		// or unwatched continuations even if no terminal hit reaches us.
		for (const [k, p] of this.#pending) if (p.until < now) this.#pending.delete(k);
		const prior = this.#pending.get(key);
		const tails = prior && g.step > prior.step ? prior.tails : new Map<number, Tail>();
		const paths = new Map<number, Trace>();
		for (const h of g.hits) {
			let trace = paths.get(h.round);
			if (!trace) {
				const head = tails.get(h.round) ?? { from: g, flown: 0, exits: 0 };
				trace = { ...head, hits: [] };
				paths.set(h.round, trace);
				tails.delete(h.round);
			}
			trace.hits.push(h);
		}
		for (const [round, trace] of paths) {
			if (trace.hits.at(-1)?.kind !== EXIT) continue;
			let { from, flown, exits } = trace;
			for (const h of trace.hits) {
				flown += Math.hypot(h.x - from.x, h.y - from.y, h.z - from.z);
				if (h.kind === EXIT) exits++;
				from = h;
			}
			tails.set(round, { from, flown, exits });
		}
		if (tails.size) this.#pending.set(key, { step: g.step, until: now + 2000, tails });
		else this.#pending.delete(key);
		return paths;
	}
}
