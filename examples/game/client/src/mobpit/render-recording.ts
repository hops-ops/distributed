/**
 * Capture presentation inputs only. The renderer gets world coordinates
 * after prediction and interpolation, so playback never needs tickets, an
 * account, the gateway, browser storage, or any of the simulation services.
 * Meshes and the wardrobe come from the same local build on playback.
 */

import { validStyle, type RenderStyle } from './render-quality.ts';

// The file is data. Only calls in this schema can reach the view. In
// particular never dispatch a property name supplied by an imported file.
const calls = {
	setFocus: 'nnn', setFollow: 'nnnn', setView: 's', setWeather: 'n', setSky: 'nnnnnnn',
	setTint: 'n', setLod: 'b', setReducedMotion: 'b', setFramePixels: 'n',
	setGrass: 'nnnbn', worldMode: 'nbb', setDaylight: 'nnnb', setOcean: 'nnnnn',
	setClouds: 'n', setCloudProfile: 'f', setFire: 'ssb', setPlanting: 's',
	setFinish: 'snu', setConcept: 'snu', setRegion: 'un', setRegionStrength: 'n',
	observeEarth: 'nnnu', observeLife: 's', observePieces: 's',
	burn: 'nnnnnnnn', blast: 'nnnnnn', shake: 'nnn',
	setRange: 'nn', setFirearm: 's', sync: 'sn', effects: 's',
	spareShaders: '', prepareMore: '',
	setFrameBudgets: 'nnnn', setQuality: 'n', setGeometryBudget: 'n', setLightBudget: 'n', setLightMode: 'n', setDetailShadows: 'b'
} as const;

type Method = keyof typeof calls;
type Value = string | number | boolean | number[];
type Call = [Method, ...Value[]];

export type CaptureOptions = {
	habitats: boolean;
	practice: number;
	airfield: boolean;
	style?: RenderStyle;
	/** The live view used the compact software materials from mount onward. */
	compact?: boolean;
};

export type RenderFrame = {
	ms: number;
	camera: number[];
	/** First-person animation and pet focus can use an earlier camera. */
	syncCameras?: number[][];
	/** CSS width, height and display scale on a change since the last draw. */
	size?: number[];
	version: string;
	commands: Call[];
};

export type RenderRecording = CaptureOptions & {
	format: 'mobpit-view-1';
	frames: RenderFrame[];
	/** First frame that used the wardrobe, if installed. */
	avatars?: number;
	/** CSS size and display scale at the start of capture. */
	size: number[];
};

type CameraSource = {
	captureCamera(): Float64Array;
	render(ms: number): void;
};

const maxFrames = 3600;
export const maxRecordingBytes = 64 * 1024 * 1024;
const maxCommands = 4096;

function encode(arg: unknown): Value {
	if (arg instanceof Float32Array) return [...arg];
	if (arg instanceof Uint8Array) {
		let bytes = '';
		for (let i = 0; i < arg.length; i += 16_384) bytes += String.fromCharCode(...arg.subarray(i, i + 16_384));
		return btoa(bytes);
	}
	if (typeof arg === 'string' || typeof arg === 'boolean' || typeof arg === 'number') return arg;
	throw new Error('Unknown renderer input');
}

function finite(arg: unknown): arg is number {
	return typeof arg === 'number' && Number.isFinite(arg);
}

function validCamera(sample: number[]) {
	return Array.isArray(sample) && sample.length === 8 && sample.every(finite) &&
		sample[2] >= 0 && sample[2] <= 60;
}

function validSize(sample: number[]) {
	return Array.isArray(sample) && sample.length === 3 && sample.every(v => finite(v) && v > 0 && v <= 16384);
}

function valid(type: string, arg: unknown) {
	switch (type) {
		case 'n': return finite(arg);
		case 'b': return typeof arg === 'boolean';
		case 's': return typeof arg === 'string';
		case 'u': return typeof arg === 'string' && arg.length % 4 === 0 &&
			!/[^A-Za-z0-9+/=]|=[^=]|={3}/.test(arg);
		case 'f': return Array.isArray(arg) && arg.length < 1024 && arg.every(finite);
		default: return false;
	}
}

function schema(command: Call): string {
	if (!Array.isArray(command) || typeof command[0] !== 'string' || !Object.hasOwn(calls, command[0])) {
		throw new Error('Unknown presentation command');
	}
	const signature = calls[command[0]];
	if (command.length !== signature.length + 1 || command.slice(1).some((arg, i) => !valid(signature[i], arg))) {
		throw new Error('Invalid arguments for ' + command[0]);
	}
	return signature;
}

export function recordingFromJson(text: string): RenderRecording {
	if (text.length > maxRecordingBytes) throw new Error('Recording exceeds 64 MiB');
	const input: RenderRecording = JSON.parse(text);
	if (input?.format !== 'mobpit-view-1' || !Array.isArray(input.frames) || !input.frames.length ||
		input.frames.length > maxFrames || typeof input.habitats !== 'boolean' || typeof input.airfield !== 'boolean' ||
		![0, 1, 2].includes(input.practice) || +input.habitats + +input.airfield + +(input.practice > 0) > 1 ||
		(input.style !== undefined && !validStyle(input.style)) ||
		(input.compact !== undefined && typeof input.compact !== 'boolean') ||
		!validSize(input.size) ||
		(input.avatars !== undefined && (!Number.isInteger(input.avatars) || input.avatars < 0 || input.avatars >= input.frames.length))) {
		throw new Error('Expected a Mob Pit view recording');
	}
	for (const frame of input.frames) {
		if (!finite(frame?.ms) || frame.ms < 0 || frame.ms > 1000 || typeof frame.version !== 'string' ||
			!validCamera(frame.camera) || (frame.size !== undefined && !validSize(frame.size)) ||
			!Array.isArray(frame.commands) || frame.commands.length > maxCommands) throw new Error('Invalid frame');
		let poses = 0;
		for (const command of frame.commands) {
			schema(command);
			if (command[0] === 'sync') poses++;
		}
		if (frame.syncCameras !== undefined && (!Array.isArray(frame.syncCameras) ||
			frame.syncCameras.length !== poses || !frame.syncCameras.every(validCamera))) {
			throw new Error('Invalid pose cameras');
		}
	}
	return input;
}

