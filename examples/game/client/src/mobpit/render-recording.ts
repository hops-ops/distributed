/**
 * Capture presentation inputs only. The renderer gets world coordinates
 * after prediction and interpolation, so playback never needs tickets, an
 * account, the gateway, browser storage, or any of the simulation services.
 * Meshes and the wardrobe come from the same local build on playback.
 */

import { validStyle, type RenderStyle } from './render-quality.ts';

// The file is data. Only calls in this schema can reach the view. In
// particular never dispatch a property name supplied by an imported file.
// Match integer widths before wasm-bindgen can wrap a value. I/i are
// unsigned/signed 32-bit, B/b are byte/boolean, t is a tier and r is a ray mode.
// f and u encode the cloud profile and byte arrays respectively.
const calls = {
	stageTerrain: 'Iiiu', setFocus: 'Iii', setFollow: 'nnnn', setView: 's', setWeather: 'B', setSky: 'IInnnnn',
	setFlightView: 'bbb', setTint: 'I', setLod: 'b', setReducedMotion: 'b', setFramePixels: 'I',
	setGrass: 'BnnbB', worldMode: 'Bbb', setDaylight: 'nnnb', setOcean: 'onnnn',
	setClouds: 'B', setCloudProfile: 'f', setFire: 'ssb', setPlanting: 's',
	setFinish: 'sIu', setConcept: 'sIu', setRegion: 'un', setRegionStrength: 'n',
	pitStepEarth: 'Iiiu', pitStepPools: 'Iiiu', observeEarth: 'Iiiuu', observePools: 'Iiiu',
	observeLife: 's', observePieces: 's',
	burn: 'iinnnnnn', blast: 'iinnnn', shake: 'nnn',
	setRange: 'nB', setFirearm: 's', sync: 'sn', effects: 's',
	spareShaders: '', prepareMore: '', setCompanionReady: 'B',
	setFrameBudgets: 'tttt', setQuality: 't', setGeometryBudget: 't', setLightBudget: 'I', setLightMode: 'B',
	setDetailShadows: 'b', setDenoising: 'r'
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

/** A compact Low replay must prepare lighting before synchronous frame
 * playback if the recording later raises its screen budget. */
export function needsRecordedTransport(recording: RenderRecording, pinQuality: boolean) {
	return recording.habitats && !pinQuality && recording.frames.some(frame => frame.commands.some(command =>
		(command[0] === 'setQuality' && Number(command[1]) > 0) ||
		(command[0] === 'setFrameBudgets' && Number(command[4]) > 0)));
}

/** Delay before this pose. Live draws clamp animation at 50 ms while
 * sync retains the interval between player samples. Skip extended idle
 * time without changing either input to Rust. */
export function presentationDelay(frame?: RenderFrame) {
	if (!frame) return 0;
	for (let i = frame.commands.length - 1; i >= 0; i--) {
		const [name, , elapsed] = frame.commands[i];
		if (name === 'sync' && typeof elapsed === 'number' && elapsed >= 0) return Math.min(1000, elapsed);
	}
	return frame.ms;
}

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
	companionReady?(): number | undefined;
	render(ms: number): void;
};

const maxFrames = 3600;
export const maxRecordingBytes = 64 * 1024 * 1024;
const maxCommands = 4096;

/** Alternate builds in equal blocks. Play from the original beginning to
 * reconstruct streaming, edits, effects, exposure and temporal history.
 * The full 240-frame reference scores its final 180. Shorter clips still
 * leave at least one setup frame and only score complete blocks. */
export const comparisonBlock = 15;

