/**
 * Mob Pit on WebGPU (`three-rs-wasm`).
 *
 * Networking stays in `client.ts`: zone watches, doorway handoffs and
 * `handoffFrame`. Prediction calls `pit_step` inside the renderer wasm
 * (`pitStepFrame`).
 * Room meshes are built in that same wasm from `pit_room` / `terrain`.
 * Proximity wake and the bow path still use the generated pure module.
 *
 * The wasm package is a build output (`examples/game/renderer/build.sh` →
 * `public/mobpit-renderer/`). This module loads it with a runtime import so
 * `tsc` and the default Vite build do not require it, and so Vite dev does
 * not try to transform a file under `public/`.
 */
import { GameplayTelemetry, performanceText } from './telemetry.ts';
import { DrivePacing, RideTimings } from './frame-pacing.ts';
import { mountWithGpuTiming } from '@hops-ops/distributed/game';
import { applyStyle, denoiseOverride, initialTier, liveDenoising, renderStyle, liveSampling, qualityLevels, QualitySamples } from './render-quality.ts';
import { inspectRenderer, type InstrumentedView } from './render-inspector.ts';
import { viewSoil } from './render-recording.ts';
import './render-inspector.css';
import { FramePacing, InputPacer, softwareAdapter, type EntityFields, type FieldValue, type RenderedEntity } from '@hops-ops/distributed/game';

import { streetFights, type FightRenderer } from './sparring/field.ts';
import { fightChoice } from './sparring/destination.ts';
import { COPPERCROSS, guestCityTravel } from './coppercross.ts';
import { guestAirfield } from './flight/navigation.ts';
import { flightPointer } from './flight/pointer.ts';
import { flightControls } from './flight/controls.ts';
import { flightState, instrumentState, needsDoorConfirmation, stands, unpackPilot, words, type FlightGlue } from './flight/state.ts';
import { arrivalPage } from './arrival-page.ts';
import { flightDisplay } from './flight/display.ts';
import {
	ARENA,
	AIRFIELD_ZONE, aircraftFields, isAircraft,
	BUTTON,
	PATTERNS,
	PIT_WORLD,
	pitFields,
	PIT_RULES,
	RUN_PHASES,
	isLoot,
	isMob,
	isPillar,
	isPit,
	isFight,
	fightFields,
	type FightFields,
	isPlayer,
	isHands,
	handsFields,
	isRider,
	riderFields,
	lootFields,
	mobFields,
	playerFields,
	PURES_WASM_URL,
	type PitInput
} from '#mobpit';
import { avatarIndex, avatarLoader, avatarPreparation, avatarSeed, preloadAvatars, type AvatarBindings } from './avatars.ts';
import { runAssetWorker, type GuardianMeshes, type WorkerModule } from './asset-worker.ts';
import { prepareTerrain } from './terrain-preparation.ts';
import { wardrobe, type FittingRoom } from './wardrobe.ts';
import { itemName, read, wearing, type Catalog } from './outfit.ts';
import { rarity, readyFrame } from './encounter.ts';
import { companionHud } from './companion.ts';
import { companionBuilder } from './companion-preparation.ts';
import { hairGrower } from './hair-preparation.ts';
import { FieldPad } from './field-pad.ts';
import { chargeButtons, chargeFireTime, keyboardCharge, padCharge, type Charge } from './charges.ts';
import { greeting, petCoat, petKind } from './companion-input.ts';
import { encounterHud } from './encounter-hud.ts';
import { combatIndicator, pitButtons, SPRINT } from './combat.ts';
import { exploreIdle, idleFightKey, settled, startupIdleKey, streetIdleBacklog, waitsForRoom } from './idle-input.ts';
import { expedition } from './expedition.ts';
import { earthUpdates, type EarthView } from './earth.ts';
import { pieces, type PiecesView } from './pieces.ts';
import { buildMode, type BuildView } from './build.ts';
import { habitatHud, type HabitatRenderer } from './habitats.ts';
import { destination, returningFromPractice, trainingZone } from './arms/yard-site.ts';
import { burstHold, type Particle } from './arms/feedback.ts';
import { fieldArms } from './arms/field-arms.ts';
import { isCharge } from './arms/rack.ts';
import { weaponWheel } from './arms/wheel.ts';
import { weaponState } from './arms/command.ts';
import { HabitatSound } from './habitat-sound.ts';
import { launchParameters, sceneLinks } from './launch.ts';
import { host, pitSession } from './host.ts';
import { complete, translateAside } from './pipelines.ts';
import { rendererScript, rendererWasm, type RendererBindings } from './renderer-assets.ts';
import { Hud } from '../shared/hud.ts';
import { Trauma, easeOutCubic } from '../shared/feel.ts';
import { createMobPitPanels, div } from './panels.ts';
import { arrivalBearing, arrivalShoulderBearing, BIOME_LIGHT, needsActor, roomSkyAt } from './presentation.ts';
import { weatherPhases } from './sky-settings.ts';
import { wildlife, type FaunaView } from './wildlife.ts';
import { activeGamepad, cameraRelative, InputSampler, PAD, rightStick, toAxis } from '../shared/input.ts';
import {
	createMobPitClient,
	DEFAULT_ZONE,
	parseRoom,
	ROOM_SIZE,
	roomZone,
	TIERS,
	type ShotRecord,
	type Vec3,
	withoutHomeCopies,
	type MobPitClient
} from './client.ts';

/** Radians per pixel, matching the renderer's `look` (first, then orbit). */
const LOOK_PX = { first: 0.0025, orbit: 0.005 } as const;
const STICK_YAW = 2.6;
const STICK_PITCH = 1.6;
const CLICK_SLOP_PX = 5;

type PitView = FightRenderer & HabitatRenderer & PiecesView & BuildView & EarthView & FaunaView & InstrumentedView & {
	setGeometryBudget(tier: number): void;
	setLightBudget(count: number): void;
	setLightMode(mode: number): void;
	streetStep(state: Float64Array, input: Float64Array, seed: number, x: number, y: number, previous: number): Float64Array;
	setRange(tick: number, fallen: number): void;
	setFirearm(json: string): void;
	firearmStats(): Uint32Array;
	firearmFlash(): boolean;
	wardrobeCatalog(): string;
	fittingRoom(canvas: HTMLCanvasElement, reduced: boolean): Promise<FittingRoom>;
	observeLife(packet: string): void;
	worldInfo(): string;
	gardenSeeds(): string;
	chartSurvey(): string;
	free(): void;
	setSky(color: number, tint: number, clearM: number, fadeM: number, light: number, flash: number, dtMs: number): void;
	setTint(tint: number): void;
	setWeather(phase: number): void;
	setFlightView(dusk: boolean, rear: boolean, blur: boolean): void;
	setLod(on: boolean): void;
	shake(x: number, y: number, roll: number): void;
	struck(): number;
	burn(rx: number, ry: number, x: number, y: number, z: number, nx: number, ny: number, nz: number): void;
	project(x: number, up: number, y: number): Float64Array;
	visible(x: number, up: number, y: number, radius: number): boolean;
	effects(json: string): void;
	setFocus(seed: number, x: number, y: number): void;
	setFramePixels(pixels: number): void;
	setDetailShadows(enabled: boolean): void;
	setDenoising(mode: number): void;
	temporalStats(): Uint32Array;
	setMotionDebug(enabled: boolean): void;
	spareShaders(): void;
	prepareMore(): void;
	warming(): boolean;
	setCompanionBuilder(build: ReturnType<typeof companionBuilder>): void;
	setHairGrower(grow: ReturnType<typeof hairGrower>): void;
	prepareCompanion(kind: number): void;
	stageTerrain(seed: number, x: number, y: number, heights: Float32Array): boolean;
	primePrediction(seed: number, x: number, y: number): boolean;
	setFollow(x: number, up: number, y: number, dtMs: number): void;
	lodCounts(): Uint32Array;
	habitatRooms(): number;
	foregroundStats(): Uint32Array;
	grassStats(): Uint32Array;
	landscapeStats(): Float32Array;
	skiffStats(): Float64Array;
	streetRide(): string | undefined;
	streetStats(): Uint32Array;
	streetPose(): Float64Array;
	triangles(): number;
	built(): boolean;
	sync(json: string, elapsedMs: number): void;
	render(dtMs: number): void;
	effectStats(): Uint32Array;
	cameraState(): Float64Array;
	captureCamera(): Float64Array;
	restoreCamera(values: Float64Array): void;
	setCameraPreset(preset: string): void;
	cameraPreset(): string;
	setCameraBearing(alpha: number): void;
	setCamera(alpha: number, beta: number, radius: number): void;
	forwardX(): number;
	forwardY(): number;
	aimYaw(): number;
	aimPitch(): number;
	view(): string;
	setView(view: string): void;
	look(dx: number, dy: number): void;
	info(): string;
	dispose(): void;
	free(): void;
	readback(): Promise<Uint8Array>;
};

type RendererGlue = AvatarBindings & FlightGlue & RendererBindings & {
	pitStepFrame(frame: Float64Array, seed: number, x: number, y: number): void;
	pitStepPools(seed: number, x: number, y: number, pools: Uint8Array): boolean;
	pitStepEarth(seed: number, x: number, y: number, cuts: Uint8Array): boolean;
	carveGuardians(): GuardianMeshes;
	PitRenderer: {
		mount(canvas: HTMLCanvasElement, habitats: boolean, practice?: number, airfield?: boolean,
			guardians?: Promise<GuardianMeshes | undefined>, software?: () => boolean,
			temporal?: string, quality?: string, inspect?: boolean): Promise<PitView>;
	};
};

declare global {
	interface Window {
		mobpit?: unknown;
	}
}

const params = launchParameters(location.search, !!host);
const profileGpu = params.get('profile') === 'gpu';
let style = renderStyle(params);
const capture = params.get('record') === '1';
let inspector: ReturnType<typeof inspectRenderer> | undefined;
// A street bookmark is a guest destination. Signed-in visits arrive
// through the host's server-resolved room and use ordinary street controls.
const fightVisit = !host && fightChoice(params);
const forcedZone = host?.zone ?? trainingZone(params) ?? (fightVisit ? COPPERCROSS : params.get('zone') ?? undefined);
const fightStart = fightVisit && forcedZone === COPPERCROSS;
const airfield = forcedZone === AIRFIELD_ZONE;
const practiceIndex = { field: 0, yard: 1, range: 2 }[destination(forcedZone)];
const training = practiceIndex !== 0;
// The two practice sites are safe before enlistment. Their first-person
// kit, targets and Warden are all procedural. The world and character
// creator still need the complete wardrobe before play.
const deferAvatars = training && params.get('creator') !== '1';
const habitats = !airfield && !training && !(sceneLinks && params.get('world') === 'grid');
const closeOrbit = habitats && params.get('camera') === 'close';
const requestedPreset = params.get('camera');
const initialPreset = requestedPreset === 'combat' || requestedPreset === 'overview' ? requestedPreset : 'exploration';
let initialYaw = host || airfield || training ? undefined : arrivalBearing(params.get('toward') ?? (closeOrbit ? 'east' : null));
const storedName = (() => {
	try {
		return localStorage.getItem('game-demos.name') ?? undefined;
	} catch {
		return undefined;
	}
})();
const name = params.get('name') ?? storedName;
const pinContent = !host && params.has('old');
const wakeInitial = !training;

function stageCanvas(): HTMLCanvasElement {
	const node = document.getElementById('stage');
	if (!(node instanceof HTMLCanvasElement)) throw new Error('missing #stage canvas');
	return node;
}
const canvas = stageCanvas();

const status = document.getElementById('webgpu-status');
function showStatus(message: string): void {
	if (status === null) return;
	status.hidden = false;
	status.textContent = message;
}

// The canvas exposes the device that wgpu configured for this view.
const inputEvents = new AbortController();
const cover = training ? arrivalPage(inputEvents.signal, 'practice', 'Mob Pit / Training',
	practiceIndex === 1 ? 'Fathom Yard' : '100 m range', 'Preparing the firing line', host?.stage)
	: airfield ? arrivalPage(inputEvents.signal, 'kestrel', 'Mob Pit / Airfield', 'Kestrel Sound', 'Preparing aircraft', host?.stage)
	: arrivalPage(inputEvents.signal, 'castle', 'An endless world', 'Mob Pit', 'Building the world', host?.stage);
if (deferAvatars) cover.joining('Preparing the firing line');
let activeContext: GPUCanvasContext | undefined;
let activeDevice: GPUDevice | undefined;
let activeView: PitView | undefined;
let activePit: MobPitClient | undefined;
let activeSampler: InputSampler | undefined;
let stopBoards: (() => void) | undefined;
let animationFrame = 0;
let stopped = false;

function releaseRenderer(): void {
	inspector?.dispose();
	inspector = undefined;
	// A lost device or a partially initialized renderer may reject disposal.
	try {
		activeView?.free();
	} catch {
		/* wasm already failed */
	}
	try {
		activeContext?.unconfigure();
	} catch {
		/* context already lost */
	}
	try {
		activeDevice?.destroy();
	} catch {
		/* device already lost */
	}
	activeView = undefined;
	activeContext = undefined;
	activeDevice = undefined;
}

export function stop(): void {
	if (stopped) return;
	stopped = true;
	cancelAnimationFrame(animationFrame);
	inputEvents.abort();
	activeSampler?.dispose();
	stopBoards?.();
	try {
		activePit?.close();
		if (document.pointerLockElement === canvas) document.exitPointerLock();
	} finally {
		releaseRenderer();
	}
}

function recover(error: unknown): void {
	if (stopped) return;
	console.error('Mob Pit WebGPU renderer failed', error);
	const message = 'Mob Pit could not render with WebGPU. Reload to reconnect.';
	try {
		stop();
	} finally {
		if (host) host.fail(message);
		else showStatus(message);
	}
}