export function captureView(view: CameraSource, options: CaptureOptions, canvas: HTMLCanvasElement) {
	const dimensions = () => [canvas.clientWidth || 1, canvas.clientHeight || 1, window.devicePixelRatio || 1];
	let size = dimensions();
	const recording: RenderRecording = { ...options, format: 'mobpit-view-1', frames: [], size };
	const encoder = new TextEncoder();
	// Reserve the optional wardrobe frame and delimiters up front.
	let bytes = encoder.encode(JSON.stringify(recording)).length + 24;
	let pending: Call[] = [];
	let syncCameras: number[][] = [];
	let version = '';
	let reason: string | undefined;
	const undo: (() => void)[] = [];
	function stop(message = 'Stopped') {
		if (reason) return;
		reason = message;
		for (const restore of undo) restore();
		pending = [];
		syncCameras = [];
	}
	// Install only on this Wasm object. The player's next renderer after
	// device recovery will start an independent recording.
	for (const name of Object.keys(calls) as Method[]) {
		const invoke = Reflect.get(view, name);
		if (typeof invoke !== 'function') continue;
		const saved = Object.getOwnPropertyDescriptor(view, name);
		const wrapper = (...args: unknown[]) => {
			const before = name === 'sync' ? Array.from(view.captureCamera()) : undefined;
			const result = invoke.apply(view, args);
			if (pending.length >= maxCommands) stop('Command limit reached');
			else if (!reason) {
				try {
					const command: Call = [name, ...args.map(encode)];
					schema(command);
					pending.push(command);
					if (before) syncCameras.push(before);
				} catch {
					stop('Unsupported arguments for ' + name);
				}
			}
			return result;
		};
		Reflect.set(view, name, wrapper);
		undo.push(() => {
			if (Reflect.get(view, name) !== wrapper) return;
			if (saved) Object.defineProperty(view, name, saved);
			else Reflect.deleteProperty(view, name);
		});
	}
	return {
		wardrobe() { if (!reason) recording.avatars = recording.frames.length; },
		content(value: string) { version = value; },
		budgets(levels: Uint32Array) {
			if (reason || levels.length !== 4) return;
			if (pending.length === maxCommands) stop('Command limit reached');
			else pending.push(['setFrameBudgets', ...levels]);
		},
		/** Include inertial orbit left by the native pointer listeners. */
		submit(ms: number) {
			if (reason) return;
			const frame: RenderFrame = { ms, version, camera: Array.from(view.captureCamera()), commands: pending };
			const next = dimensions();
			if (next.some((v, i) => v !== size[i])) {
				frame.size = next;
				size = next;
			}
			// Most frames use the same controls for pose sync and draw.
			if (syncCameras.some(pose => pose.some((v, i) => v !== frame.camera[i]))) frame.syncCameras = syncCameras;
			pending = [];
			syncCameras = [];
			const cost = encoder.encode(JSON.stringify(frame)).length + 1;
			if (bytes + cost > maxRecordingBytes) return stop('Size limit reached');
			recording.frames.push(frame);
			bytes += cost;
			if (recording.frames.length === maxFrames) stop('Frame limit reached');
		},
		stats: () => ({ frames: recording.frames.length, bytes, reason }),
		snapshot(): RenderRecording {
			const copy = { ...recording, frames: recording.frames.slice() };
			if (copy.avatars === copy.frames.length) delete copy.avatars;
			return copy;
		},
		stop
	};
}

export function playFrame(view: { restoreCamera(values: Float64Array): void; render(ms: number): void }, frame: RenderFrame, pinQuality = false) {
	let pose = 0;
	const camera = new Float64Array(frame.camera);
	for (const command of frame.commands) {
		const signature = schema(command);
		// An explicit tier is an experiment. Keep the trajectory, world
		// changes and input pixel count, bypass captured budget decisions.
		if (pinQuality && ['setFrameBudgets', 'setQuality', 'setGeometryBudget', 'setLightBudget', 'setDetailShadows'].includes(command[0])) continue;
		const args = command.slice(1).map((arg, i) => {
			if (signature[i] === 'f') return new Float32Array(arg as number[]);
			if (signature[i] === 'u') return Uint8Array.from(atob(arg as string), c => c.charCodeAt(0));
			return arg;
		});
		const method = Reflect.get(view, command[0]);
		if (typeof method !== 'function') throw new Error('Renderer build lacks ' + command[0]);
		if (command[0] === 'sync') {
			view.restoreCamera(frame.syncCameras ? new Float64Array(frame.syncCameras[pose++]) : camera);
		}
		method.apply(view, args);
	}
	view.restoreCamera(camera);
	view.render(frame.ms);
}
