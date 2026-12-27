// Browser-side controller for the import-free Rust AudioWorklet guest. The
// main thread only transfers compact environmental state and controls the
// native output gain. Synthesis and PCM mixing take place in the worklet.
const ROOT = '/mobpit-renderer/';
const FRAME_LENGTH = 75;
const FRAME_INTERVAL = 1000 / 30;

export class HabitatSound {
	private signal: AbortSignal;
	private context?: AudioContext;
	private node?: AudioWorkletNode;
	private gain?: GainNode;
	private attempt?: AbortController;
	private starting?: Promise<void>;
	private ready = false;
	private outputVolume = 0.7;
	private lastSent = -Infinity;
	private pet = 0;
	private lastAction = 0;
	private seenStrikes = new Set<number>();

	private airfield: boolean;

	constructor(signal: AbortSignal, airfield = false) {
		this.airfield = airfield;
		this.signal = signal;
		signal.addEventListener('abort', () => this.stop(), { once: true });
		document.addEventListener('visibilitychange', () => this.visibility(), { signal });
	}

	/** Start synchronously from a user gesture, before any download awaits. */
	async start(): Promise<void> {
		if (this.signal.aborted) return Promise.resolve();
		if (this.starting) return this.starting;
		if (this.ready && this.context) {
			return document.hidden ? Promise.resolve() : this.context.resume();
		}
		const context = new AudioContext();
		const attempt = new AbortController();
		this.context = context;
		this.attempt = attempt;
		// Request activation during the gesture, rather than after addModule.
		const resumed = context.resume();
		const task = this.open(context, attempt, resumed).catch((error: unknown) => {
			const canceled = attempt.signal.aborted;
			if (this.attempt === attempt) this.stop();
			if (!canceled) throw error;
		}).finally(() => {
			if (this.attempt === attempt) this.starting = undefined;
		});
		this.starting = task;
		return task;
	}

	private async open(context: AudioContext, attempt: AbortController, resumed: Promise<void>): Promise<void> {
		const signal = attempt.signal;
		const [wasmBytes] = await Promise.all([
			fetch(`${ROOT}mobpit_audio.wasm`, { signal }).then((response) => {
				if (!response.ok) throw new Error(`Audio renderer download failed (${response.status})`);
				return response.arrayBuffer();
			}),
			context.audioWorklet.addModule(`${ROOT}sound-worklet.js`),
			resumed,
		]);
		if (signal.aborted) return;
		const gain = context.createGain();
		gain.gain.value = 0;
		const node = new AudioWorkletNode(context, 'mobpit-habitat-sound', {
			numberOfInputs: 0,
			numberOfOutputs: 1,
			outputChannelCount: [2],
			processorOptions: { wasmBytes, frameLength: FRAME_LENGTH, airfield: this.airfield },
		});
		this.node = node;
		this.gain = gain;
		const ready = new Promise<void>((resolve, reject) => {
			const aborted = () => reject(new DOMException('Audio startup aborted', 'AbortError'));
			const finish = () => signal.removeEventListener('abort', aborted);
			signal.addEventListener('abort', aborted, { once: true });
			node.port.onmessage = ({ data }: MessageEvent<{ type?: string; message?: string }>) => {
				if (data.type === 'ready') {
					finish();
					resolve();
				} else if (data.type === 'error') {
					finish();
					reject(new Error(data.message ?? 'Audio renderer failed'));
				}
			};
			node.onprocessorerror = () => {
				finish();
				if (this.ready && this.node === node) this.stop();
				reject(new Error('AudioWorklet processor failed'));
			};
		});
		node.connect(gain);
		gain.connect(context.destination);
		await ready;
		if (signal.aborted) return;
		this.ready = true;
		this.lastSent = -Infinity;
		this.setOutputVolume();
		this.visibility();
	}

	/** Stop, release the audio context, and cancel any pending startup. */
	stop(): void {
		this.attempt?.abort();
		this.attempt = undefined;
		this.starting = undefined;
		this.ready = false;
		const node = this.node;
		const gain = this.gain;
		const context = this.context;
		this.node = undefined;
		this.gain = undefined;
		this.context = undefined;
		if (node) {
			node.port.postMessage({ type: 'stop' });
			node.port.onmessage = null;
			node.onprocessorerror = null;
			node.disconnect();
			node.port.close();
		}
		gain?.disconnect();
		if (context && context.state !== 'closed') void context.close().catch(() => {});
	}

	blast(distance: number, pan: number): void {
		if (this.ready && this.context?.state === 'running' && !document.hidden && distance < 48) {
			this.node?.port.postMessage({ type: 'blast', distance, pan });
		}
	}

	volume(value: number): void {
		this.outputVolume = Number.isFinite(value) ? Math.max(0, Math.min(1, value)) : 0;
		this.setOutputVolume();
	}

	private setOutputVolume(): void {
		if (!this.gain || !this.context) return;
		const now = this.context.currentTime;
		this.gain.gain.cancelScheduledValues(now);
		this.gain.gain.setTargetAtTime(this.outputVolume, now, 0.04);
	}

	private visibility(): void {
		const context = this.context;
		if (!context || context.state === 'closed') return;
		if (document.hidden) void context.suspend().catch(() => {});
		else if (context.state !== 'running') void context.resume().catch(() => {});
	}

	/** Only a new summon or launch on this player triggers a call. */
	companion(kind: number, status: number): void {
		const action = (status >> 5) & 7;
		const cue = kind && (kind !== this.pet || (action && action !== this.lastAction));
		this.pet = kind;
		this.lastAction = action;
		if (cue && this.ready && this.context?.state === 'running' && !document.hidden) {
			this.node?.port.postMessage({ type: 'companion', kind, action });
		}
	}

	/** Forward at most one control frame per ~33 ms. The Wasm-backed source
	 * may be reused or invalidated on the next renderer call, so transfer an
	 * independent copy of the audio control record. */
	update(view: { soundFrame(): Float32Array }): void {
		const node = this.node;
		if (!this.ready || !node || this.context?.state !== 'running' || document.hidden) return;
		const now = performance.now();
		if (now - this.lastSent < FRAME_INTERVAL) return;
		const original = view.soundFrame();
		if (original.length !== FRAME_LENGTH) return;
		const frame = new Float32Array(original);
		// Retain the event history across user stop/start cycles; the Rust
		// mixer additionally de-duplicates IDs throughout a worklet session.
		const id = frame[10];
		if (!this.airfield && Number.isFinite(id) && id > 0 && Number.isFinite(frame[14]) && frame[14] > 0) {
			if (this.seenStrikes.has(id)) frame[10] = 0;
			else this.seenStrikes.add(id);
		}
		node.port.postMessage({ type: 'frame', values: frame }, [frame.buffer]);
		this.lastSent = now;
	}
}