function observeRenderer(): void {
	activeContext = canvas.getContext('webgpu') ?? undefined;
	activeDevice = activeContext?.getConfiguration?.()?.device;
	if (activeDevice !== undefined) {
		// The loss promise can settle even when render() continues returning.
		const device = activeDevice;
		void device.lost.then((loss) => {
			if (device === activeDevice) recover(`Device lost: ${loss.message}`);
		});
		activeDevice.addEventListener('uncapturederror', () => recover('Uncaptured GPU error'), { signal: inputEvents.signal });
	}
}

// A device destroyed during normal navigation can also settle its loss promise.
// Mark the lifecycle stopped before releasing it, and reload a closed page if
// the browser restores it from its back/forward cache.
window.addEventListener('pagehide', stop, { once: true });
window.addEventListener('pageshow', (event) => {
	if (event.persisted) location.reload();
});

function rendererAction(action: () => void): void {
	if (stopped || !activeView) return;
	try {
		action();
	} catch (error) {
		recover(error);
	}
}

const num = (value: FieldValue | undefined): number => (typeof value === 'number' ? value : 0);

async function prepareGuardians(bindings: WorkerModule): Promise<GuardianMeshes | undefined> {
	try {
		// A worker can start and never answer. Bound only this job so a
		// stalled import can fall back without cancelling the rest of mount.
		const signal = AbortSignal.any([inputEvents.signal, AbortSignal.timeout(10_000)]);
		return await runAssetWorker<GuardianMeshes>(
			new Worker(new URL('./guardian-worker.ts', import.meta.url), { type: 'module' }),
			bindings, signal
		);
	} catch {
		// The renderer can carve the same statues if workers are blocked.
		return undefined;
	}
}

async function loadRenderer() {
	if (!deferAvatars && !host?.entry) preloadAvatars();
	// Vite appends ?import to relative paths, but the generated bindings
	// live in public/. Use their absolute URL on the page and in workers.
	const gluePath = new URL(rendererScript, location.origin).href;
	let glue: RendererGlue;
	try {
		glue = await import(/* @vite-ignore */ gluePath);
		await glue.default({ module_or_path: host?.entry?.renderer ?? rendererWasm });
		host?.stage('Preparing characters');
	} catch (error) {
		throw new Error(`WebGPU renderer failed to load: ${String(error)}`);
	}
	translateAside();
	try {
		// Practice sites are sealed and the simulation supplies a constant
		// floor. None of the normal window or forecast strip is needed.
		const bindings = !airfield && !training && glue.rendererModule && !inputEvents.signal.aborted
			? { gluePath, module: glue.rendererModule() } : undefined;
		const terrain = bindings && prepareTerrain(bindings, inputEvents.signal);
		const start = parseRoom(forcedZone ?? DEFAULT_ZONE);
		if (start) terrain?.prime({ seed: PIT_WORLD.defaultSeed, x: start[0], y: start[1] });
		const soil = capture ? viewSoil(glue) : undefined;
		const prepare = avatarPreparation(glue, gluePath, inputEvents.signal);
		const loader = (bytes?: ArrayBuffer) => avatarLoader(inputEvents.signal, () => activeView, prepare, cover.progress,
			bytes ? new Uint8Array(bytes) : undefined);
		let library = deferAvatars ? undefined : loader(host?.entry?.characters);
		const loadAvatars = async (view: PitView) => {
			const installed = await (library ??= loader())(view);
			if (installed) inspector?.recording?.wardrobe();
			return installed;
		};
		const mount = async () => {
			// Read the device the renderer actually acquired. This also runs
			// on remount, which may pick a different adapter after device loss.
			const compact = () => softwareAdapter(canvas.getContext('webgpu')?.getConfiguration?.()?.device);
			const sampling = liveSampling(params, style, habitats);
			const open = () => glue.PitRenderer.mount(canvas as HTMLCanvasElement, habitats, practiceIndex, airfield,
				habitats && bindings ? prepareGuardians(bindings) : undefined,
				compact, sampling, style.quality, style.inspect !== 0);
			const view = await (profileGpu ? mountWithGpuTiming(open) : open());
			if (profileGpu || capture) {
				const software = compact();
				const temporal = sampling === 'auto' ? software ? 'off' : 'native' : sampling;
				inspector = inspectRenderer(view, canvas, {
					habitats, practice: practiceIndex, airfield, style: { ...style, temporal }, compact: software
				}, profileGpu, capture);
			}
			if (inspector?.recording) soil?.seed(inspector.recording.earth, inspector.recording.water);
			applyStyle(view, style);
			if (habitats && !closeOrbit) view.setCameraPreset(initialPreset);
			if (bindings && typeof Worker !== 'undefined') {
				view.setCompanionBuilder(companionBuilder(bindings, inputEvents.signal));
				view.setHairGrower(hairGrower(bindings, inputEvents.signal));
			}
			return view;
		};
		const view = await mount();
		const initialOrbit = habitats && !params.has('camera') && !params.has('toward') && view.cameraPreset() === 'exploration'
			? view.captureCamera() : undefined;
		return { view, glue, loadAvatars, terrain, mount, soil, initialOrbit };
	} catch (error) {
		// Mount may have configured a device before a later initialization failed.
		try {
			observeRenderer();
			if (stopped) releaseRenderer();
		} catch {
			/* No usable canvas context */
		}
		throw new Error(`WebGPU mount failed: ${String(error)}`);
	}
}

// The predictor is synchronous, including all pending inputs replayed on
// a server delta. Reuse one buffer for the whole lifetime of this client.
function packMotion(frame: Float64Array, state: EntityFields): void {
	frame[0] = num(state.x);
	frame[1] = num(state.y);
	frame[2] = num(state.vx);
	frame[3] = num(state.vy);
	frame[4] = num(state.dash);
	frame[5] = num(state.cd);
	frame[6] = num(state.z);
	frame[7] = num(state.vz);
	frame[8] = num(state.air);
	frame[9] = num(state.buf);
	frame[10] = state.held === true ? 1 : 0;
	frame[11] = num(state.ambient);
	frame[12] = num(state.travel);
	// The high bit is a valid skid flag or a crushed corner.
	frame[13] = num(state.drive) >>> 0;
	frame[14] = num(state.dents) >>> 0;
}

function packFrame(frame: Float64Array, state: EntityFields, input: PitInput): void {
	packMotion(frame, state);
	frame[15] = input.mx;
	frame[16] = input.my;
	frame[17] = input.buttons;
	frame[18] = input.yaw;
	frame[19] = input.pitch;
	frame[20] = input.shot;
	frame[21] = input.delayMs;
}

function unpackStep(next: Float64Array): Record<string, FieldValue> {
	return {
		x: next[0] ?? 0,
		y: next[1] ?? 0,
		vx: next[2] ?? 0,
		vy: next[3] ?? 0,
		dash: next[4] ?? 0,
		cd: next[5] ?? 0,
		z: next[6] ?? 0,
		vz: next[7] ?? 0,
		air: next[8] ?? 0,
		buf: next[9] ?? 0,
		held: (next[10] ?? 0) !== 0,
		ambient: next[11] ?? 0,
		travel: next[12] ?? 0,
		drive: next[13] ?? 0,
		dents: next[14] ?? 0
	};
}

export type Drawn = {
	fight?: { key: string; side: 0 | 1; yaw: number };
	walker?: number;
	street_facing?: boolean;
	street_target?: number;
	street_free?: boolean;
	street_ready?: boolean;
	stumble?: number;
	knockdown?: number;
	k: string;
	speaking?: boolean;
	/** In the one frame in which it begins to say this. */
	say?: string;
	tie?: 'mate' | 'foe' | 'apart';
	kind: 'player' | 'mob' | 'ghost' | 'resident' | 'aircraft';
	slot?: number;
	flight?: number[];
	destination?: number[];
	avatar?: number;
	look?: number;
	gear?: number;
	pet?: number;
	pet_coat?: number;
	/** Confirmed charm, including the mastery flag. */
	pet_charm?: number;
	pet_status?: number;
	pet_offset?: number;
	pet_focus?: boolean;
	pet_view?: number[];
	pet_level?: number;
	/** A mob that is a person: the seed of its look and kit. */
	raider?: number;
	physique?: number;
	condition?: number;
	wear?: number;
	arms?: number;
	ammo?: number;
	rx: number;
	ry: number;
	x: number;
	y: number;
	z: number;
	face: number;
	tier: number;
	mine: boolean;
	dead: boolean;
	hp: number;
	swing?: number;
	pulling?: number;
	locals?: number;
	tumble?: number;
	combo?: number;
	defense?: number;
	shot?: number;
	dash?: number;
	vz?: number;
	airborne?: boolean;
	travel?: number;
	drive?: number;
	pending_exit?: number;
	stretched?: boolean;
	approach?: number;
	dents?: number;
	throttle?: number;
	hand?: boolean;
	ambient?: number;
	vx?: number;
	vy?: number;
	held?: boolean;
	state?: number;
	tele?: number;
	teleRadius?: number;
	interest?: number;
};

/**
 * `wave` is the run of the entity's room when that room is an arena in a
 * run: its own mobs are that wave's raiders, each a person of its own.
 */
function drawnOf(entity: RenderedEntity, mine: boolean, wave?: { depth: number; wave: number }): Drawn | undefined {
	if (entity.stale || isPit(entity) || isPillar(entity)) return undefined;
	const room = parseRoom(entity.zoneId);
	if (room === undefined) return undefined;
	if (airfield && isAircraft(entity)) {
		const a = aircraftFields(entity);
		return { k: entity.key, kind: 'aircraft', slot: a.slot, rx: room[0], ry: room[1],
			x: a.x, y: a.y, z: a.z, face: a.heading, tier: 0, mine: false, dead: false, hp: 1 };
	}
	if (isMob(entity)) {
		const mob = mobFields(entity);
		return {
			k: entity.key,
			kind: 'mob',
			raider: wave !== undefined && mob.from === 0 ? avatarSeed(`${entity.key}:${wave.depth}:${wave.wave}`) : undefined,
			rx: room[0],
			ry: room[1],
			x: mob.x,
			y: mob.y,
			z: mob.z,
			travel: mob.travel,
			face: mob.face,
			tier: mob.tier,
			mine: false,
			dead: false,
			hp: mob.hp,
			state: mob.state,
			tele: mob.tele,
			teleRadius: TIERS[mob.tier || 1]?.tele ?? 1
		};
	}
	if (isRider(entity)) {
		const rider = riderFields(entity);
		return {
			k: 'rider/' + rider.handle,
			kind: 'resident',
			avatar: rider.look & 1, look: rider.look, gear: rider.gear, physique: rider.physique,
			rx: room[0], ry: room[1], x: rider.x, y: rider.y, z: rider.z,
			vx: rider.vx, vy: rider.vy, face: rider.face, tumble: rider.tumble / 255,
			drive: rider.drive >>> 0, dents: rider.dents >>> 0,
			travel: rider.drive ? 5 | ((rider.handle >>> 8) << 6) : 0,
			dash: rider.dash, approach: rider.approach,
			tier: 0, mine: false, dead: false, hp: 100
		};
	}
	if (!isPlayer(entity)) return undefined;
	const player = playerFields(entity);
	return {
		k: entity.key,
		kind: 'player',
		flight: airfield ? words(entity.fields) : undefined,
		avatar: player.look === undefined ? avatarIndex(player.name) : player.look & 1,
		look: player.look,
		gear: player.gear,
		pet: petKind(player.pet) || undefined,
		pet_coat: petCoat(player.pet) || undefined,
		pet_charm: (player.pet >> 5) || undefined,
		pet_status: player.petStatus || undefined,
		pet_offset: player.petOffset || undefined,
		pet_level: player.pet ? player.level : undefined,
		physique: player.physique,
		condition: player.condition || undefined,
		wear: player.wear || undefined,
		rx: room[0],
		ry: room[1],
		x: player.x,
		y: player.y,
		z: player.z,
		face: player.face,
		tier: 0,
		mine,
		dead: player.dead,
		hp: player.hp,
		travel: player.travel,
		drive: (player.drive >>> 0) || undefined,
		dents: (player.dents >>> 0) || undefined,
		approach: player.drive && player.dash ? player.cd | (player.buf << 8) : undefined,
		throttle: player.drive && !player.dash ? (player.buf << 24 >> 24) / 127 : undefined,
		hand: player.drive ? player.held : undefined,
		ambient: mine || player.travel || player.drive ? player.ambient : undefined,
		vx: player.vx,
		vy: player.vy,
		airborne: player.air > 0,
		vz: player.vz,
		dash: player.dash,
		shot: player.combat & 255,
		combo: (player.combat >>> 8) & 255,
		defense: (player.combat >>> 16) & 255,
		swing: player.swing
	};
}

const { api, pitApi, connection, hudOptions, join } = pitSession(name);

void loadRenderer()
	.then(async mounted => {
		activeView = mounted.view;
		observeRenderer();
		if (stopped) releaseRenderer();
		else if (deferAvatars || (await cover.install(() => mounted.loadAvatars(mounted.view)) && !stopped)) start(mounted);
	})
	.catch(recover);