export function comparisonWindow(length: number, end = length) {
	if (!Number.isSafeInteger(end) || end <= comparisonBlock || end > length || end > maxFrames) {
		throw new Error('End frame must be between 16 and the length of the recording');
	}
	const blocks = Math.min(12, Math.max(1, Math.floor(end * 0.75 / comparisonBlock)));
	const scored = comparisonBlock * blocks;
	const warmup = end - scored;
	const middle = blocks > 1 ? warmup + Math.floor(blocks / 2) * comparisonBlock : undefined;
	return { warmup, scored, middle, end };
}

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
	if (!Array.isArray(sample) || ![8, 15, 16, 17].includes(sample.length) || !sample.every(finite) || sample[2] < 0 || sample[2] > 60) return false;
	if (sample.length === 8) return true;
	const [, , , , , , , , preset, moving, height, shoulder, x, z, clearance, zoom = 0, groundAim] = sample;
	// Only the close Exploration camera follows a fall below its normal aim.
	if (groundAim !== undefined && (zoom !== 4 || groundAim < 0 || groundAim > 0.72)) return false;
	return [1, 2, 3].includes(preset) && [0, 1].includes(moving) && (zoom === 4 ? preset === 1 : [0, 1, 2, 3].includes(zoom)) &&
		height >= 0.75 && height <= (zoom === 0 ? 1.32 : 1.41) &&
		shoulder >= 0 && shoulder <= 0.48 && Math.hypot(x, z) <= 0.281 && clearance >= 0 && clearance <= 1;
}

function validSize(sample: number[]) {
	return Array.isArray(sample) && sample.length === 3 &&
		sample.every((v, i) => finite(v) && v > 0 && v <= 16384 && (i === 2 || Number.isInteger(v)));
}

function integer(value: unknown, low: number, high: number) {
	return typeof value === 'number' && Number.isInteger(value) && value >= low && value <= high;
}

function valid(type: string, arg: unknown): boolean {
	switch (type) {
		case 'n': return finite(arg) && Number.isFinite(Math.fround(arg));
		case 'I': return integer(arg, 0, 0xffff_ffff);
		case 'i': return integer(arg, -0x8000_0000, 0x7fff_ffff);
		case 'B': return integer(arg, 0, 255);
		case 'o': return integer(arg, -128, 127);
		case 't': return integer(arg, 0, 3);
		case 'r': return integer(arg, 0, 2);
		case 'b': return typeof arg === 'boolean';
		case 's': return typeof arg === 'string';
		case 'u': return typeof arg === 'string' && arg.length % 4 === 0 &&
			!/[^A-Za-z0-9+/=]|=[^=]|={3}/.test(arg);
		case 'f': return Array.isArray(arg) && [0, 5].includes(arg.length) && arg.every(v => valid('n', v));
		default: return false;
	}
}

function schema(command: Call): string {
	if (!Array.isArray(command) || typeof command[0] !== 'string' || !Object.hasOwn(calls, command[0])) {
		throw new Error('Unknown presentation command');
	}
	// Original mobpit-view-1 files predate the separate pool payload.
	const signature = command[0] === 'observeEarth' && command.length === 5 ? 'Iiiu' : calls[command[0]];
	if (command.length !== signature.length + 1 || command.slice(1).some((arg, i) => !valid(signature[i], arg))) {
		throw new Error('Invalid arguments for ' + command[0]);
	}
	if (command[0] === 'setFinish' || command[0] === 'setConcept') {
		const [, tag, side, encoded] = command as [Method, string, number, string];
		// Three RGBA planes encode to 16 base64 characters per pixel.
		const reset = tag === (command[0] === 'setFinish' ? 'auto' : '');
		if (reset ? side || encoded : side < 16 || side > 2048 || encoded.length !== 16 * side * side || encoded.endsWith('=')) {
			throw new Error('Invalid material dimensions');
		}
	}
	return signature;
}

// Validate envelopes once at import. Rust owns the entity and effect fields.
function checkPacket([name, text]: Call) {
	const list = ['sync', 'effects', 'observeLife', 'observePieces'].includes(name);
	if (!list && !((name === 'setFirearm' || name === 'setConcept') && text)) return;
	try {
		const packet = JSON.parse(text as string);
		if (packet && typeof packet === 'object' && Array.isArray(packet) === list) return;
	} catch { /* report the command without exposing private content */ }
	throw new Error('Invalid packet for ' + name);
}

function decodeBytes(text: string) {
	// Avoid constructing an intermediate array of boxed numbers for a
	// material containing several million texels.
	const bytes = atob(text);
	const out = new Uint8Array(bytes.length);
	for (let i = 0; i < bytes.length; i++) out[i] = bytes.charCodeAt(i);
	return out;
}

