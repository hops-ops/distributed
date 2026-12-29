/** Keep control input independent of the GPU. queue.submit() can block
 * synchronously when the browser has accumulated several frames, including
 * on a hardware adapter. A completion covers the entire frame, shadows,
 * postprocessing and blit. */
type Device = {
	adapterInfo?: { isFallbackAdapter?: boolean; vendor?: string; architecture?: string; description?: string };
	queue: { onSubmittedWorkDone(): Promise<void> };
};

// Some browsers identify the software device by name only. Both the world
// and the separate fitting room must agree on how much work to submit.
const SOFTWARE = /swiftshader|llvmpipe|software/i;
export function softwareAdapter(device?: Device): boolean {
	const info = device?.adapterInfo;
	return !!info && (!!info.isFallbackAdapter || SOFTWARE.test(info.architecture ?? '') ||
		SOFTWARE.test(info.vendor ?? '') || SOFTWARE.test(info.description ?? ''));
}

// Initial ceiling matches the WebGPU mount. Only sustained pressure
// lowers it. A smaller canvas always renders at native pixel density.
const PIXELS = [1_036_800, 1_474_560, 2_304_000, 3_145_728];
// A software rasterizer shares CPU time with prediction and the worklet.
// Start at 960×540 and adapt between 640×360 and 1280×720. This scales
// the scene backing buffer only. DOM sights and input stay in CSS pixels.
const SOFTWARE_PIXELS = [230_400, 331_776, 518_400, 921_600];

export class FramePacing {
	private device?: Device;
	private outstanding = 0;
	private level = 2;
	private start = 0;
	private lastActivity = 0;
	private slow = 0;
	private fast = 0;
	private samples = 0;
	private blocked = 0;
	private lastBlockedFrame = -1;
	private latency = 0;
	private longest = 0;
	private frames = 0;
	private skipped = 0;

	// A tab can pause with work in flight. A busy software renderer can
	// also take seconds per frame, but keeps trying to get a free slot.
	private noteActivity(now: number) {
		if (now - this.lastActivity > 12_000) this.start = 0;
		this.lastActivity = now;
	}

	canRender(device: Device | undefined): boolean {
		if (device !== this.device) {
			this.device = device;
			this.outstanding = 0;
			this.level = 2;
			this.start = 0;
			this.slow = this.fast = this.samples = this.blocked = 0;
			this.latency = this.longest = this.frames = this.skipped = 0;
			this.lastBlockedFrame = -1;
		}
		if (!device || this.outstanding < (softwareAdapter(device) ? 1 : 2)) return true;
		this.noteActivity(performance.now());
		// A single shader compilation can block dozens of callbacks.
		// Count one interruption per submitted frame for the controller.
		if (this.lastBlockedFrame !== this.frames) {
			this.lastBlockedFrame = this.frames;
			this.blocked++;
		}
		this.skipped++;
		return false;
	}

	get softwareBusy(): boolean {
		return this.outstanding > 0 && softwareAdapter(this.device);
	}

	get pixels(): number { return (softwareAdapter(this.device) ? SOFTWARE_PIXELS : PIXELS)[this.level]; }

	/** Share the frame's completion fence with cold-start readiness. */
	submitted(now = performance.now(), completed?: (start: number, elapsed: number) => void, visible = true) {
		const device = this.device;
		if (!device) return;
		this.noteActivity(now);
		this.outstanding++;
		this.frames++;
		const release = () => {
			if (this.device !== device) return;
			this.outstanding--;
			const end = performance.now();
			this.completed(now, end, visible);
			completed?.(now, end - now);
		};
		const queued = device.queue.onSubmittedWorkDone();
		void queued.then(release, release);
		return queued;
	}

	private completed(submitted: number, now: number, visible: boolean): void {
		this.noteActivity(now);
		const latency = now - submitted;
		this.longest = Math.max(this.longest, latency);
		this.latency += (latency - this.latency) * (this.samples ? 0.15 : 1);
		// Covered frames may lack whole materials or run at a fraction of
		// the display rate. Start a fresh quality window on return to play.
		if (!visible) {
			this.start = 0;
			return;
		}
		if (!this.start) {
			this.start = now;
			this.slow = this.fast = this.samples = this.blocked = 0;
		}
		this.samples++;
		if (latency > 36) this.slow++;
		if (latency < 16) this.fast++;
		// At 120 Hz even a queue that clears in 20 ms can repeatedly miss
		// a refresh. Respond to those misses as well as long completions.
		// Give recovery a longer window so brief clear views stay stable.
		const pressure = this.slow * 3 > this.samples || this.blocked * 4 > this.samples;
		if (this.samples < 12 || now - this.start < (pressure ? 900 : 2700)) return;
		if (pressure) {
			this.level = Math.max(0, this.level - 1);
		} else if (this.fast > 0.92 * this.samples && this.blocked < 0.03 * this.samples) {
			this.level = Math.min(PIXELS.length - 1, this.level + 1);
		}
		this.start = now;
		this.slow = this.fast = this.samples = this.blocked = 0;
	}

	stats() {
		return { inFlight: this.outstanding, latency: this.latency, peak: this.longest,
			submitted: this.frames, skipped: this.skipped, pixels: this.pixels };
	}
}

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
	/** A repeated command is stretched over several draws. The displayed
	 * car should follow that interpolation, even at full wheel speed. */
	stretched = false;
	private readonly capacity: number;

	constructor(capacity: number) {
		this.capacity = capacity;
	}

	reset(): void {
		this.previous = undefined;
		this.phase = 0;
		this.stretched = false;
	}

	// At 30 Hz a full replay buffer can account for just three seconds of
	// driving. A turn and its release can each interrupt a blend and
	// need an immediate repeat. Taper cubically over the last 40% of
	// the window so those steps are still available late in a handoff.
	// The rate floor limits any one blend to 69 ticks at capacity 90.
	private repeatRate(slots: number, window: number): number {
		if (slots <= 0) return 0;
		const fraction = Math.min(1, slots / window);
		return Math.max(0.6 / window, fraction * Math.min(1, 6 * fraction * fraction));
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
		const window = Math.max(1, this.capacity / 2 - reserve);
		const slots = this.capacity - reserve - pending;
		const rate = this.repeatRate(slots, window);
		if (changed || rate === 1) {
			// A turn or brake takes one tick. Start the stretched repeat
			// on the next tick so the car keeps moving while replies lag.
			// Never spend a reserved slot on that repeat.
			this.phase = changed && slots > 1 ? 1 - this.repeatRate(slots - 1, window) : 0;
		} else {
			this.phase += rate;
			if (this.phase < 1) return undefined;
			this.phase -= 1;
		}
		this.previous = input;
		this.stretched = !changed && rate < 1;
		if (!this.stretched) return tickMs;
		// During the steeper taper use the remaining phase and the
		// post-send rate to cover exactly the gap until the next step.
		// New input interrupts this blend.
		const ticks = rate > 1 / 3 ? 1 / rate :
			Math.ceil((1 - this.phase) / this.repeatRate(Math.max(1, slots - 1), window));
		return tickMs * Math.max(1, ticks);
	}
}
