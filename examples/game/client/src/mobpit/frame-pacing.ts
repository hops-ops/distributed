/** Keep control input independent of the GPU. queue.submit() can block
 * synchronously when the browser has accumulated several frames, including
 * on a hardware adapter. A completion covers the entire frame, shadows,
 * postprocessing and blit. */
type Device = {
	adapterInfo?: { isFallbackAdapter?: boolean };
	queue: { onSubmittedWorkDone(): Promise<void> };
};

// Initial ceiling matches the WebGPU mount. Only sustained pressure
// lowers it. A smaller canvas always renders at native pixel density.
const PIXELS = [1_036_800, 1_474_560, 2_304_000, 3_145_728];

export class FramePacing {
	private device?: Device;
	private outstanding = 0;
	private level = 2;
	private start = 0;
	private slow = 0;
	private fast = 0;
	private samples = 0;
	private blocked = 0;
	private latency = 0;
	private longest = 0;
	private frames = 0;
	private skipped = 0;

	canRender(device: Device | undefined): boolean {
		if (device !== this.device) {
			this.device = device;
			this.outstanding = 0;
			this.level = 2;
			this.start = 0;
			this.slow = this.fast = this.samples = this.blocked = 0;
			this.latency = this.longest = this.frames = this.skipped = 0;
		}
		if (!device || this.outstanding < (device.adapterInfo?.isFallbackAdapter ? 1 : 2)) return true;
		this.blocked++;
		this.skipped++;
		return false;
	}

	get pixels(): number { return PIXELS[this.level]; }

	submitted(now = performance.now(), completed?: (start: number, elapsed: number) => void): void {
		const device = this.device;
		if (!device) return;
		this.outstanding++;
		this.frames++;
		const release = () => {
			if (this.device !== device) return;
			this.outstanding--;
			const end = performance.now();
			this.completed(now, end);
			completed?.(now, end - now);
		};
		void device.queue.onSubmittedWorkDone().then(release, release);
	}

	private completed(submitted: number, now: number): void {
		const latency = now - submitted;
		this.longest = Math.max(this.longest, latency);
		this.latency += (latency - this.latency) * (this.samples ? 0.15 : 1);
		if (!this.start || now - this.start > 12_000) this.start = now;
		this.samples++;
		if (latency > 36) this.slow++;
		if (latency < 16) this.fast++;
		// Isolated long frames can be shader compilation or a background
		// tab. Require a full window of evidence before reallocating.
		if (now - this.start < 1800 || this.samples < 12) return;
		if (this.slow * 3 > this.samples || (this.blocked > this.samples && this.slow > 2)) {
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

	pause(): void {
		this.callback = this.draw = this.reply = undefined;
		this.ack = undefined;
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
				this.count = this.stalls = 0;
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

	// Work submitted before boarding or a visibility change can finish
	// during a later ride. Only time submissions from this uninterrupted leg.
	readonly completed = (start: number, elapsed: number): void => {
		if (start >= this.since) this.gaps.queue = Math.max(this.gaps.queue, elapsed);
	};

	stats() {
		return { ...this.gaps, frames: this.count, stalls: this.stalls };
	}
}