// A successful worker delivery can avoid synchronous terrain generation
// during handoff. Decode outside timed frames and keep the original bytes
// in the JSON so the input digest also covers those heights.
const grids = new WeakMap<Call, Float32Array>();

function heights(command: Call) {
	const existing = grids.get(command);
	if (existing) return existing;
	const bytes = decodeBytes(command[4] as string);
	const length = bytes.byteLength / Float32Array.BYTES_PER_ELEMENT;
	if (length < 4 || !Number.isInteger(length) || !Number.isInteger(Math.sqrt(length))) {
		throw new Error('Invalid terrain dimensions');
	}
	const grid = new Float32Array(bytes.buffer, bytes.byteOffset, length);
	if (!grid.every(Number.isFinite)) throw new Error('Invalid terrain height');
	grids.set(command, grid);
	return grid;
}

export function recordingFromJson(text: string): RenderRecording {
	if (text.length > maxRecordingBytes || (text.length > maxRecordingBytes / 3 &&
		new TextEncoder().encode(text).length > maxRecordingBytes)) throw new Error('Recording exceeds 64 MiB');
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
			checkPacket(command);
			if (command[0] === 'stageTerrain') heights(command);
			if (command[0] === 'sync') poses++;
		}
		if (frame.syncCameras !== undefined && (!Array.isArray(frame.syncCameras) ||
			frame.syncCameras.length !== poses || !frame.syncCameras.every(validCamera))) {
			throw new Error('Invalid pose cameras');
		}
	}
	return input;
}

type SoilReport = [seed: number, x: number, y: number, bytes: Uint8Array];
export type SoilBinding = {
	pitStepEarth?(...args: SoilReport): boolean;
	pitStepPools?(...args: SoilReport): boolean;
};

// Earlier files only recorded the corresponding mesh notification. Send
// this one decision to the worker instead of cloning the entire recording.
export function mirrorsSoil(recording: RenderRecording) {
	return !recording.frames.some(f => f.commands.some(c => c[0] === 'pitStepEarth'));
}

/** The renderer module keeps collision samples for warning rings and
 * strikes separately from terrain meshes. Updates can precede the first
 * draw of the room. Mirror earth::observe's last 25 reports in insertion
 * order, including explicit restores that also occupy a room slot. */
