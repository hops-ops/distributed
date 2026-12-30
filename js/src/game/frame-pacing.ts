/** Keep control input independent of the GPU. queue.submit() can block
 * synchronously when the browser has accumulated several frames, including
 * on a hardware adapter. A completion covers the entire frame, shadows,
 * postprocessing and blit. */
type Device = {
	adapterInfo?: { isFallbackAdapter?: boolean; vendor?: string; architecture?: string; description?: string };
	queue: { onSubmittedWorkDone(): Promise<void> };
};

// Some browsers identify the software device by name only. Use the same
// check for every canvas sharing a device.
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
	private device: Device | undefined;
	private generation = 0;
	private outstanding = 0;
	private level = 2;
	private atLimit = false;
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
			this.generation++;
			this.device = device;
			this.outstanding = 0;
			this.level = 2;
			this.atLimit = false;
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

	/** Shed optional GPU work at the lowest budget. Wait for recovery to
	 * the initial budget before restoring it to avoid toggling every step. */
	get constrained(): boolean { return this.atLimit; }

	get pixels(): number { return (softwareAdapter(this.device) ? SOFTWARE_PIXELS : PIXELS)[this.level]; }

	/** Share the frame's completion fence with cold-start readiness. */
	submitted(now = performance.now(), completed?: (start: number, elapsed: number) => void, visible = true) {
		const device = this.device;
		if (!device) return;
		this.noteActivity(now);
		this.outstanding++;
		this.frames++;
		// A device may be detached and then reused before its old fence settles.
		const generation = this.generation;
		const release = () => {
			if (this.generation !== generation) return;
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
		if (this.level === 0) this.atLimit = true;
		else if (this.level >= 2) this.atLimit = false;
		this.start = now;
		this.slow = this.fast = this.samples = this.blocked = 0;
	}

	stats() {
		return { inFlight: this.outstanding, latency: this.latency, peak: this.longest,
			submitted: this.frames, skipped: this.skipped, pixels: this.pixels };
	}
}
