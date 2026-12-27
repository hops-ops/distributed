// Meridian's fixed timing windows. The render loop samples only frames
// actually submitted to WebGPU. Command ticks can keep running during
// backpressure so shot() accepts the time of that particular input step.
/** Frame intervals kept: over a minute at 60 frames a second. */
export const FRAME_RING = 4096;
/** Input-to-flash delays kept. */
export const FLASH_RING = 256;
/** A press pairs with a shot that leaves within this long (ms). Longer means the press did not fire. */
export const PRESS_WINDOW_MS = 500;
/** A flash not submitted this long (ms) after its shot is counted as never shown. */
export const FLASH_GIVE_UP_MS = 1000;

export const FIRST_EVENTS = ['shot', 'hit', 'reload', 'blast'] as const;
export type FirstEvent = (typeof FIRST_EVENTS)[number];

/** The last `size` values pushed, in a fixed buffer. */
export class Ring {
	readonly values: Float64Array;
	/** Values pushed since the last clear, including those overwritten. */
	pushed = 0;
	#next = 0;
	constructor(size: number) {
		this.values = new Float64Array(size);
	}
	get count() {
		return Math.min(this.pushed, this.values.length);
	}
	push(value: number) {
		this.values[this.#next] = value;
		this.#next = (this.#next + 1) % this.values.length;
		this.pushed++;
	}
	clear() {
		this.pushed = this.#next = 0;
	}
	/** A sorted copy of the kept values. Allocates: for snapshots, not the frame loop. */
	sorted(): Float64Array {
		return this.values.slice(0, this.count).sort();
	}
}

/** Nearest-rank percentile (0 < p <= 1) of ascending values. Undefined when there are none. */
export function percentile(sorted: ArrayLike<number>, p: number): number | undefined {
	if (!sorted.length) return;
	const rank = Math.ceil(p * sorted.length - 1e-9);
	return sorted[Math.min(sorted.length, Math.max(1, rank)) - 1];
}

export type Spread = { count: number; median?: number; p95?: number; p99?: number; max?: number };

export function spread(ring: Ring): Spread {
	const s = ring.sorted();
	const r = (v: number | undefined) => (v === undefined ? undefined : Math.round(v * 100) / 100);
	return {
		count: s.length,
		median: r(percentile(s, 0.5)),
		p95: r(percentile(s, 0.95)),
		p99: r(percentile(s, 0.99)),
		max: r(s[s.length - 1])
	};
}

export type PerfSnapshot = {
	/** Intervals between frames that began while a firearm was drawn (ms). */
	frames: Spread;
	/** From a trigger's input event to the start of the frame after the one that drew its flash (ms). */
	inputToFlash: Spread;
	/** From a trigger's input event to the command that emitted the shot (ms). */
	inputToShot: Spread;
	/** Shots from a press whose flash was never drawn (a scope hides it). */
	unflashed: number;
	/** The interval of the frame in which each event first happened (ms), since the page loaded. */
	first: Record<FirstEvent, number | undefined>;
	/** The same frames' own work, from their start to their render's submission (ms): the cost without the wait for the screen. */
	firstWork: Record<FirstEvent, number | undefined>;
};

export class ArmsPerf {
	/** A firearm is drawn this frame. The frame's interval counts only then. */
	armed = false;
	readonly frames = new Ring(FRAME_RING);
	readonly flashes = new Ring(FLASH_RING);
	readonly toShot = new Ring(FLASH_RING);
	unflashed = 0;

	readonly #first = new Float64Array(FIRST_EVENTS.length).fill(NaN);
	readonly #firstWork = new Float64Array(FIRST_EVENTS.length).fill(NaN);
	#began = NaN;
	#work = NaN;
	/** First events of this frame, by bit, charged the frame's interval at the next `begin`. */
	#marked = 0;
	#frameAt = NaN;
	#press = NaN;
	/** The press time of a shot that has left and whose flash is not yet presented. */
	#awaiting = NaN;
	#shotAt = NaN;
	#drawn = false;

	/** A frame starts (ms, the clock of performance.now() and of input events). The next frame is a presentation estimate. */
	begin(at: number) {
		const last = this.#frameAt,
			work = this.#work;
		this.#frameAt = at;
		this.#began = at;
		this.#work = NaN;
		if (Number.isNaN(last)) return;
		const interval = at - last;
		if (this.armed) this.frames.push(interval);
		if (this.#marked) {
			for (let i = 0; i < FIRST_EVENTS.length; i++) {
				if (!(this.#marked & (1 << i)) || !Number.isNaN(this.#first[i])) continue;
				this.#first[i] = interval;
				this.#firstWork[i] = work;
			}
			this.#marked = 0;
		}
		// This estimates presentation latency without waiting for the GPU.
		if (!Number.isNaN(this.#awaiting)) {
			if (this.#drawn) {
				this.flashes.push(at - this.#awaiting);
				this.#awaiting = NaN;
			} else if (at - this.#shotAt > FLASH_GIVE_UP_MS) {
				this.unflashed++;
				this.#awaiting = NaN;
			}
		}
		this.#drawn = false;
	}

	/** The frame's render has been submitted (ms, the same clock). */
	end(at: number) {
		this.#work = at - this.#began;
	}

	/** A trigger was pressed, at its input event's own time. */
	press(at: number) {
		this.#press = at;
	}

	/** A shot left this frame. The first after a press waits for its flash. */
	shot(at = this.#frameAt) {
		const press = this.#press;
		this.#press = NaN;
		if (
			!Number.isFinite(press) ||
			!Number.isFinite(at) ||
			at < press ||
			!Number.isNaN(this.#awaiting) ||
			at - press > PRESS_WINDOW_MS
		)
			return;
		this.#awaiting = press;
		this.#shotAt = at;
		this.#drawn = false;
		this.toShot.push(at - press);
	}

	/** A muzzle flash was submitted in this frame's render. */
	drawn() {
		this.#drawn = true;
	}

	/** Something happened in this frame that a first time could make slow. */
	first(event: FirstEvent) {
		const i = FIRST_EVENTS.indexOf(event);
		if (Number.isNaN(this.#first[i])) this.#marked |= 1 << i;
	}

	/** Start a fresh window of frames and flashes. First events stay: they are first since the page loaded. */
	reset() {
		this.frames.clear();
		this.flashes.clear();
		this.toShot.clear();
		this.unflashed = 0;
		this.#press = this.#awaiting = NaN;
	}

	snapshot(): PerfSnapshot {
		const ms = (v: number) => (Number.isNaN(v) ? undefined : Math.round(v * 100) / 100);
		const first = {} as Record<FirstEvent, number | undefined>,
			firstWork = {} as Record<FirstEvent, number | undefined>;
		FIRST_EVENTS.forEach((e, i) => ((first[e] = ms(this.#first[i])), (firstWork[e] = ms(this.#firstWork[i]))));
		return {
			frames: spread(this.frames),
			inputToFlash: spread(this.flashes),
			inputToShot: spread(this.toShot),
			unflashed: this.unflashed,
			first,
			firstWork
		};
	}
}