function start({ view: initial, glue, loadAvatars, terrain, mount, soil, initialOrbit }: Awaited<ReturnType<typeof loadRenderer>>): void {
	let view = initial;
	let shoulderArrival = initialOrbit;
	if (airfield) cover.joining('Joining the airfield');
	let remounting: { camera: number[]; effects: number[] } | undefined;
	let avatarsInstalled = !deferAvatars;
	let avatarRequest: Promise<boolean> | undefined;
	let waitingForAvatars: Promise<boolean> | undefined;
	let retryVisitorsAt = 0;
	function requestAvatars() {
		return avatarRequest ??= loadAvatars(view).then(ok => {
			avatarsInstalled = ok;
			return ok;
		}).finally(() => { avatarRequest = undefined; });
	}
	function visitorsReady(now: number) {
		// Streaming a bystander's outfit should never interrupt a held key,
		// trigger or reload. Enlisting and orbit can join this same request.
		if (!avatarsInstalled && !avatarRequest && now >= retryVisitorsAt) {
			void requestAvatars().catch(() => { retryVisitorsAt = performance.now() + 30_000; });
		}
		return avatarsInstalled;
	}
	function installPlayers() {
		if (waitingForAvatars) return waitingForAvatars;
		cover.characters();
		waitingForAvatars = cover.install(requestAvatars).then(ok => {
			waitingForAvatars = undefined;
			// The studio has a separate canvas. It can suspend world frames
			// on software adapters, so release an already playable view here.
			if (ok && pit.arrival.snapshot()?.status === 'playable') cover.show();
			return ok;
		});
		return waitingForAvatars;
	}
	function playersReady() {
		if (!avatarsInstalled) void installPlayers();
		return avatarsInstalled;
	}
	let reports: Float64Array = new Float64Array();
	let predictionClient: MobPitClient | undefined;
	const ground = earthUpdates(
		{
			module: glue,
			send({ seed, x, y, cuts }) {
				if (!soil) return glue.pitStepEarth(seed, x, y, cuts);
				if (!soil.send(seed, x, y, cuts)) return false;
				inspector?.recording?.earth(seed, x, y, cuts);
				return true;
			},
			water({ seed, x, y, pools }) {
				if (!soil) return glue.pitStepPools(seed, x, y, pools);
				if (!soil.water(seed, x, y, pools)) return false;
				inspector?.recording?.water(seed, x, y, pools);
				return true;
			}
		},
		{ module: PURES_WASM_URL, send: report => !!predictionClient?.pures.loaded() && predictionClient.pures.tellEarth(report),
			water: report => !!predictionClient?.pures.loaded() && predictionClient.pures.tellPools(report) }
	);
	let predictedRoom: { zone: string; seed: number; x: number; y: number } | undefined;
	const stepFrame = new Float64Array(22);
	const motion = stepFrame.subarray(0, 15);
	const packedInput = stepFrame.subarray(15);
	const predict = (state: EntityFields, input: PitInput, _dtMs: number): Record<string, FieldValue> => {
		// The room drains inputs without stepping a dead player. Keep the SDK's
		// acknowledgments and replay queue intact until it reports a respawn.
		if (state.dead === true) return {};
		// `pit` is still unset while createMobPitClient runs. Until hello and
		// the authority room exist, return nothing: the same as the scratch
		// module before setContext. Read the room at call time so a doorway
		// handoff (authority already moved) steps in the new room.
		if (stopped || predictionClient === undefined) return {};
		const hello = predictionClient.hello();
		const zone = predictionClient.room();
		if (hello === undefined || zone === undefined) return {};
		try {
			packFrame(stepFrame, state, input);
			if (airfield) {
				const next = glue.flightStepFields(flightState(motion, state), packedInput, reports, hello.seed);
				if (needsDoorConfirmation(Number(state.motor ?? 0), next[next.length - 4]!)) return {};
				return { ...unpackStep(next), ...unpackPilot(next) };
			}
			if (predictedRoom?.zone !== zone || predictedRoom.seed !== hello.seed) {
				const room = parseRoom(zone);
				if (room === undefined) return {};
				const [x, y] = room;
				// Reconciliation can arrive before setFocus. Supply only
				// completed jobs. A miss still runs the exact same Rust step.
				if (!remounting) {
					terrain?.supply(view, hello.seed, x, y);
					view.primePrediction(hello.seed, x, y);
				}
				predictedRoom = { zone, seed: hello.seed, x, y };
			}
			// The SDK reconciles pending input before notifying delta
			// listeners. See the new bed on the first replay as well.
			ground.sync(predictionClient.client.authority, hello.seed);
			const { x, y } = predictedRoom;
			// Until the ticket arrives the watched street can already
			// supply the new room's parking, damaged walls and craters.
			const previous = num(state.roadPreview);
			const edge = motion[13] && Math.max(Math.abs(motion[0]!), Math.abs(motion[1]!)) > ROOM_SIZE / 2;
			if ((previous || edge) && !remounting) {
				// Restore this client's watched survey too. Reconciliation can
				// precede delta delivery, and views may share the Wasm cache.
				// Only Rust decides whether the vehicle actually crosses.
				const dx = previous ? (Math.abs(previous) === 1 ? previous : 0)
					: Math.abs(motion[0]!) > ROOM_SIZE / 2 ? Math.sign(motion[0]!) : 0;
				const dy = previous ? (Math.abs(previous) === 2 ? Math.sign(previous) : 0)
					: Math.abs(motion[1]!) > ROOM_SIZE / 2 ? Math.sign(motion[1]!) : 0;
				if (dx) ground.sync(predictionClient.client.zone(roomZone(x + dx, y)), hello.seed);
				if (dy) ground.sync(predictionClient.client.zone(roomZone(x, y + dy)), hello.seed);
				const next = view.streetStep(motion, packedInput, hello.seed, x, y, previous);
				return { ...unpackStep(next), roadPreview: next[15] ?? 0 };
			}
			glue.pitStepFrame(stepFrame, hello.seed, x, y);
			const next = unpackStep(stepFrame);
			const facing = packedInput[0];
			if (facing !== undefined && Number.isFinite(facing)) next.face = facing;
			if (previous) next.roadPreview = 0;
			return next;
		} catch (error) {
			// Prediction can also be called during socket event delivery. Let it
			// unwind before closing the connection.
			queueMicrotask(() => recover(error));
			return {};
		}
	};
	const pit = createMobPitClient({
		...connection,
		simulation: host?.entry?.simulation,
		pinContent,
		wake: !airfield && wakeInitial,
		neighbours: !airfield,
		// Boarding changes the reference point from the pilot's shoes to
		// the aircraft origin. The rig animates that change in both directions.
		// Easing the same correction again would slide the entire parked
		// aircraft across the apron. Ordinary tick interpolation stays on.
		...(airfield ? { corrections: { player: {
			x: { mode: 'snap' as const }, y: { mode: 'snap' as const }, z: { mode: 'snap' as const }
		} } } : { corrections: { player: { face: { mode: 'snap' as const } } } }),
		predict
	});
	if (host) host.entry = undefined;
	predictionClient = pit;
	activePit = pit;
	const client = pit.client;
	const zoneFor = (id: string) => client.zone(id);
	if (!airfield) client.on('delta', (id, delta) => {
		const hello = pit.hello();
		if (!hello || stopped) return;
		const zone = zoneFor(id);
		rendererAction(() => ground.sync(zone, hello.seed, delta.creates.find(isPit)?.id));
	});

	const hud = new Hud({
		title: habitats ? 'Mob Pit · Habitats' : 'Mob Pit · WebGPU',
		hint: host || airfield ? undefined : 'WASD move, W twice and hold to sprint · F use, ride, or leave when stopped · Shift + F pull someone out · Driving W/S accelerate or brake and reverse, A/D steer, Space brake, E handbrake · 1–5 draw firearm, hold Tab for all weapons and charges, H holster, L loadout, I controls · Hold Space for three strikes · Hold Shift to guard or press just before impact to parry · E + direction to dodge · R / click laser (bounces off walls, ramps and floors) · Z blast the ground ahead · Shift + Z demolish · Shift + X dig a tunnel · Q jump · V first person · C lag compensation · N wake rooms in reach · 9 choose a pet, 7 cycle, 8 ability, 0 close camera · O debug overlay · P prediction · G server ghost. On a controller use left stick to move, right stick to look, X to strike, LT to guard, RT to fire, hold LB for weapons and charges, L3 to sprint, B / RB to dodge, A to jump, R3 for first person and View for lag compensation. With weapons holstered, Menu opens Pets. D-pad left/right cycle pets, up uses the ability and down toggles the close camera. Y boards or leaves a ride. LT + Y pulls someone out. Steer with the left stick, drive with RT, brake or reverse with LT, and pull the handbrake with B.',
		client,
		...hudOptions
	});
	hud.root.classList.add('webgpu-hud');
	const credits = document.createElement('a');
	credits.href = '/mobpit-renderer/vesper/THIRD_PARTY_LICENSES.md';
	credits.textContent = 'Animation credits';
	credits.target = '_blank';
	credits.rel = 'noopener';
	credits.style.color = 'inherit';
	hud.root.append(credits);
	if (!host && !training && !airfield && !habitats) {
		const strip = document.createElement('a');
		strip.className = 'ks-link';
		strip.href = guestAirfield(params);
		strip.textContent = 'Fly at Kestrel Sound ↗';
		hud.root.prepend(strip);
	}
	const chooseCamera = (preset: string) => rendererAction(() => {
		if (remounting) return;
		shoulderArrival = undefined;
		// Keep a portrait's temporary orbit until its owner dismisses it.
		const portrait = priorOrbit && view.captureCamera();
		if (portrait && priorOrbit) view.restoreCamera(priorOrbit);
		if (preset === 'close') view.setCamera(view.cameraState()[0], 1.32, 3.25);
		else view.setCameraPreset(preset);
		if (portrait) {
			priorOrbit = view.captureCamera();
			view.restoreCamera(portrait);
		}
	});
	const field = habitats ? habitatHud(params, inputEvents.signal, () => living?.markHome(), () => living?.browseSeeds(), !!host, chooseCamera) : undefined;
	const spare = (target: PitView) => {
		if (softwareAdapter(activeDevice)) target.spareShaders();
	};
	spare(view);
	let debug = sceneLinks && (habitats || airfield ? params.get('debug') === '1' : params.get('debug') !== '0');
	field?.debug(debug);
	hud.toggle('Debug overlay (celld node per room)', debug, (on) => {
		debug = on;
		field?.debug(on);
	}, 'o');
	hud.toggle('Client prediction', true, (on) => client.setPredictionEnabled(on), 'p');
	hud.toggle(
		airfield ? 'Cockpit or first person' : 'First-person view (click to look, R / click / RT fires)',
		false,
		(on) =>
			rendererAction(() => {
				if (document.body.classList.contains('fp-active')) return;
				shoulderArrival = undefined;
				view.setView(on ? 'first' : 'third');
				if (!on && document.pointerLockElement === canvas) document.exitPointerLock();
			}),
		'v',
		airfield ? PAD.view : PAD.r3
	);
	let compensated = true;
	if (!airfield) hud.toggle('Lag compensation (ranged)', true, (on) => (compensated = on), 'c', PAD.view);
	let ghostOn = !habitats && !airfield;
	hud.toggle('Server ghost', ghostOn, (on) => (ghostOn = on), 'g');
	let cullOn = true;
	hud.toggle('Skip off-screen entities', true, (on) => (cullOn = on), airfield ? undefined : 'k');
	let lodOn = true;
	hud.toggle(
		'Level of detail (props and mobs)',
		true,
		(on) => {
			lodOn = on;
			rendererAction(() => view.setLod(on));
		},
		habitats || airfield ? undefined : 'l'
	);
	hud.toggle(
		'Wake rooms in reach (doorway neighbours you walk up to)',
		wakeInitial,
		on => pit.setWakeRooms(on),
		'n'
	);
	const telemetry = new GameplayTelemetry();
	let corrections = 0;
	let lastCorrection = 0;
	client.on('correction', (c) => {
		corrections += 1;
		lastCorrection = Math.hypot(c.errors.x ?? 0, c.errors.y ?? 0);
		telemetry.corrected(lastCorrection);
	});

	const labels = div('labels', canvas.parentElement!);
	const labelNodes = new Map<string, HTMLDivElement>();
	const activeLabels = new Set<string>();
	function label(key: string, x: number, y: number, up: number, text: string, cls = ''): void {
		activeLabels.add(key);
		const className = cls ? `label ${cls}` : 'label';
		let el = labelNodes.get(key);
		if (el === undefined) {
			el = div(className, labels);
			labelNodes.set(key, el);
		}
		if (el.textContent !== text) el.textContent = text;
		if (el.className !== className) el.className = className;
		const point = view.project(x, up, y);
		el.style.display = point.length === 2 ? '' : 'none';
		if (point.length === 2) el.style.transform = `translate(${point[0]}px, ${point[1]}px) translate(-50%, -100%)`;
	}

	const popups = new Map<string, { zone: string; x: number; y: number; text: string; cls: string; born: number; until: number }>();
	const panels = createMobPitPanels({
		pit,
		api,
		pitApi,
		hud,
		pinContent,
		debug: () => debug,
		compact: () => field !== undefined && !debug,
		heading: field?.room,
		popup(key, zone, x, y, text, cls, ttl) {
			const now = performance.now();
			const existing = popups.get(key);
			popups.set(key, {
				zone: /:(pit\.-?\d+\.-?\d+):/.exec(key)?.[1] ?? zone,
				x,
				y,
				text,
				cls: `pit-pop ${cls}`,
				born: existing?.born ?? now,
				until: now + ttl
			});
		}
	});
	if (habitats) panels.setSurvey(() => activeView?.chartSurvey() ?? '[]');
	const showCombat = combatIndicator(panels.xpPanel);
	stopBoards = panels.boards.stop;
	const trauma = new Trauma({ x: 0.2, y: 0.14, roll: 0.05 });
	// Chromium can consume the pending change when a render frame
	// polls .matches ahead of the media event. Share one snapshot
	// between gameplay and the GPU until the next preference change.
	const motionQuery = matchMedia('(prefers-reduced-motion: reduce)');
	const reduceMotion = { matches: motionQuery.matches };
	if (!field) activeView?.setReducedMotion(reduceMotion.matches);
	motionQuery.addEventListener('change', event => {
		reduceMotion.matches = event.matches;
		if (!field) activeView?.setReducedMotion(reduceMotion.matches);
	}, { signal: inputEvents.signal });
	const effects = new Map<string, { points: Vec3[]; color: number; radius: number; until: number; born: number; held?: number; normal?: Vec3; opacity?: number; look?: Particle }>();
	let effectSeq = 0;
	const worldPoint = (zone: string, point: Vec3): Vec3 => {
		const [rx, ry] = parseRoom(zone) ?? [0, 0];
		return [point[0] + rx * ROOM_SIZE, point[1] + ry * ROOM_SIZE, point[2]];
	};
	function effect(points: Vec3[], color: number, radius: number, ms: number, key = `effect-${effectSeq++}`, normal?: Vec3, look?: Particle): string {
		const born = performance.now();
		effects.set(key, { points, color, radius, born, until: born + ms, normal, look });
		return key;
	}
	/** A mark that lasts for as long as it is asked for each frame: an
	 * arena's rune, its portals and what lies on its floor. One point with
	 * a normal is a disc, one without is a ball, two are a beam whose shape
	 * must stay the same under its key. */
	function mark(key: string, points: Vec3[], color: number, radius: number, opacity: number, normal?: Vec3): void {
		const now = performance.now();
		const held = effects.get(key);
		const born = held !== undefined && held.color === color && held.radius === radius ? held.born : now;
		effects.set(key, { points, color, radius, born, until: now + 200, normal, opacity });
	}
	/** A laser went from point to point: it chars what it met there, and sparks fly
	 * back to where it came from. */
	function burn(zone: string, [from, ...path]: Vec3[]): void {
		const room = parseRoom(zone);
		if (!habitats || !room || remounting || stopped) return;
		for (const at of path) {
			const way = from.map((v, k) => v - at[k]);
			const far = Math.max(Math.hypot(...way), 1e-3);
			view.burn(room[0], room[1], ...at, way[0] / far, way[1] / far, way[2] / far);
			from = at;
		}
	}
	const bolt = (path: Vec3[]) => effect(path, 0xff3b5c, 0.008, 220, undefined, undefined, { kind: 'bolt' });
	/** What the room said of the last shot, and where that went. */
	let said: { at: Vec3; hit: boolean; until: number } | undefined;
	function marker(record: ShotRecord): void {
		const p = (pt: Vec3) => worldPoint(record.zone, pt);
		// In first person it leaves the right hand, or one would look along it.
		const side = view.view() === 'first' ? 0.25 : 0;
		const [x, y, z] = record.origin;
		const start = p([x + view.forwardY() * side, y - view.forwardX() * side, z - 0.3]);
		const points = [start, ...record.path.map((h) => p(h.point))];
		if (habitats) {
			bolt(points);
			pit.verdict(record.id).then((v) => {
				const hit = v.hit !== undefined;
				said = { at: p([v.x, v.y, v.z]), hit, until: performance.now() + 450 };
				if (hit) trauma.add(0.3);
			});
			return;
		}
		effect(points, 0xff3b5c, 0.05, 220);
		for (const h of record.path) if (h.normal !== undefined) effect([p(h.point)], 0xffe28a, 0.22, 700, undefined, h.normal);
		const key = effect([p(record.point)], 0xffd166, 0.175, 4000);
		pit.verdict(record.id).then((v) => {
			if (effects.has(key)) effect([p([v.x, v.y, v.z])], v.hit !== undefined ? 0x3ddc84 : 0xff5252, 0.175, 1200, key);
			const path = v.path.map((h) => p([h.x, h.y, h.z]));
			effect([start, ...(path.length ? path : [p([v.x, v.y, v.z])])], v.hit !== undefined ? 0x3ddc84 : 0xff8a8a, 0.02, 440);
			if (v.hit !== undefined) trauma.add(0.3);
		});
	}
	pit.on('blast', ({ x, y, z, size }, zone) => {
		const room = parseRoom(zone);
		if (!room || remounting || stopped) return;
		if (!arms.reduceFlashes()) ground.blast(view, room[0], room[1], x, y, z, size);
		const here = parseRoom(pit.room() ?? '');
		if (!here) return;
		const me = playerFields({ fields: client.predicted() ?? {} });
		const dx = (room[0] - here[0]) * ROOM_SIZE + x - me.x;
		const dy = (room[1] - here[1]) * ROOM_SIZE + y - me.y;
		const distance = Math.hypot(dx, dy, z - me.z);
		if (!reduceMotion.matches) trauma.add(0.56 * size * Math.max(0, 1 - distance / (17 * size)));
		field?.blast(distance / size, (dx * view.forwardY() - dy * view.forwardX()) / Math.max(1, distance));
	});
	pit.on('shot', (v, zone) => {
		const from = pit.shots.get(v.shot)?.origin;
		if (!from) return;
		const path = v.path.map((h): Vec3 => [h.x, h.y, h.z]);
		burn(zone, [from, ...path, ...(v.hit !== undefined ? [[v.x, v.y, v.z] as Vec3] : [])]);
	});
	pit.on('beam', (b, zone) => {
		const points = [[b.x, b.y, b.z] as Vec3, ...b.path.map((h): Vec3 => [h.x, h.y, h.z]), [b.endX, b.endY, b.endZ] as Vec3];
		burn(zone, b.hit !== undefined ? points : points.slice(0, -1));
		const path = points.map((p) => worldPoint(zone, p));
		if (habitats) bolt(path);
		else effect(path, b.hit !== undefined ? 0x3ddc84 : 0xff8a8a, 0.04, 440);
	});

	let lastRoom: string | undefined;
	let roomLayout: ReturnType<typeof pit.pures.pitRoom> | undefined;
	let lastSeed: number | undefined;
	const health = new Map<string, { hp: number; stopUntil: number; row: Drawn }>();
	const crossing = new Map<string, { row: Drawn; until: number }>();
	const slides = new Map<string, { from: Drawn; born: number }>();
	const killed = new Map<string, number>();
	/** Mobs that fell. A raider lies where it died for a moment; the stones of a guardian stay with the renderer. */
	const fallen = new Map<string, { row: Drawn; until: number }>();
	pit.on('kill', (event, zone) => {
		const key = `${zone}:${event.mob}`;
		const now = performance.now();
		// Keep the long beat for a confirmed finisher. It only affects
		// presentation. Commands and server reconciliation keep running.
		if (pit.room() === zone && pit.hello()?.entity === event.killer && !killed.has(key)) {
			const local = health.get(`${zone}:${event.killer}`);
			if (local) local.stopUntil = Math.max(local.stopUntil, now + 80);
			trauma.add(0.39);
		}
		killed.set(key, now);
		crossing.delete(key);
	});

	const signal = inputEvents.signal;
	const catalog: Catalog = JSON.parse(view.wardrobeCatalog());
	const sword = catalog.slots.find(field => field.key === 'sword')!;
	const baseLayer = catalog.slots.find(field => field.key === 'base')!;
	let fights: ReturnType<typeof streetFights> | undefined;
	const returning = returningFromPractice();
	const character = wardrobe({
		pit, signal, catalog,
		preview: async canvas => {
			if (signal.aborted || remounting) throw new Error('Renderer is unavailable');
			if (!avatarsInstalled && !await installPlayers()) throw new Error('Characters are unavailable');
			return view.fittingRoom(canvas, reduceMotion.matches);
		},
		blocked: () => !!fights?.busy() || !!remounting || !!waitingForAvatars || !!host?.paused() || (airfield && !!(Number((client.predicted() ?? pit.me()?.fields)?.motor) & 15)),
		// Named demo links and a trip back from practice go straight to play. Account
		// creation and the normal standalone entry offer a first-time creator.
		start: params.get('creator') === '1' ? 'open' : airfield || training || returning || (!host && (params.has('name') || !!fightStart)) ? 'play' : 'create'
	});
	const menuOpen = () => !!remounting || !!waitingForAvatars || !!host?.paused() || character.open();
	const paused = menuOpen;
	const seated = (motor: number) => {
		const phase = (motor >> 4) & 15;
		return !paused() && (phase === 2 || phase === 3);
	};
	const mouse = airfield ? flightPointer(canvas, signal,
		() => seated(Number((client.predicted() ?? pit.me()?.fields)?.motor)), (dx, dy) => rendererAction(() => view.look(dx, dy))) : undefined;
	const controls = airfield ? flightControls(signal, paused, (site, engage) => {
		const state = client.predicted() ?? pit.me()?.fields;
		const hello = pit.hello();
		if (!state || !hello) return new Float64Array();
		packMotion(motion, state);
		return glue.flightCruise(flightState(motion, state), hello.seed, new Float64Array(site), engage);
	}, mouse?.stick) : undefined;
	const flight = airfield ? flightDisplay(canvas, signal, !!host,
		(host ? host.city : guestCityTravel(location.href))?.market) : undefined;
	const living = habitats ? expedition(params, signal, () => view.gardenSeeds(), paused) : undefined;
	const stones = pieces(report => pit.pures.loaded() && pit.pures.tellPieces(report));
	let priorOrbit: Float64Array | undefined;
	let greetingOrbit: number[] | null | undefined;
	const companions = companionHud(panels.xpPanel, signal,
		(): boolean => airfield || paused() || arms.modal || !!living?.browsing(),
		() => client.authority?.connection.canSendInput() ?? false, kind => activeView?.prepareCompanion(kind));
	const arena = encounterHud({
		stack: panels.top,
		pit,
		signal,
		blocked: () => paused() || !!living?.browsing(),
		worn: (item) => {
			const mine = character.current();
			return mine !== undefined && wearing(catalog.slots, mine.gear, item) === mine.gear;
		},
		equip: (item) => {
			const mine = character.current();
			return mine !== undefined && character.equip(wearing(catalog.slots, mine.gear, item), `${itemName(item)} equipped`);
		}
	});
	// Floor heights under the rune and the mob slots of the current room.
	const arenaFloor = { room: '', heights: new Map<string, number>() };
	const floorAt = (zone: string, seed: number, room: readonly [number, number], x: number, y: number): number => {
		if (arenaFloor.room !== `${seed}:${zone}`) {
			arenaFloor.room = `${seed}:${zone}`;
			arenaFloor.heights.clear();
		}
		const key = `${x},${y}`;
		let height = arenaFloor.heights.get(key);
		if (height === undefined) {
			height = pit.pures.floorPatch({ seed, roomX: room[0], roomY: room[1], x, y, radius: 0, rings: 1, segments: 4 })[0] ?? 0;
			arenaFloor.heights.set(key, height);
		}
		return height;
	};
	const lootSeen = new Map<string, number>();
	let riding = false;
	const sound = field?.sound ?? new HabitatSound(signal);
	const arms = fieldArms({
		defending: () => !!fights?.defending(),
		fighting: () => !!fights?.busy(),
		pit, canvas, signal, params: airfield ? new URLSearchParams() : params,
		drawn: training || returning,
		debris(zone, at, strength) {
			// The arms clock reaches the fuse after ground.draw has applied
			// this tick's cuts. Reuse the exposed surface without playing a
			// second detonation sound or adding another camera kick.
			const room = parseRoom(zone);
			if (room && !remounting && !stopped) return view.blast(...room, ...at, strength);
		},
		travel: !airfield && (!host || !!host.training), view: () => view, effect, playersReady,
		sound,
		audio: field?.audio, paused: (): boolean => airfield || riding || paused() || !!living?.browsing() || companions.open(),
		choosing: () => wheel.open,
		reduced: () => reduceMotion.matches
	});
	/** The charge in hand. */
	let held: Charge | undefined;
	const wheel = weaponWheel({
		canvas, signal, sectors: arms.sectors, tab: () => !arms.scores,
		tapTab: () => fights?.needsInput() ? fights.focusFromKeys : undefined,
		hand: () => arms.hand ?? held ?? 'hands',
		blocked: () => !!fights?.busy() || airfield || riding || paused() || arms.pending || companions.open() || character.open() || !!chargeBlocked(),
		take(id) {
			build.stop();
			arms.take(id);
			held = isCharge(id) ? id : undefined;
		}
	});
	const build = buildMode(canvas, signal, () => !!fights?.busy() || airfield || riding || paused() || arms.active || arms.pending || arms.modal ||
		!!living?.browsing() || companions.open());
	if (habitats) fights = streetFights({
		pit, signal,
		sound, pulse: arms.pulse, view: () => view, onPress: immediateInput,
		shake: amount => { if (!reduceMotion.matches) trauma.add(amount); },
		blocked: () => menuOpen() || wheel.open || build.active() || held !== undefined || arms.active || arms.pending ||
			arms.modal || riding || !!living?.browsing() || companions.open() || !!field?.controlsOpen() ||
			!!document.querySelector('.pit-rooms.chart-open')
	});
	const sampler = new InputSampler(window, () => paused() || arms.modal || !!living?.browsing() || companions.open() || fieldPad.consumed, 'melee');
	activeSampler = sampler;
	pit.on('activity', event => living?.announce(event.message));
	const commandFrames = new InputPacer({
		tickRate: () => client.authority?.connection.welcome?.tickRate,
		waiting: () => client.waitingInputs,
		pending: () => client.pendingInputCount
	});
	let chargeQueued: false | Charge = false;
	const chargeBlocked = () => arms.modal || living?.browsing() || field?.controlsOpen() || document.querySelector('.pit-rooms.chart-open');
	const fieldPad = new FieldPad();
	window.addEventListener('blur', () => fieldPad.reset(), { signal });
	// Sample with both the display and the backup input clock. A slow
	// presentation can otherwise hide a whole press or the neutral state
	// between two presses. Both clocks share the same edge detector.
	const readFieldPad = () => {
		const pad = activeGamepad();
		wheel.update();
		if (arms.active || build.active()) held = undefined;
		fights?.pad(pad, wheel.quiet || document.hidden || !document.hasFocus());
		const blocked = airfield || wheel.open || !!fights?.busy() || arms.active || arms.pending || arms.modal || paused() || !!living?.browsing() ||
			document.hidden || !document.hasFocus();
		const action = fieldPad.read(pad, blocked, companions.open());
		const charge = padCharge(action, pad);
		if (charge) chargeQueued = charge;
		else if (action || pad?.mapping !== 'standard' || arms.active) companions.onPad(action);
	};
	let fireQueued = false;
	let lastFireAt = 0;
	window.addEventListener(
		'keydown',
		(event) => {
			if (arms.active || arms.pending || paused() || companions.open() || event.repeat || event.ctrlKey || event.metaKey || event.altKey ||
				event.target instanceof HTMLInputElement || event.target instanceof HTMLTextAreaElement ||
				(event.target instanceof HTMLElement && event.target.isContentEditable)) return;
			if (build.active()) return;
			if (event.code === 'KeyR') fireQueued = true;
			const charge = keyboardCharge(event);
			if (charge && !chargeBlocked()) chargeQueued = charge;
		},
		{ signal }
	);
	let clickFrom: { x: number; y: number } | undefined;
	canvas.addEventListener(
		'pointerdown',
		(event) =>
			rendererAction(() => {
				if (arms.active || event.button !== 0) return;
				if (view.view() === 'first') {
					if (document.pointerLockElement !== canvas) {
						Promise.resolve(canvas.requestPointerLock?.()).catch(() => {});
						return;
					}
					fireQueued = true;
					return;
				}
				clickFrom = { x: event.clientX, y: event.clientY };
			}),
		{ signal }
	);
	window.addEventListener(
		'pointerup',
		(event) => {
			if (event.button !== 0 || clickFrom === undefined) return;
			if (Math.hypot(event.clientX - clickFrom.x, event.clientY - clickFrom.y) <= CLICK_SLOP_PX) fireQueued = true;
			clickFrom = undefined;
		},
		{ signal }
	);
	document.addEventListener(
		'mousemove',
		(event) =>
			rendererAction(() => {
				if (arms.active || mouse?.dragging() || view.view() !== 'first' || document.pointerLockElement !== canvas) return;
				view.look(event.movementX, event.movementY);
			}),
		{ signal }
	);

	const enterAirfield = () => {
		const destination = new URL(location.href);
		if (host) destination.searchParams.set('airfield', '1');
		else destination.searchParams.set('zone', AIRFIELD_ZONE);
		location.replace(destination);
	};

	const drivePacing = new DrivePacing(PIT_RULES.inputCapacity);
	let walking = false;
	const sendCommandFrame = (tickMs: number): void => {
		const body = playerFields({ fields: client.predicted() ?? pit.me()?.fields ?? {} });
		riding = !!body.drive;
		if (waitsForRoom(body, pit.room(), client.pendingInputCount)) return sampler.keep();
		if (!riding) drivePacing.reset();
		if (riding && arms.active) arms.stow();
		const raw = sampler.sample(body.drive ? 'drive' : 'move');
		// Keep sampling until the release has brought the player to rest,
		// even if the last visible pedestrian has left the crossing.
		walking = !riding && !!(raw.x || raw.y || body.vx || body.vy);
		const sample = !riding && fights ? fights.sample(raw) : raw;
		const use = living?.sample();
		// Resolve the chord against the latest rendered seats. The slower
		// expedition HUD can still be showing a passenger's last frame.
		const travel = use && !body.drive && (use.interact || sample.interact)
			? { ...use, occupied: !!view.streetPose()[18] } : use;
		if (sample.fire && !sample.interact && !wheel.quiet) fireQueued = true;
		// Drivers send steering and pedal axes in chassis space. Rotating
		// the camera to check a cross street must leave the tyres alone.
		const move = body.drive ? sample : cameraRelative(sample, fights?.movement(body) ?? { x: view.forwardX(), y: view.forwardY() });
		let input: PitInput = {
			mx: toAxis(move.x),
			my: toAxis(move.y),
			buttons: pitButtons(sample, body, view.view() === 'first', field?.exploring() ?? params.get('explore') === '1', travel),
			yaw: view.aimYaw(),
			pitch: view.aimPitch(),
			shot: 0,
			delayMs: 0
		};
		const now = performance.now();
		const fitting = character.take(now);
		// Nobody may hurt a player who cannot see the place yet.
		const arrival = pit.arrival.snapshot();
		const characterOpen = character.open();
		if (characterOpen || (arrival?.status === 'pending' && arrival.kind !== 'handoff')) {
			chargeQueued = fireQueued = false;
			clickFrom = undefined;
			// Keep loading frames from queueing ahead of the first tap.
			// Fitting commands and physical steps always send.
			const server = client.predictor?.authoritative();
			const key = !airfield && !training && fitting === undefined && client.authority?.connection.canSendInput()
				? startupIdleKey(body, server && playerFields({ fields: server }), arrival, characterOpen)
				: undefined;
			pit.noteArrivalInput(commandFrames.dispatch(key, () => client.sendInput(fitting ?? exploreIdle), 0));
			return;
		}
		if (controls && flight) {
			if (!seated(body.motor)) mouse?.release();
			chargeQueued = fireQueued = false;
			pit.noteArrivalInput(client.sendInput(controls.command(sample, move, body.motor, flight.destination())));
			return;
		}
		const combat = !riding && fights?.command(input, body);
		if (combat) input = combat;
		if (combat && fights?.busy()) {
			chargeQueued = fireQueued = false;
			clickFrom = undefined;
			const key = client.authority?.connection.canSendInput() ? idleFightKey(body, combat, pit.room()) : undefined;
			const seq = commandFrames.dispatch(key, () => {
				const sent = client.sendInput(combat);
				fights.sent(combat, sent);
				return sent;
			}, 0);
			pit.noteArrivalInput(seq);
			return;
		}
		// Fittings, arena readiness and companion orders each own one input frame.
		const explore = !!field?.exploring();
		const exclusive = fitting ?? (arena.takeReady() ? readyFrame(explore) : companions.take(explore)) ?? build.take(fireQueued, explore);
		// What would strike builds.
		if (build.active()) chargeQueued = fireQueued = false;
		if (exclusive !== undefined) {
			chargeQueued = fireQueued = false;
			pit.noteArrivalInput(client.sendInput(exclusive));
			return;
		}
		if (!body.drive && (arms.active || arms.pending)) {
			chargeQueued = fireQueued = false;
			clickFrom = undefined;
			pit.noteArrivalInput(client.sendInput(arms.step(input, body)));
			return;
		}
		if (body.drive || sample.interact || travel?.interact || paused() || travel?.sowing || living?.browsing() || companions.open()) chargeQueued = fireQueued = false;
		const ready = now - lastFireAt >= (PIT_RULES.fireCooldown * 1000) / 30;
		if (fireQueued && held) chargeQueued ||= held;
		if (chargeQueued && chargeBlocked()) chargeQueued = fireQueued = false;
		if (chargeQueued && ready) {
			input = { ...input, buttons: chargeButtons(input.buttons, chargeQueued, view.view() === 'first') };
			lastFireAt = chargeFireTime(now, chargeQueued);
			wheel.spent();
		} else if (fireQueued && ready) {
			// AIM also determines eye vs hip origin for simultaneous shots.
			const shot = pit.aimShot(input.yaw, input.pitch, compensated, (input.buttons & BUTTON.aim) !== 0);
			if (shot !== undefined) {
				input = { ...input, ...shot.input, buttons: (input.buttons & ~SPRINT) | shot.input.buttons };
				lastFireAt = now;
				marker(shot.record);
			}
		}
		chargeQueued = fireQueued = false;
		const interval = riding ? drivePacing.interval(input, client.pendingInputCount, tickMs) : tickMs;
		if (interval === undefined) return;
		const key = !riding && settled(body, input) && client.authority?.connection.canSendInput() ? input.buttons : undefined;
		// Leave room for the opening street attack when both sides are
		// already standing still. Other activity keeps the normal pacing.
		const server = key !== undefined && !fireQueued && fights?.needsInput() && client.predictor?.active
			? client.predictor.authoritative() : undefined;
		const backlog = streetIdleBacklog(body, server && playerFields({ fields: server }), input, arrival);
		const seq = commandFrames.dispatch(key, () => client.sendInput(input, interval), backlog);
		if (seq !== undefined) pit.noteArrivalInput(seq);
	};

	function immediateInput() {
		if (arms.active || arms.pending || document.hidden ||
			!client.authority?.connection.canSendInput() || pit.arrival.snapshot()?.status !== 'playable') return;
		rendererAction(() => { commandFrames.tryImmediate(performance.now(), sendCommandFrame); });
	}
	sampler.onMove = () => {
		// A held key still needs command ticks if no idle tick was reserved.
		walking = true;
		immediateInput();
	};

	const crosshair = document.createElement('div');
	crosshair.className = 'pit-crosshair';
	crosshair.textContent = '+';
	document.body.append(crosshair);

	// The compositor may hold back animation callbacks during a slow
	// presentation. Keep the software adapter's input clock and cover
	// missed reads when walking or fighting on hardware too. Both paths
	// spend the same command budget, even when the display catches up.
	let inputWatch = 0, lastControlFrame = performance.now();
	const watchInput = () => {
		clearInterval(inputWatch);
		const software = softwareAdapter(activeDevice);
		if (!software && !fights) return;
		const pumpInput = () => {
			readFieldPad();
			commandFrames.update(performance.now(), sendCommandFrame);
		};
		inputWatch = window.setInterval(() => {
			if (remounting || document.hidden) return;
			if (!software && (performance.now() - lastControlFrame < commandFrames.intervalMs ||
				!document.hasFocus() || (!walking && !fights?.needsInput()))) return;
			rendererAction(pumpInput);
		}, commandFrames.intervalMs);
	};
	signal.addEventListener('abort', () => clearInterval(inputWatch), { once: true });
	watchInput();

	let last = performance.now();
	const rideTimings = new RideTimings();
	let adaptive = style.quality === 'auto' ? new QualitySamples() : undefined;
	let shadowTier = initialTier(style, softwareAdapter(activeDevice)) ?? 2;
	const completed = (at: number, elapsed: number) => {
		rideTimings.completed(at, elapsed);
		telemetry.completed(at, elapsed);
		adaptive?.complete(at, elapsed);
	};
	document.addEventListener('visibilitychange', () => {
		rideTimings.pause();
		adaptive?.reset();
		telemetry.reset();
	}, { signal });
	const shadowMode = params.get('shadows');
	const requested = params.get('denoise');
	const denoise = requested && ['on', 'raw', 'off'].includes(requested) ? denoiseOverride(requested) : undefined;
	let screenTier = shadowTier;
	let rayMode = 0;
	let detailShadows = shadowTier >= 2;
	const graphics = document.createElement('label');
	graphics.className = 'pit-graphics';
	graphics.textContent = 'Graphics quality';
	const quality = document.createElement('select');
	quality.name = 'quality';
	if (style.quality === 'legacy') {
		const legacy = new Option('Legacy', 'legacy');
		legacy.disabled = true;
		quality.add(legacy);
	}
	for (const level of qualityLevels) quality.add(new Option(level[0].toUpperCase() + level.slice(1), level));
	quality.value = style.quality;
	// Keep the world editor from reapplying daylight and weather or pinning
	// them in the URL when only a rendering preference changed.
	quality.oninput = event => event.stopPropagation();
	quality.onchange = event => {
		event.stopPropagation();
		const level = qualityLevels.find(value => value === quality.value);
		if (!level || remounting || stopped || quality.disabled || !view.setQuality) {
			quality.value = style.quality;
			return;
		}
		if (style.quality === 'legacy') {
			// This diagnostic mount has no photographic resources.
			const url = new URL(location.href);
			url.searchParams.set('quality', level);
			location.replace(url);
			return;
		}
		// Keep the capture's initial style immutable. setQuality records the
		// transition at the next submitted frame, just like automatic changes.
		const next = { ...style, quality: level };
		const tier = initialTier(next, softwareAdapter(activeDevice))!;
		const selectedView = view;
		const apply = () => {
			if (stopped || remounting || selectedView !== view) {
				quality.value = style.quality;
				return;
			}
			selectedView.setQuality!(tier);
			quality.value = level;
			style = next;
			adaptive = level === 'auto' ? new QualitySamples() : undefined;
			[shadowTier, screenTier] = selectedView.filmStats?.().slice(2, 4) ?? [tier, tier];
			detailShadows = shadowTier >= 2;
			if (sceneLinks) {
				const current = new URL(location.href);
				current.searchParams.set('quality', level);
				history.replaceState(history.state, '', current);
			}
		};
		rendererAction(() => {
			const pending = selectedView.prepareQuality?.(tier);
			if (pending) {
				quality.disabled = true;
				quality.setAttribute('aria-busy', 'true');
				void pending.then(() => {
					if (activeView === selectedView) rendererAction(apply);
					else quality.value = style.quality;
				}, error => {
					if (activeView === selectedView) recover(error);
					else quality.value = style.quality;
				}).finally(() => {
					quality.disabled = false;
					quality.removeAttribute('aria-busy');
				});
			} else apply();
		});
		quality.blur();
	};
	graphics.append(quality);
	if (field) field.addSetting(graphics);
	else hud.root.append(graphics);
	let nextReport = 0;
	const floating = params.get('perf') === '1';
	const meter = document.createElement('div');
	meter.className = floating ? 'pit-perf pit-perf-floating' : 'pit-perf';
	if (floating) document.body.append(meter);
	else hud.root.prepend(meter);
	signal.addEventListener('abort', () => meter.remove(), { once: true });
	const report = () => ({
		...telemetry.snapshot(performance.now()),
		shadows: habitats ? (detailShadows ? 'full' : 'wide') : undefined,
		width: canvas.width, height: canvas.height
	});
	let pacing = new FramePacing();
	let pixels = 0;
	let prepared: PitView | undefined;
	let lastStats = -Infinity;
	const drawn: Drawn[] = [];
	let speaker: string | undefined;
	const lines = new Map<string, string>();
	const audible: Drawn[] = [];
	// `?wildlife=0` leaves the animals out. `?wildlife=horse,cow` shows those species everywhere.
	const animals = params.get('wildlife') ?? '';
	const fauna = habitats && animals !== '0' ? wildlife(new URL('/mobpit-renderer/fauna/', location.origin).href, animals ? { only: animals.split(',') } : {}) : undefined;
	const seen = new Set<string>();
	const names = new Map<string, string>();
	const hits: { row: Drawn; drop: number }[] = [];
	let firstPlayer: number | undefined;
	let previewActive = false;
	const drawFrame = (frameTime: number): void => {
		const started = performance.now();
		const now = softwareAdapter(activeDevice) ? started : frameTime;
		lastControlFrame = started;
		readFieldPad();
		if (remounting) return;
		if (!document.hidden) rideTimings.begin(started, client.predictor?.lastAck);
		// The fitting room has its own canvas and GPU queue. A cold terrain
		// frame on a software adapter can block the first preview for a minute.
		character.draw(now);
		const software = softwareAdapter(activeDevice);
		if (software && firstPlayer === undefined && pit.me()) firstPlayer = now;
		// A sky-only frame before Welcome can occupy a software adapter for
		// longer than the whole admission. Input and character selection keep
		// running below. Once the player arrives, bound the wait for a profile.
		const joining = pit.arrival.snapshot();
		const steers = joining?.status !== 'pending' || joining.kind === 'handoff' || joining.readyAt.controls !== undefined;
		const incomplete = software && (firstPlayer === undefined ||
			((character.awaitingProfile() || !steers) && now - firstPlayer < 30_000));
		// The studio timer may still be driving this tick. Yield back to
		// the browser to present the save before submitting the landscape.
		const studio = software && character.usingAdapter();
		const closingPreview = previewActive && !studio;
		previewActive = studio;
		commandFrames.update(performance.now(), sendCommandFrame);
		const covered = character.open() && joining?.status === 'playable';
		// The loading page hides the world. Once the player has appeared,
		// keep streaming the scene at a lower rate while materials compile.
		// Draw immediately when ready. Controls above still run every tick.
		const loading = joining?.kind === 'initial' && joining.status === 'pending';
		const compiling = loading && joining.readyAt.player !== undefined && !complete(activeDevice);
		const playing = !document.hidden && !loading && !covered && !studio && !closingPreview;
		if (!playing) {
			telemetry.reset();
			adaptive?.reset();
		}
		const hold = waitingForAvatars || incomplete || studio || closingPreview || (covered && now - last < 100) ||
			(compiling && now - last < 64);
		if (hold || !pacing.canRender(activeDevice)) {
			if (playing && !hold) { telemetry.defer(); adaptive?.defer(); }
			const owner = pit.me();
			if (owner) companions.show(playerFields(owner), view.view() === 'first', pit.training());
			return;
		}
		if ((habitats || airfield || software) && pixels !== pacing.pixels) {
			pixels = pacing.pixels;
			view.setFramePixels(pixels);
		}
		const change = playing ? adaptive?.apply(view, inspector?.gpu) : undefined;
		if (change) {
			shadowTier = change[2];
			screenTier = change[3];
			inspector?.recording?.budgets(change);
		}
		if (habitats) {
			const mode = liveDenoising(denoise, screenTier, software, pacing.constrained);
			if (rayMode !== mode) {
				rayMode = mode;
				view.setDenoising(mode);
			}
			const allow = shadowMode === 'full' || (shadowMode !== 'wide' && shadowTier >= 2 &&
				!software && (style.quality !== 'auto' && style.quality !== 'legacy' || !pacing.constrained));
			if (change || allow !== detailShadows) {
				detailShadows = allow;
				view.setDetailShadows(allow);
			}
		}
		arms.perf.begin(performance.now());
		const elapsedMs = Math.max(0, now - last);
		const dt = Math.min(elapsedMs, 50) / 1000;
		last = now;
		arms.pad(dt);
		const stick = rightStick();
		if (!arms.active && !wheel.open && !character.open() && !fights?.cycling() && (stick.x !== 0 || stick.y !== 0)) {
			if (view.view() === 'first') {
				view.look((stick.x * STICK_YAW * dt) / LOOK_PX.first, (-stick.y * STICK_PITCH * dt) / LOOK_PX.first);
			} else {
				view.look((stick.x * STICK_YAW * dt) / LOOK_PX.orbit, (-stick.y * STICK_PITCH * dt) / LOOK_PX.orbit);
			}
		}
		const here = pit.room();
		if (!airfield && here === AIRFIELD_ZONE) return enterAirfield();
		const hello = pit.hello();
		// Establish the first camera origin at the actual destination. Rebasing
		// from a speculative (0, 0) would start a distant spawn outside the view.
		const at = here === undefined ? undefined : parseRoom(here);
		const seed = hello?.seed ?? PIT_WORLD.defaultSeed;
		if (at !== undefined) {
			terrain?.supply(view, seed, at[0], at[1]);
			view.setFocus(seed, at[0], at[1]);
			if (pit.pures.loaded() && (here !== lastRoom || seed !== lastSeed || roomLayout === undefined)) {
				roomLayout = pit.pures.pitRoom({ seed, x: at[0], y: at[1] });
				lastRoom = here;
				lastSeed = seed;
				hud.row(
					'Room',
					`${here ?? DEFAULT_ZONE} · ${PIT_WORLD.biomes[roomLayout.biome] ?? '?'} · ${PATTERNS[roomLayout.pattern] ?? '?'} · danger ${roomLayout.danger} · ${roomLayout.mobs.length} mobs${roomLayout.boss ? ' · BOSS ROOM' : ''}`
				);
			}
		}
		const live = pit.world()?.weather ?? 0;
		const weather = field?.weather(live, view, living?.read()) ?? live;
		const rear = !!controls?.rear() && seated(Number((client.predicted() ?? pit.me()?.fields)?.motor));
		if (flight) view.setFlightView(flight.dusk, rear, flight.blur);
		else view.setWeather(weather);
		if (!habitats && !flight) {
			const sky = roomSkyAt(weather === 7 ? 1 : weather >= 4 ? 2 : weather, roomLayout?.bossDistance ?? 6);
			const hex = Number.parseInt(sky.clear.slice(1), 16);
			const color = [16, 8, 0].reduce((value, shift) => value | (Math.round(((hex >> shift) & 255) * (1 - 0.25 * sky.near)) << shift), 0);
			const tint = Number.parseInt((BIOME_LIGHT[roomLayout?.biome ?? 0] ?? '#ffffff').slice(1), 16);
			view.setSky(color, tint, sky.clearM, sky.fadeM, sky.light, weather === 0 && Math.random() < 0.004 ? 1.8 : 1, dt * 1000);
		}
		view.setTint(pit.content().pack.tint);
		const loopStart = performance.now();
		const rendered = withoutHomeCopies(client.render());
		ground.draw(view, seed, here, rendered, zoneFor, ([rx, ry, x, y, z, size], level) =>
			arms.burst([rx * ROOM_SIZE + x, ry * ROOM_SIZE + y, z], level, size));
		const authority = client.authority;
		if (airfield) reports = stands(rendered, hello && `${here}:${hello.entity}`);
		drawn.length = 0;
		audible.length = 0;
		seen.clear();
		names.clear();
		hits.length = 0;
		let me: Drawn | undefined;
		let culled = 0;
		let predicting = false;
		const equipment = new Map<string, Map<number, ReturnType<typeof handsFields>>>();
		const cabins = new Map<string, Map<number, { pulling: number; locals: number }>>();
		const waves = new Map<string, { depth: number; wave: number }>();
		const paired = new Set<string>();
		const otherStreets = new Map<string, FightFields[]>();
		for (const entity of rendered) {
			if (entity.stale) continue;
			if (entity.predicted) predicting = true;
			if (isHands(entity)) {
				const hands = handsFields(entity);
				let zone = equipment.get(entity.zoneId);
				if (!zone) equipment.set(entity.zoneId, zone = new Map());
				zone.set(hands.owner, hands);
				continue;
			}
			if (isFight(entity)) {
				const fight = fightFields(entity);
				if (fight.action) paired.add(entity.zoneId + ':' + fight.owner);
				if (entity.zoneId !== here) {
					const people = otherStreets.get(entity.zoneId) ?? [];
					people.push(fight);
					otherStreets.set(entity.zoneId, people);
				}
				continue;
			}
			if (!isPit(entity)) continue;
			const run = pitFields(entity);
			if (run.cabins?.length) {
				const seats = new Map<number, { pulling: number; locals: number }>();
				const data = new DataView(run.cabins.buffer, run.cabins.byteOffset, run.cabins.byteLength);
				for (let i = 0; i + 7 <= data.byteLength; i += 7) {
					seats.set(data.getUint32(i, true), { pulling: data.getUint16(i + 4, true), locals: data.getUint8(i + 6) });
				}
				cabins.set(entity.zoneId, seats);
			}
			if (run.run) waves.set(entity.zoneId, { depth: run.depth, wave: run.wave });
		}
		for (const entity of rendered) {
			const mine =
				entity.predicted ||
				(!predicting && authority !== undefined && hello !== undefined && entity.zoneId === authority.zoneId && entity.id === hello.entity);
			const row = drawnOf(entity, mine, waves.get(entity.zoneId));
			if (row === undefined) continue;
			if (training && !mine && row.kind === 'player') {
				const fighter = arms.peer(entity.id);
				if (fighter.hidden) continue;
				row.tie = fighter.tie;
				if (fighter.health !== undefined) {
					row.hp = fighter.health;
					row.dead = fighter.health <= 0;
				}
			}
			seen.add(row.k);
			fallen.delete(row.k);
			if (isPlayer(entity)) {
				const player = playerFields(entity);
				const hands = equipment.get(entity.zoneId)?.get(entity.id);
				if (hands && !player.drive && !player.dead) {
					Object.assign(row, weaponState(hands.weapon));
				}
				const cabin = cabins.get(entity.zoneId)?.get(entity.id);
				if (cabin) {
					row.pulling = cabin.pulling;
					row.locals = cabin.locals;
				}
				if (mine && predicting && player.drive && drivePacing.stretched) row.stretched = true;
				if (mine) {
					companions.show(player, view.view() === 'first', pit.training());
					field?.companion(petKind(player.pet), player.petStatus);
				}
				names.set(row.k, row.tie === 'mate' ? `◆ ${player.name} · ${row.hp} HP` : `${player.name} · L${player.level}${mine ? ' (you)' : ''}`);
			}
			const previous = health.get(row.k);
			if (previous !== undefined && previous.hp > row.hp) hits.push({ row, drop: previous.hp - row.hp });
			if (previous === undefined && row.kind === 'mob') {
				for (const [key, held] of crossing) {
					const other = held.row;
					if (
						other.tier !== row.tier ||
						Math.hypot((other.rx - row.rx) * ROOM_SIZE + other.x - row.x, (other.ry - row.ry) * ROOM_SIZE + other.y - row.y) > 3
					)
						continue;
					crossing.delete(key);
					slides.set(row.k, { from: other, born: now });
					break;
				}
			}
			const slide = slides.get(row.k);
			if (slide !== undefined) {
				const k = Math.min(1, (now - slide.born) / 150);
				if (k >= 1) slides.delete(row.k);
				else {
					const t = easeOutCubic(k);
					row.x += ((slide.from.rx - row.rx) * ROOM_SIZE + slide.from.x - row.x) * (1 - t);
					row.y += ((slide.from.ry - row.ry) * ROOM_SIZE + slide.from.y - row.y) * (1 - t);
					row.z += (slide.from.z - row.z) * (1 - t);
				}
			}
			const displayed = previous !== undefined && now < previous.stopUntil ? { ...previous.row, hp: row.hp, held: true } : row;
			health.set(row.k, { hp: row.hp, stopUntil: previous?.stopUntil ?? 0, row: displayed });
			if (mine && row.kind === 'player') {
				// The ring belongs to the network demo, not on the grass of a world.
				displayed.interest = habitats ? 0 : hello?.viewRadius ?? 0;
				me = displayed;
				if (me.defense === 4 && previous && previous.row.defense !== 4 && !reduceMotion.matches) trauma.add(0.24);
			}
			// Footsteps, grenade anchors and assist need the replicated bodies
			// even when a player turns the camera away.
			audible.push(displayed);
			if (!airfield && cullOn && !mine && !paired.has(row.k) && !needsActor(view, displayed)) {
				culled += 1;
				continue;
			}
			if (!mine && arms.hiddenBySmoke(displayed)) continue;
			drawn.push(displayed);
		}
		const stop = (row: Drawn, duration: number) => {
			const state = health.get(row.k);
			if (state !== undefined) {
				state.stopUntil = Math.max(state.stopUntil, now + duration);
				state.row.held = true;
			}
		};
		const distance = (a: Drawn, b: Drawn) => Math.hypot((a.rx - b.rx) * ROOM_SIZE + a.x - b.x, (a.ry - b.ry) * ROOM_SIZE + a.y - b.y);
		for (const hit of hits) {
			const size = Math.min(1, hit.drop / 25);
			const beat = hit.row.dead ? 80 : 20 + 10 * size;
			stop(hit.row, beat);
			if (hit.row.mine) {
				trauma.add(0.3 + 0.3 * size);
				let nearest: Drawn | undefined;
				let best = 5;
				for (const row of drawn) {
					if (row.kind !== 'mob') continue;
					const d = distance(row, hit.row);
					if (d < best) {
						best = d;
						nearest = row;
					}
				}
				if (nearest !== undefined) stop(nearest, beat);
			} else if (
				me !== undefined &&
				me.swing &&
				hit.row.kind === 'mob' &&
				distance(me, hit.row) < PIT_RULES.attackRange + PIT_WORLD.playerRadius + 1
			) {
				trauma.add(0.3);
				stop(me, beat);
			}
		}
		for (const [key, previous] of health) {
			if (seen.has(key)) continue;
			const row = previous.row;
			if (row.kind === 'mob' && !killed.has(key) && Math.max(Math.abs(row.x), Math.abs(row.y)) > ROOM_SIZE / 2 - 3)
				crossing.set(key, { row, until: now + 500 });
			if (killed.has(key))
				fallen.set(key, { row: { ...row, dead: true, hp: 0, state: 0, tele: 0, held: false }, until: now + 1600 });
			health.delete(key);
		}
		for (const [key, value] of fallen) {
			if (now >= value.until) fallen.delete(key);
			else drawn.push(value.row);
		}
		for (const [key, value] of crossing) {
			if (now >= value.until) crossing.delete(key);
			else drawn.push(value.row);
		}
		for (const [key, time] of killed) if (now - time > 2000) killed.delete(key);
		const mode = view.view();
		const first = mode === 'first';
		if (training && first) {
			// Everyone arrives at the same firing mark. Keep another visitor's
			// body and gun out of the camera until the two bodies separate.
			// Only fighters need to see their own teammates and opponents
			// in melee. A spectator can keep playing while the roster fills.
			for (let i = drawn.length - 1; i >= 0; i--) {
				const other = drawn[i];
				if (other.kind !== 'player' || other.mine || other.tie === 'foe' || other.tie === 'mate') continue;
				const overlaps = !me || Math.hypot(distance(me, other), me.z - other.z) < 2 * PIT_WORLD.playerRadius;
				if (overlaps || !visitorsReady(now)) drawn.splice(i, 1);
			}
		}
		// Only bystanders can stream in. Wait for the whole roster before
		// a match, and for the local character before switching to orbit.
		if (!avatarsInstalled && drawn.some(row => row.kind === 'player' && (!row.mine || !first))) {
			void installPlayers();
			return;
		}
		const authoritative = client.predictor?.authoritative();
		let ghostGap: number | undefined;
		if (authoritative !== undefined && authority !== undefined) {
			const g = playerFields({ fields: authoritative });
			// A predicted step onto the pavement can lead the parking patch by
			// several seconds. Keep the stopped chassis while the server still
			// has this player at the wheel.
			if (me) me.pending_exit = !me.drive && g.drive ? g.drive & 255 : undefined;
			const [rx, ry] = parseRoom(authority.zoneId) ?? [0, 0];
			if (me !== undefined) ghostGap = Math.hypot((rx - me.rx) * ROOM_SIZE + g.x - me.x, (ry - me.ry) * ROOM_SIZE + g.y - me.y);
			if (ghostOn && (me === undefined || Math.hypot(ghostGap ?? 0, g.z - me.z) > (first ? 0.8 : 0.02)))
				drawn.push({
					k: 'server-ghost',
					kind: 'ghost',
					rx,
					ry,
					x: g.x,
					y: g.y,
					z: g.z,
					face: g.face,
					tier: 0,
					mine: false,
					dead: g.dead,
					hp: g.hp
				});
		}
		if (me !== undefined && initialYaw) {
			const yaw = initialYaw(me.x, me.y);
			if (closeOrbit || !habitats) view.setCamera(yaw, closeOrbit ? 1.32 : 1.13, closeOrbit ? 3.25 : 10.8);
			else view.setCameraBearing(yaw);
			initialYaw = undefined;
		}
		if (me && shoulderArrival) {
			const original = shoulderArrival;
			shoulderArrival = undefined;
			if (joining?.kind === 'initial' && joining.status === 'pending' && !first &&
				!companions.focused() && view.cameraPreset() === 'exploration') {
				const yaw = arrivalShoulderBearing(me, original, view.captureCamera());
				if (yaw !== undefined) view.setCameraBearing(yaw);
			}
		}
		if (me && companions.focused() && !first) {
			me.pet_focus = true;
			if (!priorOrbit) {
				priorOrbit = view.captureCamera();
				// Look along the shoulder so that both wings clear the owner's head.
				const bird = me.pet === 1 || me.pet === 2;
				view.setCamera(me.face - (bird ? 0.33 : 0.9), me.pet === 4 ? 1.24 : 1.385, habitats ? 3.05 : 6.5);
			}
		} else {
			if (me) me.pet_focus = undefined;
			if (priorOrbit) {
				if (first) {
					const look = view.captureCamera();
					priorOrbit[6] = look[6];
					priorOrbit[7] = look[7];
				}
				view.restoreCamera(priorOrbit);
			}
			priorOrbit = undefined;
		}
		// The player can take the camera back at any time. Once they
		// do, wait for a new greeting before moving the view again.
		if (!me || !greeting(me.pet_status ?? 0)) {
			greetingOrbit = undefined;
		} else if (first || me.pet_focus || reduceMotion.matches) {
			greetingOrbit = null;
		} else if (greetingOrbit === undefined) {
			greetingOrbit = Array.from(view.cameraState());
		}
		if (me) me.pet_view = greetingOrbit ?? undefined;
		if (fights) me = fights.update(drawn, me, otherStreets, now, dt);
		if (me) terrain?.forecast(me, ROOM_SIZE);
		// The exponential follow uses the same elapsed time as the player.
		// Capping it like a physics step leaves the camera behind after a hitch.
		if (me !== undefined) view.setFollow(me.rx * ROOM_SIZE + me.x,
			me.z + (airfield && first ? 1.62 : 1.2), me.ry * ROOM_SIZE + me.y, elapsedMs);
		trauma.add(view.struck());
		const shake = trauma.update(dt);
		if (reduceMotion.matches) view.shake(0, 0, 0);
		else view.shake(shake.x, shake.y, shake.roll);
		const loopTime = performance.now() - loopStart;
		const renderStart = performance.now();
		// Movement follows the network clock even when a frame takes over 50 ms.
		// Water contacts need the actual interval between these actor samples.
		const warden = arms.updatePractice(now, dt, me);
		if (warden && !arms.hiddenBySmoke(warden)) {
			audible.push(warden);
			drawn.push(warden);
		}
		if (flight && me) me.destination = flight.destination();
		// Recording the cue alongside the pose also tracks moving speakers
		// through a floating-origin rebase and device recovery.
		if (speaker) {
			// Keep the transient cue out of hit-stop and room-crossing snapshots.
			const index = drawn.findIndex(row => row.k === speaker);
			if (index >= 0) drawn[index] = { ...drawn[index], speaking: true };
		}
		const statsEntity = rendered.find((e) => isPit(e) && e.zoneId === here);
		const stats = statsEntity === undefined ? undefined : pitFields(statsEntity);
		for (const [index, row] of lines.size ? drawn.entries() : []) {
			const say = lines.get(row.k);
			if (say) drawn[index] = { ...row, say };
		}
		lines.clear();
		view.sync(JSON.stringify(drawn), elapsedMs);
		if (fauna) {
			// Animals notice the players and mobs of their own room, also behind the camera.
			const local = (row: Drawn) => ({ id: row.k, x: (row.rx - at![0]) * ROOM_SIZE + row.x, y: (row.ry - at![1]) * ROOM_SIZE + row.y });
			const room = at && roomLayout && lastRoom === here
				? { seed, x: at[0], y: at[1], size: ROOM_SIZE, biome: roomLayout.biome, city: roomLayout.city.length > 0, obstacles: roomLayout.obstacles }
				: undefined;
			fauna.frame(
				view, room, { hour: view.solarHour(), year: field?.season() ?? living?.read()?.year ?? 0.25, weather: weatherPhases[weather] ?? '' }, dt,
				room && me ? local(me) : undefined,
				room ? audible.filter((row) => (row.kind === 'player' || row.kind === 'mob') && row.rx === at![0] && row.ry === at![1]).map(local) : []
			);
		}
		const slow = airfield ? 0 : arms.frame(now, dt, me, audible, elapsedMs / 1000);
		// Both poses and the listener bearing now belong to this frame.
		if (me) fights?.playSounds(arms.placed);
		living?.refresh(view, rendered, me, now, sampler.usingPad);
		stones.refresh(view, rendered, now, here, seed);
		build.refresh(view);
		arena.update(stats, me?.dead ?? false);
		// The arena in the world: its rune, the announced wave's portals and
		// what its waves left on the floor.
		const glow = reduceMotion.matches ? 0.8 : 0.6 + 0.3 * Math.sin(now / 150);
		const up: Vec3 = [0, 0, 1];
		if (here !== undefined && at !== undefined && stats?.run && roomLayout !== undefined && lastRoom === here && pit.pures.loaded()) {
			const phase = RUN_PHASES[stats.run];
			const on = (x: number, y: number, lift: number): Vec3 => worldPoint(here, [x, y, floorAt(here, seed, at, x, y) + lift]);
			const open = phase !== 'telegraph' && phase !== 'active';
			mark('arena-rune', [on(ARENA.runeX, ARENA.runeY, 0.05)], open ? 0x7fe7ff : 0x3d5a66, ARENA.runeRadius, open ? glow : 0.35, up);
			if (phase === 'telegraph')
				for (const [i, slot] of roomLayout.mobs.entries()) {
					if (!((stats.spawns >>> i) & 1)) continue;
					mark(`arena-portal-${i}`, [on(slot.x, slot.y, 0.05)], 0xff7a3d, 1.1, glow, up);
					mark(`arena-rise-${i}`, [on(slot.x, slot.y, 0.05), on(slot.x, slot.y, 3.4)], 0xffb070, 0.07, glow);
				}
		}
		const floorLoot: { key: string; point: Vec3; item: number; rarity: number }[] = [];
		for (const entity of rendered) {
			if (!isLoot(entity) || entity.stale) continue;
			const loot = lootFields(entity);
			const color = rarity(loot.rarity).color;
			const point = worldPoint(entity.zoneId, [loot.x, loot.y, loot.z + 0.06]);
			const seenAt = lootSeen.get(entity.key) ?? now;
			lootSeen.set(entity.key, seenAt);
			mark(`loot-disc:${entity.key}`, [point], color, 0.55, loot.landed ? 0.75 : 0.35, up);
			if (loot.landed) {
				mark(`loot-beam:${entity.key}`, [point, [point[0], point[1], point[2] + 7]], color, 0.09, glow);
				floorLoot.push({ key: entity.key, point, item: loot.item, rarity: loot.rarity });
			} else {
				// It pops out in a short arc before it can be taken.
				const t = Math.min(1, (now - seenAt) / 500);
				mark(`loot-pop:${entity.key}`, [[point[0], point[1], point[2] + 0.3 + 1.5 * Math.sin(Math.PI * t)]], color, 0.16, 1);
			}
		}
		for (const key of lootSeen.keys()) if (!effects.has(`loot-disc:${key}`)) lootSeen.delete(key);
		if (effects.size) {
			// Send the final empty array when the last effect expires.
			for (const [key, value] of effects) {
				if (value.look?.burst && !document.hidden && !reduceMotion.matches) {
					const held = value.held ?? 0;
					const pause = burstHold(elapsedMs, now - value.born, held);
					value.born += pause;
					value.until += pause;
					value.held = held + pause;
				}
				// Let the round-winning impact linger locally. Keep canisters
				// and smoke on the same clock as their gameplay effects.
				if (slow > 0 && (value.points.length > 1 || value.look?.kind === 'fragments' || value.look?.kind === 'mark')) {
					value.born += slow;
					value.until += slow;
				}
				// Grenades and smoke get fresh positions every frame. Drop
				// the old sample as soon as the track ends, even if its safety
				// timeout would leave a shell visible inside the fireball.
				const sampled = ['canister', 'cloud', 'rocket', 'trail'].includes(value.look?.kind ?? '');
				if (now >= value.until || (sampled && value.born < renderStart)) effects.delete(key);
			}
			view.effects(
				JSON.stringify(
					Array.from(effects, ([id, value]) => ({
						id,
						...value,
						look: value.look && {
							...value.look,
							// Fragment speeds and lifetimes in the impact table use seconds.
							age: value.look.age ?? Math.max(0, now - value.born) /
								(value.look.kind === 'fragments' ? 1000 : value.until - value.born)
						},
						opacity: value.opacity ?? (value.points.length > 1 && !value.look ? Math.max(0.01, (value.until - now) / (value.until - value.born)) : 1)
					}))
				)
			);
		}
		const arrival = pit.arrival.snapshot();
		if (inspector?.recording) {
			inspector.recording.content(pit.content().version);
			inspector.recording.submit(dt * 1000, () => view.render(dt * 1000));
		} else view.render(dt * 1000);
		const submitted = performance.now();
		arms.perf.armed = arms.active;
		if (arms.active && view.firearmFlash()) arms.perf.drawn();
		arms.perf.end(submitted);
		if (!document.hidden) {
			rideTimings.drawn(!!me?.drive, submitted);
			if (me?.drive) rideTimings.position(
				me.rx * ROOM_SIZE + me.x, me.ry * ROOM_SIZE + me.y, me.vx ?? 0, me.vy ?? 0
			);
		}
		if (playing) telemetry.submit(submitted, submitted - started, client.pendingInputCount,
			client.waitingInputs, client.authority?.connection.clock);
		if (adaptive && playing && activeDevice && complete(activeDevice)) {
			adaptive.submit(submitted, submitted - started);
		}
		const queued = pacing.submitted(submitted, completed, !loading && !covered);
		if ((debug || floating) && playing && submitted >= nextReport) {
			nextReport = submitted + 1000;
			meter.textContent = performanceText(report());
		}
		if (arrival?.status === 'pending') {
			const picture = {
				attempt: arrival.id,
				sceneReady: (arrival.kind === 'handoff' || complete(activeDevice)) && lastRoom === here && lastSeed === seed && roomLayout !== undefined && view.triangles() > 0 && view.built(),
				// First person uses this body as the camera. In orbit, require
				// its chest to project through the camera that just rendered.
				playerRendered: me !== undefined && me.k === `${here}:${hello?.entity}` &&
					(first || view.project(me.rx * ROOM_SIZE + me.x, me.z + 1.2, me.ry * ROOM_SIZE + me.y).length === 2)
			};
			// A cold software driver can spend seconds compiling only after
			// submit. Keep sampling input, but report play when the picture
			// finishes. A handoff already has a live scene and its own clock.
			if (software && queued && arrival.kind !== 'handoff' && picture.sceneReady && picture.playerRendered) {
				const device = activeDevice;
				void queued.then(() => {
					if (stopped || remounting || device !== activeDevice) return;
					pit.reportArrivalFrame(picture);
					// The first completed frame can be the last animation
					// callback for seconds on a software compositor.
					const shown = pit.arrival.snapshot();
					if (!waitingForAvatars && shown?.id === picture.attempt && shown.status === 'playable') cover.show();
				}, () => { /* device recovery owns a rejected submission */ });
			} else pit.reportArrivalFrame(picture);
		} else if (arrival?.status === 'playable') {
			cover.show();
			if (prepared !== view && !software && complete(activeDevice)) {
				prepared = view;
				view.prepareMore();
			}
		}
		const renderTime = performance.now() - renderStart;
		if (flight && controls) {
			const state = client.predicted() ?? pit.me()?.fields;
			if (!paused()) hud.frame({ entities: rendered.length });
			flight.visible(!paused());
			flight.sound(view);
			if (state && at && me) {
				packMotion(motion, state);
				const info = glue.flightInstruments(flightState(motion, state), reports, seed);
				flight.update(instrumentState(state, info), controls.pad(), controls.cruise(), first && !rear, view.forwardX(), view.forwardY(),
					(x, y, up) => view.project(at[0] * ROOM_SIZE + x, up, at[1] * ROOM_SIZE + y));
			}
			hud.root.hidden = !debug;
			if (debug) {
				hud.row('Renderer', view.info());
				hud.row('Corrections', `${corrections} (last ${lastCorrection.toFixed(3)} m)`);
				hud.row('First playable frame', pit.arrivalStatus());
			}
			return;
		}
		activeLabels.clear();
		for (const row of drawn) {
			if (row.fight || row.kind !== 'player' || row.tie === 'foe' || (row.mine && first) || arms.hiddenBySmoke(row)) continue;
			label(row.k, row.rx * ROOM_SIZE + row.x, row.ry * ROOM_SIZE + row.y, row.z + 2.3, names.get(row.k) ?? '', row.mine ? 'me' : '');
		}
		if (at !== undefined)
			for (const [dx, dy] of [
				[1, 0],
				[-1, 0],
				[0, 1],
				[0, -1]
			] as const) {
				label(
					`door-${dx}-${dy}`,
					at[0] * ROOM_SIZE + dx * PIT_WORLD.half,
					at[1] * ROOM_SIZE + dy * PIT_WORLD.half,
					0.7,
					`→ ${roomZone(at[0] + dx, at[1] + dy)}`,
					'door'
				);
			}
		for (const loot of floorLoot)
			label(`loot:${loot.key}`, loot.point[0], loot.point[1], loot.point[2] + 1.5, itemName(loot.item), `loot r${loot.rarity}`);
		if (said && now < said.until) label('verdict', said.at[0], said.at[1], said.at[2], said.hit ? '×' : '○', said.hit ? 'verdict hit' : 'verdict');
		for (const [key, p] of popups) {
			if (now >= p.until) {
				popups.delete(key);
				continue;
			}
			const [rx, ry] = parseRoom(p.zone) ?? [0, 0];
			label(
				`popup:${key}`,
				rx * ROOM_SIZE + p.x,
				ry * ROOM_SIZE + p.y,
				1.8 + 0.5 * easeOutCubic(Math.min(1, (now - p.born) / 300)),
				p.text,
				p.cls
			);
		}
		for (const [key, el] of labelNodes)
			if (!activeLabels.has(key)) {
				el.remove();
				labelNodes.delete(key);
			}
		crosshair.style.display = first && !arms.active ? '' : 'none';
		if (!character.open()) hud.frame({ entities: rendered.length, padBlocked: fights?.busy() });
		panels.update(now, rendered, me, first);
		showCombat(me, !!read(me?.gear ?? catalog.everyday, sword));
		field?.flight(!!read(me?.gear ?? catalog.everyday, baseLayer));
		hud.row('HP', me === undefined ? '—' : me.dead ? 'dead' : String(me.hp));
		hud.row('View', mode);

		// The debug readout follows the HUD's sample cadence. Keep input,
		// map, combat feedback and first-playable reporting at frame rate.
		if ((habitats && !debug) || now - lastStats < 250) return;
		lastStats = now;
		hud.row('You', host ? host.name : api.last === undefined ? '—' : `${api.last.name} · ${api.last.principal}`);
		hud.row('Facts pending (zone)', String(stats?.pending ?? 0));
		hud.row('Facts saved (zone)', String(stats?.committed ?? 0));
		hud.row('My unsaved kills', String(pit.unsaved.size));
		hud.row('Kills in this room', String(stats?.kills ?? 0));
		hud.row('Room tick interval', `${(stats?.tickMs ?? 0).toFixed(1)} ms avg · ${(stats?.tickMaxMs ?? 0).toFixed(1)} max`);
		hud.row('Prediction', client.predictionEnabled ? 'on (pit_step in the renderer wasm)' : 'off (raw round trip)');
		hud.row('Pending inputs', String(client.pendingInputCount));
		hud.row('Ack seq', String(client.predictor?.lastAck ?? 0));
		hud.row('Corrections', `${corrections} (last ${lastCorrection.toFixed(3)} m)`);
		hud.row('Entities drawn / off screen', `${drawn.length} / ${culled}`);
		hud.row('LOD near / mid / far', `${Array.from(view.lodCounts()).join(' / ')}${lodOn ? '' : ' (off: all full)'}`);
		hud.row('Triangle budget', String(view.triangles()));
		if (habitats) {
			const [plants, triangles] = view.foregroundStats();
			hud.row('Close foliage', `${plants} plants · ${triangles} triangles`);
			if (debug && typeof view.grassStats === 'function') {
				const [near, mid, far, horizon, triangles, calls, clipped, tiles] = view.grassStats();
				hud.row('Grass near / mid / far / horizon', [near, mid, far, horizon].join(' / '));
				hud.row('Grass geometry', `${triangles} candidate triangles · ${calls} draws · ${tiles} tiles · ${clipped} clipped`);
			}
		}
		if (debug) {
			const ride = rideTimings.stats();
			if (ride.frames) {
				hud.row('Ride maxima (ms)', `frame ${ride.frame.toFixed(0)} · draw ${ride.draw.toFixed(0)} · CPU ${ride.cpu.toFixed(0)} · queue ${ride.queue.toFixed(0)} · ack ${ride.reply.toFixed(0)} · hold ${ride.hold.toFixed(0)}`);
			}
			const { inFlight, latency, skipped } = pacing.stats();
			hud.row('GPU queue', `${canvas.width}×${canvas.height} · ${inFlight} in flight · ${latency.toFixed(1)} ms · ${skipped} deferred`);
		}
		hud.row('Frame CPU', `entities ${loopTime.toFixed(2)} ms · render ${renderTime.toFixed(2)} ms`);
		hud.row('Ghost gap', ghostGap === undefined ? '—' : `${ghostGap.toFixed(2)} m`);
		const neighbours = [...pit.neighbours().values()];
		hud.row(
			'Next door',
			`${neighbours.filter((s) => s === 'watching').length} rooms watched · ${neighbours.filter((s) => s === 'asleep').length} asleep (not woken)`
		);
		const awake = [...pit.near()];
		hud.row(
			'Wake rooms in reach (N)',
			pit.wakeRooms()
				? awake.length === 0
					? 'on · no doorway in reach'
					: `on · keeping ${awake.join(', ')} awake`
				: 'off (every neighbour a passive watcher)'
		);
		const ranged = pit.rangedStats;
		hud.row(
			'Ranged',
			`${ranged.shots} shots · ${ranged.confirmedHits} hits confirmed · ${ranged.agreed}/${ranged.resolved} as seen · last rewind ${ranged.lastAgeMs.toFixed(0)} ms${compensated ? '' : ' (compensation OFF)'}`
		);
		hud.row(
			'Interest',
			hello === undefined ? '—' : `${hello.viewRadius} m ring · ${rendered.filter((e) => isMob(e) && !e.stale).length} mobs replicated`
		);
		hud.row('First playable frame', pit.arrivalStatus());
		hud.row('Renderer', view.info());
	};
	// Chromium may withhold animation callbacks while presenting a slow
	// software frame on either canvas. A save still needs input frames
	// even while the first portrait is waiting for the GPU.
	let inputTimer = 0;
	signal.addEventListener('abort', () => clearTimeout(inputTimer), { once: true });
	const frame = (now: number): void => {
		rendererAction(() => {
			const profiler = inspector?.gpu;
			if (profiler) profiler.capture(() => drawFrame(now), () => complete(activeDevice));
			else drawFrame(now);
		});
		if (stopped) return;
		const studio = character.usingAdapter() && softwareAdapter(activeDevice);
		if (!remounting && !document.hidden && (pacing.softwareBusy || studio)) {
			inputTimer = window.setTimeout(() => frame(performance.now()), commandFrames.intervalMs);
		} else {
			animationFrame = requestAnimationFrame(frame);
		}
	};
	animationFrame = requestAnimationFrame(frame);

	window.mobpit = {
		client,
		api,
		pitApi,
		pit,
		rooms: panels.rooms,
		boards: panels.boards,
		get renderer() { return activeView; },
		graphics: () => inspector?.stats(),
		recording: () => inspector?.recording?.snapshot(),
		firearms: arms.diagnostics,
		fight: () => fights?.state(),
		firearmTiming(reset = false) {
			const sample = arms.perf.snapshot();
			if (reset) arms.perf.reset();
			return sample;
		},
		preparation: () => terrain?.stats(),
		wildlife: fauna,
		cameraState: () => remounting ? [...remounting.camera] : Array.from(view.cameraState()),
		setCamera: (alpha: number, beta: number, radius: number) => {
			shoulderArrival = undefined;
			activeView?.setCamera(alpha, beta, radius);
		},
		setConversationFocus: (key?: string) => { speaker = key; },
		/** Have somebody say a line with their face: text, or sounds by name as in [H EY]. */
		say: (key: string, text: string) => { lines.set(key, text); },
		setCameraPreset: (preset: string) => {
			if (!habitats || !['exploration', 'combat', 'overview'].includes(preset)) return;
			chooseCamera(preset);
			field?.cameraPreset(preset);
		},
		async remountRenderer() {
			if (remounting || waitingForAvatars || stopped) return;
			shoulderArrival = undefined;
			// Telemetry and player input can arrive while the old Wasm object
			// has been released but the new adapter is still mounting.
			const camera = Array.from(view.cameraState());
			const controls = view.captureCamera();
			const mode = view.view();
			remounting = { camera, effects: Array.from(view.effectStats()) };
			field?.detach();
			await new Promise((resolve) => requestAnimationFrame(() => resolve(undefined)));
			try {
				if (stopped) return;
				terrain?.prime();
				view.dispose();
				releaseRenderer();
				view = await mount();
				activeView = view;
				if (stopped) { releaseRenderer(); return; }
				view.setView(mode);
				view.restoreCamera(controls);
				view.setLod(lodOn);
				if (!field) view.setReducedMotion(reduceMotion.matches);
				observeRenderer();
				telemetry.reset();
				adaptive?.reset();
				screenTier = shadowTier = initialTier(style, softwareAdapter(activeDevice)) ?? 2;
				rayMode = 0;
				detailShadows = shadowTier >= 2;
				pacing = new FramePacing();
				pixels = 0;
				watchInput();
				if ((avatarsInstalled && !await cover.install(() => loadAvatars(view))) || stopped) return;
				living?.invalidate();
				spare(view);
			} catch (error) {
				recover(error);
				throw error;
			} finally {
				remounting = undefined;
			}
			return view.info();
		},
		performance: report,
		feel: () => ({
			complete: !remounting && !view.warming() && complete(activeDevice),
			pacing: pacing.stats(),
			ride: rideTimings.stats(),
			trauma: trauma.value,
			world: living?.read(),
			hitStops: [...health.values()].filter((h) => h.stopUntil > performance.now()).length,
			effects: effects.size,
			pools: (() => {
				const [beams, liveBeams, sparks, liveSparks, markers, liveMarkers, created, reused, meshes] = remounting?.effects ?? view.effectStats();
				return {
					beams: { size: beams, active: liveBeams },
					sparks: { size: sparks, active: liveSparks },
					markers: { size: markers, active: liveMarkers },
					created,
					reused,
					meshes
				};
			})()
		})
	};
	void (async () => {
		host?.stage('Joining your room');
		const zone = await join(pit, forcedZone);
		if (stopped) return;
		if (!airfield && zone === AIRFIELD_ZONE) {
			return enterAirfield();
		}
		await pit.connectForArrival(zone);
		host?.stage('Drawing the world');
		if (stopped) return;
		// Mobs start targeting on join. Apply quiet exploration before the
		// first animation callback, which may wait on terrain or GPU work.
		// A real sampled command still has to confirm the controls are ready.
		if (field?.exploring()) client.sendInput(exploreIdle);
		hud.row('Status', 'connected');
	})().catch((error: unknown) => {
		if (!stopped) hud.row('Status', `failed: ${String(error)}`);
		cover.show();
		if (!stopped && airfield) {
			showStatus(`Unable to join Kestrel Sound. ${String(error)}`);
		}
		if (!stopped) host?.fail(String(error));
	});
}
