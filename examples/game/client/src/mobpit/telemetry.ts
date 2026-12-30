/** Recent foreground gameplay only. No network writes, extra GPU fences or per-frame sorting. */
const WINDOW_MS = 5000;
const CAPACITY = 1024;

type Sample = {
	at: number;
	cpu: number;
	queue?: number;
	pending: number;
	waiting: number;
	rtt?: number;
	jitter?: number;
	corrections: number;
	distance: number;
	deferred: number;
};

function p95(values: number[]) {
	if (!values.length) return undefined;
	values.sort((a, b) => a - b);
	return values[Math.ceil(values.length * 0.95) - 1];
}

export class GameplayTelemetry {
	private samples: Sample[] = [];
	private count = 0;
	private corrections = 0;
	private distance = 0;
	private deferred = 0;

	reset() {
		this.count = this.corrections = this.distance = this.deferred = 0;
	}

	corrected(metres: number) {
		this.corrections++;
		this.distance = Math.max(this.distance, metres);
	}

	defer() {
		this.deferred++;
	}

	// Called once per submitted frame. CPU measures callback start through submission.
	submit(at: number, cpu: number, pending: number, waiting: number,
		clock?: { synced: boolean; rtt: number; jitter: number }) {
		const i = this.count++ % CAPACITY;
		const sample = this.samples[i] ??= {
			at, cpu, pending, waiting, corrections: 0, distance: 0, deferred: 0
		};
		sample.at = at;
		sample.cpu = cpu;
		sample.queue = undefined;
		sample.pending = pending;
		sample.waiting = waiting;
		sample.rtt = clock?.synced ? clock.rtt : undefined;
		sample.jitter = clock?.synced ? clock.jitter : undefined;
		sample.corrections = this.corrections;
		sample.distance = this.distance;
		sample.deferred = this.deferred;
		this.corrections = this.distance = this.deferred = 0;
	}

	// FramePacing allows at most two outstanding submissions. Match by timestamp
	// so a late completion after a hidden tab or device reset is harmless.
	completed(at: number, elapsed: number) {
		for (let i = this.count - 1; i >= Math.max(0, this.count - 2); i--) {
			const sample = this.samples[i % CAPACITY];
			if (sample.at === at) {
				sample.queue = elapsed;
				return;
			}
		}
	}

	snapshot(now: number) {
		const intervals: number[] = [], cpu: number[] = [], queue: number[] = [];
		const rtt: number[] = [], jitter: number[] = [];
		let latest: number | undefined;
		let duration = 0, stalls = 0, deferred = 0, corrections = 0, maxCorrection = 0;
		let pending = 0, waiting = 0;
		for (let i = this.count - 1; i >= Math.max(0, this.count - CAPACITY); i--) {
			const sample = this.samples[i % CAPACITY];
			if (now - sample.at > WINDOW_MS) break;
			if (latest !== undefined) {
				const interval = latest - sample.at;
				intervals.push(interval);
				duration += interval;
				if (interval >= 50) stalls++;
			}
			latest = sample.at;
			cpu.push(sample.cpu);
			if (sample.queue !== undefined) queue.push(sample.queue);
			if (sample.rtt !== undefined) rtt.push(sample.rtt);
			if (sample.jitter !== undefined) jitter.push(sample.jitter);
			deferred += sample.deferred;
			corrections += sample.corrections;
			maxCorrection = Math.max(maxCorrection, sample.distance);
			pending = Math.max(pending, sample.pending);
			waiting = Math.max(waiting, sample.waiting);
		}
		return {
			frames: cpu.length, durationMs: duration, fps: duration ? 1000 * intervals.length / duration : undefined,
			frameP95Ms: p95(intervals), cpuP95Ms: p95(cpu), queueP95Ms: p95(queue),
			rttP95Ms: p95(rtt), jitterP95Ms: p95(jitter), stalls, deferred,
			maxPending: pending, maxWaiting: waiting, corrections, maxCorrectionMetres: maxCorrection
		};
	}
}

type Report = ReturnType<GameplayTelemetry['snapshot']> & {
	width: number;
	height: number;
	shadows?: string;
};

export function performanceText(s: Report): string {
	const ms = (value?: number) => value?.toFixed(1) ?? '—';
	return [
		`${ms(s.fps)} FPS  ·  ${s.width}×${s.height}${s.shadows ? '  ·  ' + s.shadows + ' shadows' : ''}`,
		`5 s  ·  ${s.stalls} stalls ≥50 ms  ·  ${s.deferred} deferred`,
		`p95 ms   frame ${ms(s.frameP95Ms)}  CPU ${ms(s.cpuP95Ms)}  GPU queue ${ms(s.queueP95Ms)}`,
		`p95 ms   RTT ${ms(s.rttP95Ms)}  jitter ${ms(s.jitterP95Ms)}`,
		`Inputs   ${s.maxPending} pending  ${s.maxWaiting} queued (peak)`,
		`Corrections   ${s.corrections}  ·  ${s.maxCorrectionMetres.toFixed(3)} m max`
	].join('\n');
}