export function viewSoil(module: SoilBinding, recording?: RenderRecording) {
	const previous = new Map<string, { earth: SoilReport; pools?: Uint8Array }>();
	return {
		mirrorMesh: recording && mirrorsSoil(recording),
		send(seed: number, x: number, y: number, cuts: Uint8Array) {
			if (!module.pitStepEarth?.(seed, x, y, cuts)) return false;
			const id = seed + '/' + x + '/' + y;
			previous.delete(id);
			if (previous.size >= 25) previous.delete(previous.keys().next().value!);
			previous.set(id, { earth: [seed, x, y, cuts.slice()] });
			return true;
		},
		// A water update changes a survey in place, without refreshing its slot.
		water(seed: number, x: number, y: number, pools: Uint8Array) {
			const room = previous.get(seed + '/' + x + '/' + y);
			if (!room || !module.pitStepPools?.(seed, x, y, pools)) return false;
			room.pools = pools.length ? pools.slice() : undefined;
			return true;
		},
		// A remounted canvas starts a new take but keeps the same module.
		seed(write: (...args: SoilReport) => void, water?: (...args: SoilReport) => void) {
			for (const { earth, pools } of previous.values()) {
				write(...earth);
				if (pools) water?.(earth[0], earth[1], earth[2], pools);
			}
		},
		// A replay owns its Wasm module. Clear only the rooms this take
		// installed so an edit cannot leak into a restart or another clip.
		clear() {
			const empty = new Uint8Array();
			for (const { earth: [seed, x, y, cuts], pools } of previous.values()) {
				if (pools) module.pitStepPools?.(seed, x, y, empty);
				if (cuts.length) module.pitStepEarth?.(seed, x, y, empty);
			}
			previous.clear();
		}
	};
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
	let ready: number | undefined;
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
			// A close companion mesh may still be on a worker at pose sync.
			// Only persist changes, never the worker payload or its clock.
			const mask = before ? view.companionReady?.() : undefined;
			const result = invoke.apply(view, args);
			if (name === 'stageTerrain') {
				if (!result) return result;
				const grid = args[3];
				if (grid instanceof Float32Array) args[3] = new Uint8Array(grid.buffer, grid.byteOffset, grid.byteLength);
			}
			if (mask !== undefined && mask !== ready && !reason) {
				pending.push(['setCompanionReady', mask]);
				ready = mask;
			}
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
	function survey(command: 'pitStepEarth' | 'pitStepPools', [seed, x, y, bytes]: SoilReport) {
		if (reason) return;
		if (pending.length >= maxCommands) stop('Command limit reached');
		else pending.push([command, seed, x, y, encode(bytes)]);
	}
	return {
		earth: (...args: SoilReport) => survey('pitStepEarth', args),
		water: (...args: SoilReport) => survey('pitStepPools', args),
		wardrobe() { if (!reason) recording.avatars = recording.frames.length; },
		content(value: string) { version = value; },
		budgets(levels: Uint32Array) {
			if (reason || levels.length !== 4) return;
			if (pending.length === maxCommands) stop('Command limit reached');
			else pending.push(['setFrameBudgets', ...levels]);
		},
		/** Include inertial orbit left by the native pointer listeners. */
		submit(ms: number, present?: () => void) {
			if (reason) return present?.();
			const frame: RenderFrame = { ms, version, camera: Array.from(view.captureCamera()), commands: pending };
			// Inertial camera state changes during render. Sample it above,
			// but publish the frame only if the renderer returned normally.
			present?.();
			const next = dimensions();
			if (next.some((v, i) => v !== size[i])) {
				frame.size = next;
				size = next;
			}
			// Most frames use the same controls for pose sync and draw.
			if (syncCameras.some(pose => pose.length !== frame.camera.length || pose.some((v, i) => v !== frame.camera[i]))) frame.syncCameras = syncCameras;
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

export function playFrame(view: { restoreCamera(values: Float64Array): void; render(ms: number): void },
	frame: RenderFrame, pinQuality = false, soil?: ReturnType<typeof viewSoil>, pinDenoise = false) {
	let pose = 0;
	const camera = new Float64Array(frame.camera);
	for (const command of frame.commands) {
		const signature = schema(command);
		if (pinDenoise && command[0] === 'setDenoising') continue;
		// An explicit tier is an experiment. Keep the trajectory, world
		// changes and input pixel count, bypass captured budget decisions.
		if (pinQuality && ['setFrameBudgets', 'setQuality', 'setGeometryBudget', 'setLightBudget', 'setDetailShadows'].includes(command[0])) continue;
		const args = command.slice(1).map((arg, i) => {
			if (signature[i] === 'f') return new Float32Array(arg as number[]);
			if (signature[i] === 'u') return command[0] === 'stageTerrain' ? heights(command) : decodeBytes(arg as string);
			return arg;
		});
		if (command[0] === 'pitStepEarth' || (command[0] === 'observeEarth' && soil?.mirrorMesh)) {
			if (!soil?.send(...args as SoilReport)) throw new Error('Cannot restore ground samples');
			if (command[0] === 'pitStepEarth') continue;
		}
		if (command[0] === 'pitStepPools') {
			if (!soil?.water(...args as SoilReport)) throw new Error('Cannot restore water levels');
			continue;
		}
		if (command[0] === 'observeEarth' && args.length === 4) args.push(new Uint8Array());
		const method = Reflect.get(view, command[0]);
		if (typeof method !== 'function') throw new Error('Renderer build lacks ' + command[0]);
		if (command[0] === 'sync') {
			view.restoreCamera(frame.syncCameras ? new Float64Array(frame.syncCameras[pose++]) : camera);
		}
		const result = method.apply(view, args);
		if (command[0] === 'stageTerrain' && !result) throw new Error('Renderer rejected recorded terrain');
	}
	view.restoreCamera(camera);
	view.render(frame.ms);
}
