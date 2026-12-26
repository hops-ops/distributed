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

	submitted(now = performance.now()): void {
		const device = this.device;
		if (!device) return;
		this.outstanding++;
		this.frames++;
		const release = () => {
			if (this.device !== device) return;
			this.outstanding--;
			this.completed(now, performance.now());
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
