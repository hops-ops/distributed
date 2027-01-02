// Browser-side controller for the import-free Rust AudioWorklet guest. The
// main thread only transfers compact environmental state and controls the
// native output gain. Synthesis and PCM mixing take place in the worklet.
import { greeting } from './companion-input.ts';

const ROOT = '/mobpit-renderer/';
export const FRAME_LENGTH = 114;
const FRAME_INTERVAL = 1000 / 30;

// Keep these IDs in step with renderer/audio/src/arms/cues.rs.
export const CUE = {
    shot: 1, dry: 2, equip: 3, reload: 4, magout: 5, magin: 6, shell: 7, rack: 8,
    vent: 9, cooled: 10, empty: 11, bash: 12, impact: 13, step: 14, land: 15, slide: 16,
    pin: 17, throw: 18, clink: 19, blast: 20, hiss: 21, ricochet: 22, whiz: 23, bashHit: 24,
    hit: 25, head: 26, down: 27, heart: 28, hurt: 29, fell: 30, call: 31, plate: 32, shoulder: 33, breath: 34,
    fightFace: 35, fightBody: 36, fightBlock: 37, fightCloth: 38, fightFloor: 39, fightEffort: 40, fightHurt: 41
} as const;
export type SoundCue = keyof typeof CUE;
export type Placement = { kind?: number; level?: number; pan?: number; metres?: number; enclosure?: number; blocked?: boolean; rear?: number };
type Pending = { time: number; name: SoundCue; options: Placement };

export class HabitatSound {
	private queue: Pending[] = [];
	private events = 0;
	private walls = { left: 0, right: 0, roof: 0 };
	private listenerState = { wounded: 0, suppressed: 0, volume: 1 };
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
	private lastVisit = 0;
	private answering = false;
	private seenStrikes = new Set<number>();

	private airfield: boolean;

	constructor(signal: AbortSignal, airfield = false) {
		this.airfield = airfield;
		this.signal = signal;
		signal.addEventListener('abort', () => this.stop(), { once: true });
		document.addEventListener('visibilitychange', () => this.visibility(), { signal });
	}

	/** Open the output while the field loads. The first AudioContext can
	 * block the first movement command for more than a tenth of a second.
	 * Keep it suspended and leave the worklet unloaded until a gesture. */
	prepare(): void {
		if (this.signal.aborted || document.hidden || this.context) return;
		try {
			this.context = new AudioContext();
			void this.context.suspend().catch(() => {});
		} catch {
			// Some browsers require a gesture even to construct the context.
		}
	}

	/** Start synchronously from a user gesture, before any download awaits. */
	async start(): Promise<void> {
		if (this.signal.aborted) return Promise.resolve();
		if (this.starting) return this.starting;
		if (this.ready && this.context) {
			return document.hidden ? Promise.resolve() : this.context.resume();
		}
		const context = this.context ?? new AudioContext();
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
		this.node?.port.postMessage({ type: 'space', ...this.walls });
		this.node?.port.postMessage({ type: 'listener', ...this.listenerState });
		const now = performance.now();
		for (const cue of this.queue.splice(0)) {
			if (now - cue.time < 300) this.cue(cue.name, cue.options);
		}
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
		this.answering = false;
		this.lastVisit = 0;
		this.queue.length = 0;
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

	get running(): boolean {
		return this.ready && this.context?.state === 'running';
	}

	get cueCount(): number { return this.events; }

	/** One port message per cue, independent of the 30 Hz landscape frame. */
	cue(name: SoundCue, options: Placement = {}): void {
		if (this.signal.aborted || document.hidden) return;
		if (!this.running || !this.node) {
			if (this.starting && this.queue.length < 16) this.queue.push({ time: performance.now(), name, options });
			return;
		}
		const { kind = 0, level = 1, pan = 0, metres = 0, enclosure = 0, blocked = false, rear = 0 } = options;
		this.node.port.postMessage({ type: 'cue', id: CUE[name], kind, level, pan, metres, enclosure, blocked, rear });
		this.events++;
	}

	space(left: number, right: number, roof: number): void {
		const m = (range: number) => Number.isFinite(range) ? Math.round(range * 10) / 10 : 0;
		const next = { left: m(left), right: m(right), roof: m(roof) };
		const last = this.walls;
		if (next.left === last.left && next.right === last.right && next.roof === last.roof) return;
		this.walls = next;
		if (this.ready) this.node?.port.postMessage({ type: 'space', ...next });
	}

	listener(wounded: number, suppressed: number, volume: number): void {
		const last = this.listenerState;
		if (last.wounded === wounded && last.suppressed === suppressed && last.volume === volume) return;
		this.listenerState = { wounded, suppressed, volume };
		if (this.ready) this.node?.port.postMessage({ type: 'listener', ...this.listenerState });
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
		if (!this.attempt || !context || context.state === 'closed') return;
		if (document.hidden) {
			this.endGreeting();
			this.lastVisit = 0;
			void context.suspend().catch(() => {});
		} else if (context.state !== 'running') void context.resume().catch(() => {});
	}

	private endGreeting(): void {
		if (this.answering) this.node?.port.postMessage({ type: 'greeting', kind: 0 });
		this.answering = false;
	}

	/** Only the local companion calls. Follow the clock even when muted so
	 * a late start, re-enable or repeated frame cannot replay a sound. */
	companion(kind: number, status: number): void {
		const action = (status >> 5) & 7;
		const stamp = greeting(status) ? status & 255 : 0;
		const changed = kind !== this.pet;
		const audible = this.ready && this.context?.state === 'running' && !document.hidden;
		if (!stamp || changed || !audible) this.endGreeting();
		if (kind && audible) {
			// Hand contact is earlier than the answering nod on the shoulder.
			// Accept skipped snapshots but never play after the gesture.
			const contact = kind === 1 ? 15 : kind === 2 ? 14 : 21;
			if (!changed && !this.answering && this.lastVisit > contact &&
				stamp <= contact && stamp >= contact - 3) {
				this.node?.port.postMessage({ type: 'greeting', kind });
				this.answering = true;
			} else if (!stamp && (changed || (action && action !== this.lastAction))) {
				this.node?.port.postMessage({ type: 'companion', kind, action });
			}
		}
		this.pet = kind;
		this.lastVisit = stamp;
		this.lastAction = action;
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
