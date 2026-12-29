/** Maxima from the current (or most recent) ride, including frames the
 * renderer deferred. A missing room acknowledgement is a different clock
 * from a missing animation callback or a backed-up draw queue. */
export class RideTimings {
	private active = false;
	private callback?: number;
	private draw?: number;
	private reply?: number;
	private ack?: number;
	private since = Infinity;
	private gaps = { frame: 0, draw: 0, cpu: 0, queue: 0, reply: 0 };
	private count = 0;
	private stalls = 0;
	private hold = 0;
	private movingSince?: number;
	private x = 0;
	private y = 0;

	pause(): void {
		this.callback = this.draw = this.reply = undefined;
		this.ack = this.movingSince = undefined;
		this.since = Infinity;
	}

	begin(time: number, ack: number | undefined): void {
		if (!this.active) return;
		if (this.callback !== undefined) this.gaps.frame = Math.max(this.gaps.frame, time - this.callback);
		this.callback = time;
		if (ack === undefined) this.reply = undefined;
		else {
			if (this.reply !== undefined) this.gaps.reply = Math.max(this.gaps.reply, time - this.reply);
			if (this.reply === undefined || ack !== this.ack) this.reply = time;
		}
		this.ack = ack;
	}

	drawn(driving: boolean, end: number): void {
		if (driving !== this.active) {
			this.pause();
			this.active = driving;
			if (driving) {
				this.gaps = { frame: 0, draw: 0, cpu: 0, queue: 0, reply: 0 };
				this.count = this.stalls = this.hold = 0;
			}
		}
		if (!driving) return;
		if (this.since === Infinity) this.since = end;
		if (this.draw !== undefined) {
			const gap = end - this.draw;
			this.gaps.draw = Math.max(this.gaps.draw, gap);
			if (gap >= 250) this.stalls++;
		}
		if (this.callback !== undefined) this.gaps.cpu = Math.max(this.gaps.cpu, end - this.callback);
		this.count++;
		this.draw = end;
	}

	/** A car can run up against the prediction limit while frames keep
	 * arriving. Track consecutive draws at the same world position with
	 * at least 2 m/s of reported speed, ignoring a genuine stop. */
	position(x: number, y: number, vx: number, vy: number): void {
		if (!this.active || this.draw === undefined || vx * vx + vy * vy < 4) {
			this.movingSince = undefined;
		} else if (this.movingSince === undefined || (x - this.x) ** 2 + (y - this.y) ** 2 >= 0.0001) {
			this.x = x;
			this.y = y;
			this.movingSince = this.draw;
		} else {
			this.hold = Math.max(this.hold, this.draw - this.movingSince);
		}
	}

	// Work submitted before boarding or a visibility change can finish
	// during a later ride. Only time submissions from this uninterrupted leg.
	readonly completed = (start: number, elapsed: number): void => {
		if (start >= this.since) this.gaps.queue = Math.max(this.gaps.queue, elapsed);
	};

	stats() {
		return { ...this.gaps, hold: this.hold, frames: this.count, stalls: this.stalls };
	}
}

type Controls = { mx: number; my: number; buttons: number; shot: number };

/** The room advances once per input. Past the replay limit the next
 * acknowledgement discards distance that only the client drove. Keep
 * sampling at the room rate, but taper repeats before that happens. */
export class DrivePacing {
	private previous?: Controls;
	private phase = 0;
	private readonly capacity: number;

	constructor(capacity: number) {
		this.capacity = capacity;
	}

	reset(): void {
		this.previous = undefined;
		this.phase = 0;
	}

	/** Interpolation time for this step, or undefined to hold a duplicate.
	 * The simulation step and the wire format are always fixed. */
	interval(input: Controls, pending: number, tickMs: number): number | undefined {
		const last = this.previous;
		const changed = !last || input.shot !== 0 || input.buttons !== last.buttons ||
			Math.abs(input.mx - last.mx) > 4 || Math.abs(input.my - last.my) > 4 ||
			Math.sign(input.mx) !== Math.sign(last.mx) || Math.sign(input.my) !== Math.sign(last.my);
		// Full rate through half the queue. Reserve four changes (e.g.
		// brake, release, turn, straighten) even if replies stop entirely.
		const reserve = Math.min(4, Math.floor(this.capacity / 4));
		const rate = Math.min(1, Math.max(0, (this.capacity - reserve - pending) / (this.capacity / 2 - reserve)));
		if (changed || rate === 1) {
			this.phase = 0;
		} else {
			this.phase += rate;
			if (this.phase < 1) return undefined;
			this.phase -= 1;
		}
		this.previous = input;
		// An urgent change always starts immediately. Repeated steps can
		// interpolate across the longer interval when the server falls behind.
		return changed ? tickMs : tickMs / Math.max(1 / 6, rate);
	}
}
