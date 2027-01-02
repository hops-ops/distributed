/**
 * Mob Pit networking without rendering (Node-testable): the generated
 * `createMobpitClient` (the own capsule predicted by `pit_step`, the Rust
 * Arena movement compiled to WebAssembly), the room's typed events folded
 * into a small state object, the rooms' generated contents
 * (`createMobpitPures().pitRoom`, the Rust room generator as WebAssembly),
 * and the `/dev/mobpit/*` routes.
 *
 * Every room (`pit.<x>.<y>`) is a celld Durable Object reached at
 * `/zones/{room}`; celld forwards the socket to whichever node runs it.
 * Walking through a doorway, the room hands the player to the next room
 * (`Handoff`), and the SDK reconnects there with the transfer ticket.
 *
 * One continuous world: room `(x, y)` sits at world `(x, y) × ROOM_SIZE`
 * and entity positions are room-local, so `worldOf` places anything from
 * any room (the doorway arrival is the same world point, see
 * `game_sim::mobpit`).
 *
 * Neighbours: the client also watches the 8 rooms around its own as an
 * observer (`watchZones` over `neighbourRooms`), so their mobs are drawn where they are.
 * The client tells the SDK where the player is (`setPosition`); every room
 * says where it sits in the world (Welcome origin), so each watcher is
 * focused on the player in that room's coordinates, and the room
 * replicates only what is within the player's own view radius around it. On
 * celld an observer is a passive watcher: it keeps no room awake and wakes
 * none (a sleeping room answers `ASLEEP`; it is tried again every few
 * seconds and shows nothing meanwhile).
 *
 * Proximity wake ("Wake rooms in reach", `wake`, default on): rooms connect
 * only through the four mid-wall doorways, so only those four neighbours
 * can be woken. Within `PIT_WORLD.wakeReach` (11 m) of a doorway — from the
 * predicted position — the watcher of the room behind it says it is *near*
 * (`watchZones(...).setNear`): the room wakes and stays live until the
 * player is beyond `wakeRelease` (19 m) of that doorway (`rooms_in_reach`,
 * shared Rust as WASM: at most the two doorways of a corner, nothing from
 * the middle of the room, corner rooms never). The services grant `wake`
 * only on observer tickets for rooms within two doorways of the player's
 * last room. Off: every neighbour is a passive watcher.
 *
 * Live content updates: the page starts on the world's live content
 * version (`/dev/mobpit/content`). An admin rollout freezes every room
 * (`Freeze`, inputs held; the change notes on screen), switches them to the
 * new pack and resumes them (`Resume` with the version). A normal client
 * patches live (`setContentVersion`); a pinned one (`pinContent`, the page's
 * `?old=1`) stays on its pack and is `stale`: the room keeps it from every
 * doorway but the entrance (`stale` event) and reloads it there
 * (`Kick(RELOAD)` → `reloadContent` → back with the new version).
 *
 * Event flow of one kill: `kill` (broadcast, the tick the mob dies — the
 * fact is only *queued*) → `saved` (to the killer, when the durable cell
 * commit settled) → `profile`.
 */
import { earthUpdates } from './earth.ts';
import { cacheRoomLayouts, parseRoom } from './room-layout.ts';
import { destination } from './arms/yard-site.ts';
import {
	PlayableArrival,
	watchZones,
	type EntityFields,
	type FieldValue,
	type FreezeMessage,
	type GameConnection,
	type GameSocketFactory,
	type RenderedEntity,
	type ResumeMessage,
	type WatchState
} from '@hops-ops/distributed/game';

import * as pit from '#mobpit';
import type { DevApi } from '../shared/dev-api.ts';
import { latest } from '../shared/latest.ts';
import { mobFloor, rayCapsule } from './ranged-capsule.ts';
export { rayCapsule } from './ranged-capsule.ts';
export { parseRoom } from './room-layout.ts';

export const DEFAULT_ZONE = 'pit.0.0';

/** Room edge length (m): room `(x, y)` is centred at world `(x, y) × ROOM_SIZE`. */
export const ROOM_SIZE = pit.PIT_WORLD.roomSize;

/** World position (m) of a room-local point of `zone` (undefined for a non-room zone). */
export function toWorldXY(zone: string, x: number, y: number): { x: number; y: number } | undefined {
	const room = parseRoom(zone);
	return room === undefined ? undefined : { x: room[0] * ROOM_SIZE + x, y: room[1] * ROOM_SIZE + y };
}

/** World position (m) of a rendered entity (every Mob Pit kind has local `x` / `y`). */
export function worldOf(entity: RenderedEntity): { x: number; y: number } | undefined {
	const { x, y } = entity.fields as { x?: unknown; y?: unknown };
	return typeof x === 'number' && typeof y === 'number' ? toWorldXY(entity.zoneId, x, y) : undefined;
}

/**
 * The own player's predicted fields re-expressed in the next room's frame
 * (the same world point): lets the SDK keep predicting through a doorway
 * handoff instead of holding the player still (`handoffFrame`). A portal
 * leads to the same place one map further along x, where the ground stands
 * `rise` metres higher.
 */
export function pitHandoffFrame(fields: EntityFields, from: string, to: string, rise = 0): EntityFields | undefined {
	const a = parseRoom(from);
	const b = parseRoom(to);
	const { x, y } = fields as { x?: unknown; y?: unknown };
	if (a === undefined || b === undefined || typeof x !== 'number' || typeof y !== 'number') return undefined;
	const maps = Math.round((a[0] - b[0]) / pit.PIT_WORLD.layer) * pit.PIT_WORLD.layer;
	const next = { ...fields, ...(fields.roadPreview ? { roadPreview: 0 } : {}), x: x + (a[0] - b[0] - maps) * ROOM_SIZE, y: y + (a[1] - b[1]) * ROOM_SIZE };
	return maps === 0 || typeof fields.z !== 'number' ? next : { ...next, z: fields.z + rise };
}

/** `[x, y]` → `pit.<x>.<y>`. */
export function roomZone(x: number, y: number): string {
	return `pit.${x}.${y}`;
}

/**
 * A car at cruising speed crosses the normal wake radius in under a
 * second. Give the same neighbours a head start, following the velocity
 * (including reverse or a slide) up to the first edge. This affects
 * subscription priority only. Interest and collision use the real pose.
 */
export function wakePoint({ x, y, vx, vy, drive }: Pick<pit.PlayerFields, 'x' | 'y' | 'vx' | 'vy' | 'drive'>) {
	if (!drive) return { x, y };
	const edge = ROOM_SIZE / 2;
	const timeToEdge = (p: number, v: number) => v === 0 ? Infinity : (Math.sign(v) * edge - p) / v;
	const lead = Math.max(0, Math.min(1, timeToEdge(x, vx), timeToEdge(y, vy)));
	return { x: x + vx * lead, y: y + vy * lead };
}

/** The doorway neighbours of `room` behind `near` bits (`rooms_in_reach`: east, west, north, south). */
export function reachRooms(room: readonly [number, number], near: number): string[] {
	const doors: [number, [number, number]][] = [
		[1, [1, 0]],
		[2, [-1, 0]],
		[4, [0, 1]],
		[8, [0, -1]]
	];
	if (destination(roomZone(...room)) !== 'field') return [];
	return doors
		.filter(([bit]) => (near & bit) !== 0)
		.map(([, [dx, dy]]) => roomZone(room[0] + dx, room[1] + dy))
		.filter((zone) => destination(zone) === 'field');
}

/** The 8 rooms around `zone`. */
/** Side (`MobView.from >> 16`) → step from a visitor's room to its home room. */
const HOME_STEP: Readonly<Record<number, readonly [number, number]>> = { 1: [1, 0], 2: [-1, 0], 3: [0, 1], 4: [0, -1] };

/**
 * Rooms stream independently, so while a mob crosses, a viewer watching
 * both rooms can briefly still hold its home copy after the visitor shows
 * up. A visitor names that copy (`from`): draw the visitor, drop the copy.
 */
export function withoutHomeCopies<T extends RenderedEntity>(rendered: readonly T[]): T[] {
	const hidden = new Set<string>();
	let rider: T | undefined;
	for (const e of rendered) {
		if (e.predicted && pit.isPlayer(e) && e.fields.drive) rider = e;
		if (!pit.isMob(e) || e.stale) continue;
		const from = pit.mobFields(e).from;
		const step = HOME_STEP[from >>> 16];
		const room = parseRoom(e.zoneId);
		if (step === undefined || room === undefined) continue;
		hidden.add(`${roomZone(room[0] + step[0], room[1] + step[1])}:${from & 0xffff}`);
	}
	if (!rider && !hidden.size) return [...rendered];
	// While a ticket is in flight the destination observer can already see
	// our seat at the entrance. Prefer the moving prediction regardless of
	// feed order. The drive word also packs damage, skid and heading.
	const vehicle = Number(rider?.fields.drive) & 255;
	const seat = Number(rider?.fields.travel) >>> 6;
	return rendered.filter((e) => {
		if (pit.isMob(e)) return !hidden.has(e.key);
		if (!rider || e === rider || e.zoneId !== rider.zoneId || !pit.isPlayer(e)) return true;
		return (Number(e.fields.drive) & 255) !== vehicle || (Number(e.fields.travel) >>> 6) !== seat;
	});
}

export function neighbourRooms(zone: string): string[] {
	const at = parseRoom(zone);
	if (at === undefined || destination(zone) !== 'field') return [];
	const out: string[] = [];
	for (let dy = -1; dy <= 1; dy += 1) {
		for (let dx = -1; dx <= 1; dx += 1) if (dx !== 0 || dy !== 0) out.push(roomZone(at[0] + dx, at[1] + dy));
	}
	return out.filter((zone) => destination(zone) === 'field');
}


/**
 * WebSocket URL of a room. `base` is the http(s) origin rooms are reached
 * at (the services' gateway, or celld itself in Node tests); in the browser
 * the page's own origin (Vite proxies `/zones` to the gateway).
 */
export function roomUrl(zone: string, base?: string): string {
	const origin = base ?? globalThis.location.origin;
	return `${origin.replace(/^http/, 'ws')}/zones/${encodeURIComponent(zone)}`;
}
/** `state` names of the `mob` kind, by value (generated from the Rust `MOB_STATES`). */
export const MOB_STATE = pit.PIT_RULES.states;
/** Presentation of each tier (client only). */
const TIER_LOOK: Readonly<Record<number, { name: string; color: string }>> = {
	1: { name: 'Grunt', color: '#9ad16b' },
	2: { name: 'Brute', color: '#b48cf2' },
	3: { name: 'Elite', color: '#ff6b6b' },
	4: { name: 'Boss', color: '#ff2d55' }
};
/**
 * Per tier: display name and color (client presentation), body and
 * telegraph radius (the server's `tier_stats`, generated `PIT_RULES`).
 */
export const TIERS: Readonly<Record<number, { name: string; radius: number; tele: number; color: string }>> = Object.fromEntries(
	pit.PIT_RULES.tiers.map((t) => [t.tier, { ...(TIER_LOOK[t.tier] ?? { name: `Tier ${t.tier}`, color: '#9ad16b' }), radius: t.radius, tele: t.tele }])
);

export type Vec3 = [number, number, number];

/** One ranged shot: what the client saw, then the room's verdict. */
export type ShotRecord = {
	id: number;
	/** Room-local eye position and unit aim (z up). */
	origin: Vec3;
	dir: Vec3;
	zone: string;
	compensated: boolean;
	/** The mob the client saw the laser hit (undefined: a predicted miss). */
	predicted: number | undefined;
	/** Where it met the predicted mob, or where it stops. */
	point: Vec3;
	/** The predicted beam: each surface it bounced off (with its normal),
	 * then where it stops (normal undefined). */
	path: { point: Vec3; normal: Vec3 | undefined }[];
	delayMs: number;
	verdict?: pit.ShotEvent;
};

/** Ranged numbers for the HUD and tests. */
export type RangedStats = {
	shots: number;
	predictedHits: number;
	confirmedHits: number;
	/** Client and room agree (same mob, or both a miss). */
	agreed: number;
	resolved: number;
	clamped: number;
	lastAgeMs: number;
};

/** Unit aim from yaw (radians from +x) and pitch (up positive). */
export function aimDir(yaw: number, pitch: number): Vec3 {
	const flat = Math.cos(pitch);
	return [Math.cos(yaw) * flat, Math.sin(yaw) * flat, Math.sin(pitch)];
}

/** One leaderboard row (`/dev/mobpit/leaderboard`). */
export type BoardRow = Readonly<{ rank: number; member: string; name: string; score: number }>;
/** The leaderboard snapshot the services keep (top-N, store, rebuilds). */
export type BoardSnapshot = Readonly<{
	version: number;
	backend: string;
	members: number;
	kills: BoardRow[];
	xp: BoardRow[];
	lastRebuild: RebuildReport | null;
}>;
export type RebuildReport = Readonly<{
	backend: string;
	crawlers: number;
	events: number;
	applied: number;
	duplicates: number;
	identicalTop: boolean;
	matchesCells: boolean;
	mismatches: { member: string; cell: { kills: number; xp: number }; board: { kills: number; xp: number } }[];
	tookMs: number;
}>;
/** `/dev/mobpit/leaderboard` neighbourhood. */
export type BoardPosition = Readonly<{ rank: number | null; score: number | null; around: BoardRow[] }>;

/** A room as the `zone_status` read model knows it (`/dev/mobpit/rooms`). */
export type RoomStatus = Readonly<{
	zone: string;
	x: number;
	y: number;
	/** `active` · `dormant` · `hibernated` (unknown rooms are cold). */
	status: 'active' | 'dormant' | 'hibernated';
	players: number;
	/** The current activation restored a snapshot. */
	restored: boolean;
	activations: number;
	/** celld node of the activation — a debug detail (empty when unknown). */
	node: string;
	changedAtMs: number;
}>;

/** The tiers around a room (`/dev/mobpit/tiers`): hoods, their boroughs, the city. */
export type TiersAround = Readonly<{
	hoods: { hood: string; x: number; y: number; bossRoom: [number, number]; bossDown: boolean; tier: number }[];
	boroughs: { borough: string; x: number; y: number; bossesDown: number; weather: string }[];
	city: { bosses_down: number; boroughs_cleared: number; banner: string } | null;
}>;

/** A room object's debug JSON (`/zones/{room}/info`). */
export type RoomInfo = Readonly<{
	zone: string;
	status: string;
	awake: boolean;
	activation: string;
	restored: boolean;
	wakes: number;
	node: string;
	isolate: string;
	players: number;
	/** Observers connected, and how many of them keep the room awake (near). */
	observers?: number;
	near?: number;
	/** The room is ticking (active). */
	ticking?: boolean;
	tick: number;
	hz: number;
	lateMs: { p50: number; p99: number };
	/** Local tick work including outbound flush, measured after the timer wakes. */
	workMs: { p50: number; p99: number };
	droppedTicks: number;
	/** The room's content version and freeze state (awake rooms only). */
	content: { version: string; freeze: 'running' | 'freezing' | 'frozen' } | null;
}>;

/** The pack of a content version (unknown versions draw the built-in one). */
export function contentPack(version: string): pit.ContentPack {
	return pit.CONTENT_PACKS.find((p) => p.version === version) ?? pit.CONTENT_PACKS[0]!;
}

/** What the client knows about live content. */
export type ContentView = Readonly<{
	/** The content version this client runs (its pack). */
	version: string;
	pack: pit.ContentPack;
	/** The world's version (last Welcome / Resume of the own room). */
	worldVersion: string;
	/** Running older content than the world. */
	stale: boolean;
	/** The room's Freeze notice while frozen. */
	frozen: FreezeMessage | undefined;
	lastResume: ResumeMessage | undefined;
	/** The room's last `stale` notice (only the entrance lets you through). */
	staleNotice: pit.StaleEvent | undefined;
	/** Reloads the rooms required (room, version). */
	reloads: readonly { zone: string; version: string }[];
}>;

/** The world's live content as `/dev/mobpit/content` reports it. */
export type ContentInfo = Readonly<{
	world: string;
	state: Readonly<{ version: string; target: string; phase: string; notes: string; since_ms: number; hard: boolean }> | null;
	packs: readonly pit.ContentPack[];
}>;

type ArrivalGate = 'authority' | 'player' | 'scene' | 'controls';
type ArrivalKind = 'initial' | 'handoff' | 'reconnect';

export type MobPitClient = pit.MobpitClient &
	Readonly<{
		/** First playable frame metrics, separate from connection handoff timings. */
		arrival: PlayableArrival<ArrivalGate, ArrivalKind>;
		connectForArrival(zone: string): ReturnType<pit.MobpitClient['client']['connect']>;
		/** Call for a command sampled by this renderer, with the sequence actually sent. */
		noteArrivalInput(sequence: number | undefined): void;
		/** Call only after a completed render of the current room and avatar. */
		reportArrivalFrame(frame: { attempt: number; sceneReady: boolean; playerRendered: boolean }): void;
		arrivalStatus(): string;
		hello(): pit.HelloEvent | undefined;
		/** World seconds for moving residents and traffic, including during a handoff. */
		streetSeconds(): number;
		/** The tiers above the room (hood, borough, city), latest. */
		world(): pit.WorldTiers | undefined;
		profile(): pit.Profile | undefined;
		/** Private bond XP, in species order. */
		training(): pit.TrainingEvent | undefined;
		/** The room the player is in (authority zone). */
		room(): string | undefined;
		/** The own player as rendered now (predicted; held through a handoff). */
		me(): RenderedEntity | undefined;
		/** World position (m) of the own player as rendered now. */
		position(): { x: number; y: number } | undefined;
		/** Kills by me whose fact has not settled yet (key → event). */
		unsaved: ReadonlyMap<string, pit.KillEvent>;
		/** The rooms' generated contents (the Rust generator as WASM). */
		pures: ReturnType<typeof pit.createMobpitPures>;
		/** Shared soil readings for a view using the generated prediction module. */
		earth: ReturnType<typeof earthUpdates> | undefined;
		/** Resolves on the first hello, once the predicted step is loaded. */
		ready: Promise<pit.HelloEvent>;
		/** Ranged shots by id (latest 256). */
		shots: Map<number, ShotRecord>;
		rangedStats: RangedStats;
		/**
		 * Prepare a ranged shot along `yaw`/`pitch` from the own eye: the
		 * predicted hit (ray against the mobs as rendered) and the input
		 * fields to send this frame (shot id, view delay, the fire bits).
		 */
		aimShot(yaw: number, pitch: number, compensated: boolean, firstPerson?: boolean): { record: ShotRecord; input: Pick<pit.PitInput, 'buttons' | 'shot' | 'delayMs' | 'yaw' | 'pitch'> } | undefined;
		/** Resolves with the verdict of shot `id`. */
		verdict(id: number): Promise<pit.ShotEvent>;
		/** The neighbour rooms watched (`watchZones` over `neighbourRooms`), when enabled. */
		neighbours(): ReadonlyMap<string, WatchState>;
		/** The doorway neighbours kept awake now (proximity wake; empty when off). */
		near(): ReadonlySet<string>;
		/** Proximity wake ("Wake rooms in reach") on? */
		wakeRooms(): boolean;
		/** Turn proximity wake on or off (off: every neighbour passive). */
		setWakeRooms(on: boolean): void;
		/** Live content (version, pack, freeze, staleness). */
		content(): ContentView;
		/** Stop watching neighbours and close the client. */
		close(): void;
	}>;

export type MobPitClientOptions = Readonly<{
	api: Pick<DevApi, 'ticketSource'>;
	url?: (zone: string) => string;
	/** http(s) origin of the rooms (celld); default the page's origin. */
	roomsBase?: string;
	socket?: GameSocketFactory;
	/** Watch the 8 neighbour rooms (default true). */
	neighbours?: boolean;
	/** Proximity wake: keep the doorway neighbours in reach awake (default true). */
	wake?: boolean;
	/** Content version to start on (the world's live one; default ''). */
	contentVersion?: string;
	/** Simulate an old client: never patch content live on Resume. */
	pinContent?: boolean;
	simulation?: WebAssembly.Module;
	/** The world's live version, for a reload no room named (default ''). */
	liveVersion?: () => Promise<string>;
	/** Override the generated correction policies for a particular scene. */
	corrections?: pit.MobpitPredictionOptions['corrections'];
	/**
	 * Replace the scratch-buffer `pit_step`. The generated client skips loading
	 * that module when this is set (`predict` on the generated options). Zone
	 * watches, doorway handoffs and `handoffFrame` stay on this client. The
	 * WebGPU shell passes a step that calls `pit_step` inside its renderer.
	 */
	predict?: (
		state: EntityFields,
		input: pit.PitInput,
		dtMs: number
	) => Readonly<Record<string, FieldValue>>;
}>;

export function createMobPitClient(options: MobPitClientOptions): MobPitClient {
	const reloads: { zone: string; version: string }[] = [];
	let typedRef: pit.MobpitClient | undefined;
	const wasm = pit.createMobpitPures(options.simulation);
	const pures = { ...wasm, simulation: options.simulation, pitRoom: cacheRoomLayouts(wasm.pitRoom) };
	// In headless clients the generated step and the pure
	// functions share one Wasm instance. WebGPU supplies its own step.
	const prediction = options.predict === undefined ? pit.createMobpitPrediction() : undefined;
	const ground = prediction && earthUpdates({
		module: pit.PURES_WASM_URL, send: report => pures.loaded() && pures.tellEarth(report),
		water: report => pures.loaded() && pures.tellPools(report)
	});
	const predict: pit.MobpitPrediction['predict'] = (state, input, dtMs) => {
		if (!prediction || state.dead === true) return {};
		// Reconciliation runs before delta listeners. Read the replacement
		// floor before replaying even the first pending input.
		const at = prediction.context();
		if (at) ground?.sync(typedRef?.client.authority, at.seed);
		return prediction.predict(state, input, dtMs);
	};
	const typed = pit.createMobpitClient({
		contentVersion: options.contentVersion ?? '',
		// A room required a reload (the entrance, for a stale client; or a
		// fresh join on old content): "load" the pack of the version it
		// named (the packs are built in), else the world's live one.
		reloadContent: async (request) => {
			const version = request.version ?? (await options.liveVersion?.()) ?? '';
			reloads.push({ zone: typedRef?.client.authority?.zoneId ?? '', version });
			return version;
		},
		url: options.url ?? ((zone) => roomUrl(zone, options.roomsBase)),
		ticket: options.api.ticketSource(),
		socket: options.socket,
		pingIntervalMs: 500,
		handoffRecovery: 'rejoin-source',
		// The source relinquishes the vehicle when it signs the transfer.
		// Give a busy destination the celld ticket lifetime to admit it.
		// Explicit refusals still trigger recovery immediately.
		handoffTimeoutMs: 30_000,
		inputDtMs: 1000 / 30,
		// Prediction: the generated scratch-buffer step, unless the caller
		// supplies `predict` (the WebGPU renderer calls `pit_step` in-process).
		// Either way the doorway handoff rewrites the capsule into the next
		// room's frame.
		prediction: {
			maxPending: pit.PIT_RULES.inputCapacity,
			handoffFrame: (fields, from, to) => {
				const at = parseRoom(from);
				const seed = hello.get()?.seed ?? pit.PIT_WORLD.defaultSeed;
				const portal = at && pures.loaded() ? pures.pitRoom({ seed, x: at[0], y: at[1] }).portals[0] : undefined;
				return pitHandoffFrame(fields, from, to, portal?.rise);
			},
			handoffPose: 'interpolated',
			...(options.corrections === undefined ? {} : { corrections: options.corrections }),
			predict: options.predict ?? predict
		}
	});
	typedRef = typed;
	// ---- live content ----
	let worldVersion = options.contentVersion ?? '';
	let frozen: FreezeMessage | undefined;
	let lastResume: ResumeMessage | undefined;
	let staleNotice: pit.StaleEvent | undefined;
	typed.client.on('authority', (_zone, welcome) => {
		worldVersion = welcome.contentVersion;
		frozen = typed.client.authority?.connection.frozen ? frozen : undefined;
		staleNotice = undefined;
	});
	typed.client.on('freeze', (zone, message) => {
		if (zone === typed.client.authority?.zoneId) frozen = message;
	});
	typed.client.on('resume', (zone, message) => {
		if (zone !== typed.client.authority?.zoneId) return;
		frozen = undefined;
		lastResume = message;
		worldVersion = message.version;
		// Patch live (the packs are built in) unless simulating an old build.
		if (options.pinContent !== true && message.version !== typed.client.contentVersion) typed.client.setContentVersion(message.version);
	});
	typed.on('stale', (notice, zoneId) => {
		if (zoneId === typed.client.authority?.zoneId) staleNotice = notice;
	});
	const content = (): ContentView => {
		const version = typed.client.contentVersion;
		return {
			version,
			pack: contentPack(version),
			worldVersion,
			stale: version !== worldVersion,
			frozen,
			lastResume,
			staleNotice: version !== worldVersion ? staleNotice : undefined,
			reloads
		};
	};
	const hello = latest<pit.HelloEvent>(
		(h) => typed.on('hello', h),
		(value) => typed.client.setControlledEntity(value.entity)
	);
	// The scratch-buffer step's context is the room (its seeded obstacles are
	// generated inside the step): follow the authority and the world seed.
	// A custom `predict` reads the room itself on each step.
	const setRoomContext = (zone = typed.client.authority?.zoneId ?? '') => {
		const room = parseRoom(zone);
		if (room === undefined) return;
		prediction?.setContext({ seed: hello.get()?.seed ?? pit.PIT_WORLD.defaultSeed, x: room[0], y: room[1] });
	};
	typed.client.on('authority', zone => setRoomContext(zone));
	typed.on('hello', () => setRoomContext());
	if (ground) typed.client.on('delta', (zone, delta) => {
		// A stationary player still needs accurate sight lines and aim.
		const at = prediction.context();
		if (at) ground.sync(typed.client.zone(zone), at.seed, delta.creates.find(pit.isPit)?.id);
	});
	// A new Welcome resets the replica; only the new authority's own Hello
	// and live entity can satisfy the avatar gate. A carried predicted pose,
	// observer replica, or previous session can still be drawn in the meantime.
	const arrival = new PlayableArrival<ArrivalGate, ArrivalKind>(['authority', 'player', 'scene', 'controls']);
	let confirmedConnection: GameConnection | undefined;
	let confirmedHello: pit.HelloEvent | undefined;
	let sampledInput = false;
	let offDisconnect: (() => void) | undefined;
	const beginArrival = (kind: ArrivalKind, zone: string) => {
		offDisconnect?.();
		offDisconnect = undefined;
		confirmedConnection = undefined;
		confirmedHello = undefined;
		sampledInput = false;
		return arrival.begin(kind, zone);
	};
	// The SDK advances the carried pose with target-local coordinates
	// before Welcome. Sampling the old room here can lift a wader onto
	// dry ground for a frame. Restore the source on a failed handoff.
	typed.client.on('handoff', ({ to }) => {
		setRoomContext(to);
		beginArrival('handoff', to);
	});
	typed.client.on('handoffFailed', ({ from }) => {
		setRoomContext(from);
		beginArrival('reconnect', from);
	});
	typed.client.on('authority', (zone) => {
		const attempt = arrival.snapshot();
		if (attempt?.status !== 'pending' || attempt.destination !== zone) {
			beginArrival(attempt === undefined ? 'initial' : 'reconnect', zone);
		}
		offDisconnect?.();
		const connection = typed.client.authority!.connection;
		confirmedConnection = connection;
		const current = arrival.snapshot();
		if (current !== undefined) arrival.setReady(current.id, 'authority', connection.role === 'player');
		confirmedHello = undefined;
		sampledInput = false;
		offDisconnect = connection.on('disconnect', () => {
			if (typed.client.authority?.connection === connection && confirmedConnection === connection) {
				beginArrival('reconnect', zone);
			}
		});
	});
	typed.client.on('zoneClosed', (zone) => {
		const attempt = arrival.snapshot();
		if (zone === typed.client.authority?.zoneId && zone === attempt?.destination) arrival.cancel(attempt.id);
	});
	typed.on('hello', (event, zone) => {
		const authority = typed.client.authority;
		if (authority?.zoneId === zone && authority.connection === confirmedConnection && authority.connection.state === 'open') {
			confirmedHello = event;
		}
	});
	// The new authority can appear before its Hello. During that gap
	// hello.get() still describes the old room and the new connection's
	// clock has a different origin. Keep advancing on the last good
	// mapping until the new pair has a measured clock, even on a reconnect
	// to the same block. Only the initial visit needs the Welcome estimate.
	let streetOffsetMs: number | undefined;
	const streetSeconds = () => {
		const connection = typed.client.authority?.connection;
		if (connection && connection === confirmedConnection && confirmedHello &&
			(streetOffsetMs === undefined || connection.clock.synced)) {
			streetOffsetMs = confirmedHello.clockOriginMs + connection.clock.offset;
		}
		return streetOffsetMs === undefined ? 0 : (streetOffsetMs + performance.now()) / 1000;
	};
	const reportArrivalFrame = (frame: { attempt: number; sceneReady: boolean; playerRendered: boolean }) => {
		const attempt = arrival.snapshot();
		if (attempt?.status !== 'pending' || frame.attempt !== attempt.id) return;
		const { sceneReady, playerRendered } = frame;
		const authority = typed.client.authority;
		const connection = authority?.connection;
		const confirmed = authority !== undefined && connection !== undefined && connection === confirmedConnection &&
			connection.state === 'open' && connection.role === 'player' && authority.zoneId === attempt.destination;
		const player = confirmed && confirmedHello !== undefined ? authority.replica.get(confirmedHello.entity) : undefined;
		arrival.setReady(attempt.id, 'authority', confirmed);
		arrival.setReady(attempt.id, 'player', playerRendered && player !== undefined && pit.isPlayer(player) && !pit.playerFields(player).dead);
		arrival.setReady(attempt.id, 'scene', sceneReady && confirmedHello !== undefined);
		arrival.setReady(attempt.id, 'controls', confirmed && sampledInput && connection.canSendInput() && (prediction?.loaded() ?? true));
		arrival.rendered(attempt.id);
	};
	// A doorway greeting can precede both its ticket and its cell read.
	// Receipts from the two rooms can arrive in either order. Keep the
	// player's and each pet's latest earned XP through that gap.
	let profile: pit.Profile | undefined;
	typed.on('profile', (next) => {
		if (!profile || next.kills >= profile.kills) profile = next;
	});
	let training: pit.TrainingEvent | undefined;
	typed.on('training', ({ xp, rejected, earned }) => {
		training = { xp: xp.map((value, i) => Math.max(value, training?.xp[i] ?? 0)), rejected, earned };
	});
	// Only the own room's view of the tiers (watched neighbours send theirs too).
	let world: pit.WorldTiers | undefined;
	typed.on('world', (w, zoneId) => {
		if (zoneId === typed.client.authority?.zoneId) world = w;
	});
	const unsaved = new Map<string, pit.KillEvent>();
	typed.on('kill', (kill, zoneId) => {
		// Entity ids are per room: only kills in your own room can be yours.
		if (zoneId === typed.client.authority?.zoneId && kill.killer === hello.get()?.entity) unsaved.set(kill.key, kill);
	});
	typed.on('saved', (saved) => unsaved.delete(saved.key));

	// ---- ranged: predicted hits, verdicts ----
	const shots = new Map<number, ShotRecord>();
	const waiters = new Map<number, (v: pit.ShotEvent) => void>();
	const rangedStats: RangedStats = { shots: 0, predictedHits: 0, confirmedHits: 0, agreed: 0, resolved: 0, clamped: 0, lastAgeMs: 0 };
	let nextShot = 0;
	typed.on('shot', (verdict) => {
		const shot = shots.get(verdict.shot);
		if (shot === undefined || shot.verdict !== undefined) return;
		shot.verdict = verdict;
		rangedStats.resolved += 1;
		if (verdict.hit !== undefined) rangedStats.confirmedHits += 1;
		if (verdict.hit === shot.predicted) rangedStats.agreed += 1;
		if (verdict.clamped) rangedStats.clamped += 1;
		rangedStats.lastAgeMs = verdict.ageMs;
		waiters.get(verdict.shot)?.(verdict);
		waiters.delete(verdict.shot);
	});
	const heights = pit.PIT_RULES.mobHeights;
	const range = pit.PIT_RULES.range;
	const aimShot = (yaw: number, pitch: number, compensated: boolean, firstPerson = false) => {
		const zone = typed.client.authority;
		const meNow = me();
		if (zone === undefined || meNow === undefined || !zone.connection.canSendInput()) return undefined;
		const p = pit.playerFields(meNow);
		// First person: from the eye along the look; else level at the hip.
		const origin: Vec3 = [p.x, p.y, p.z + (firstPerson ? pit.PIT_RULES.eyeHeight : pit.PIT_RULES.hipHeight)];
		const dir = aimDir(yaw, firstPerson ? pitch : 0);
		// The view time: the room rewinds to exactly what is drawn.
		const context = typed.client.inputContext(zone)!;
		const renderTime = zone.connection.serverNow() - context.interpolationDelayMs;
		const delayMs = Math.max(0, zone.connection.tickTime(context.clientTick) - renderTime);
		// The beam through the room's geometry (the room's own pure), then
		// the first drawn mob along any of its legs.
		const room = parseRoom(zone.zoneId);
		const roomContext = room === undefined ? undefined : { seed: hello.get()?.seed ?? pit.PIT_WORLD.defaultSeed, x: room[0], y: room[1] };
		if (roomContext) ground?.sync(zone, roomContext.seed);
		const bounces: { point: Vec3; normal: Vec3 | undefined }[] =
			pures.loaded() && room !== undefined
				? pures
						.laserPath({
							seed: hello.get()?.seed ?? pit.PIT_WORLD.defaultSeed,
							roomX: room[0],
							roomY: room[1],
							x: origin[0],
							y: origin[1],
							z: origin[2],
							dx: dir[0],
							dy: dir[1],
							dz: dir[2]
						})
						.map((h) => ({
							point: [h.x, h.y, h.z] as Vec3,
							normal: h.nx === 0 && h.ny === 0 && h.nz === 0 ? undefined : ([h.nx, h.ny, h.nz] as Vec3)
						}))
				: [{ point: [origin[0] + dir[0] * range, origin[1] + dir[1] * range, origin[2] + dir[2] * range], normal: undefined }];
		const mobs = typed.client
			.render()
			.filter((e) => pit.isMob(e) && !e.stale && e.zoneId === zone.zoneId)
			.map((e) => {
				const m = pit.mobFields(e);
				return { id: e.id, m, base: m.z ?? mobFloor(pures, roomContext, m.x, m.y) };
			});
		let predicted: number | undefined;
		let point: Vec3 = bounces[bounces.length - 1]!.point;
		const path: { point: Vec3; normal: Vec3 | undefined }[] = [];
		let from = origin;
		for (const leg of bounces) {
			const [ax, ay, az] = from;
			const span = Math.hypot(leg.point[0] - ax, leg.point[1] - ay, leg.point[2] - az);
			if (span > 1e-6) {
				const unit: Vec3 = [(leg.point[0] - ax) / span, (leg.point[1] - ay) / span, (leg.point[2] - az) / span];
				let best = span;
				for (const { id, m, base } of mobs) {
					const t = TIERS[m.tier];
					const d = rayCapsule(from, unit, m.x, m.y, t?.radius ?? 0.5, heights[m.tier] ?? 1, base);
					if (d !== undefined && d < best) {
						best = d;
						predicted = id;
					}
				}
				if (predicted !== undefined) {
					point = [ax + unit[0] * best, ay + unit[1] * best, az + unit[2] * best];
					path.push({ point, normal: undefined });
					break;
				}
			}
			path.push(leg);
			from = leg.point;
		}
		nextShot = (nextShot % 0xffff) + 1;
		const record: ShotRecord = {
			id: nextShot,
			origin,
			dir,
			zone: zone.zoneId,
			compensated,
			predicted,
			point,
			path,
			delayMs
		};
		shots.set(record.id, record);
		if (shots.size > 256) shots.delete(shots.keys().next().value!);
		rangedStats.shots += 1;
		if (predicted !== undefined) rangedStats.predictedHits += 1;
		const buttons = pit.BUTTON.fire | (compensated ? 0 : pit.BUTTON.noComp) | (firstPerson ? pit.BUTTON.aim : 0);
		return { record, input: { buttons, shot: record.id, delayMs: Math.min(0xffff, Math.round(delayMs)), yaw, pitch } };
	};
	// The own player: the predicted entity, or (mid-handoff) the SDK's
	// bridge, the last predicted state in the room just left.
	const me = () => {
		const id = hello.get()?.entity;
		// Never a watched neighbour's player (entity ids are per room).
		const rendered = typed.client.render().filter((e) => pit.isPlayer(e) && typed.client.zone(e.zoneId)?.role !== 'observer');
		return rendered.find((e) => e.predicted) ?? rendered.find((e) => e.id === id && e.zoneId === typed.client.authority?.zoneId) ?? rendered.find((e) => e.id === id);
	};
	const watcher = options.neighbours === false ? undefined : watchZones(typed.client, neighbourRooms);
	// ---- proximity wake ----
	let wake = options.wake ?? true;
	let reachRoom: string | undefined;
	let reachBits = 0;
	let near: ReadonlySet<string> = new Set();
	let openKey = '';
	let openBits = 0;
	const updateReach = () => {
		if (watcher === undefined) return;
		const room = typed.client.authority?.zoneId;
		const at = parseRoom(room ?? '');
		// The hysteresis is per room (a doorway re-frames everything).
		if (room !== reachRoom) {
			reachRoom = room;
			reachBits = 0;
		}
		const meNow = me();
		// Each watched room (placed in the world by its Welcome origin)
		// applies the player's own view around it: its interest radius
		// carries on across the wall.
		if (meNow !== undefined) {
			const p = pit.playerFields(meNow);
			typed.client.setPosition(p.x, p.y, meNow.zoneId);
		}
		let bits = 0;
		if (wake && at !== undefined && meNow !== undefined && meNow.zoneId === room && pures.loaded()) {
			const p = pit.playerFields(meNow);
			// Reach runs to the whole of a side that is open or has a wall of stones.
			const seed = hello.get()?.seed ?? pit.PIT_WORLD.defaultSeed;
			const key = `${seed}:${room}`;
			if (openKey !== key && at !== undefined) {
				openKey = key;
				openBits = pures.waysOut({ seed, x: at[0], y: at[1] });
			}
			bits = pures.roomsInReach({ ...wakePoint(p), near: reachBits, open: openBits }).near;
		}
		reachBits = bits;
		const rooms = at === undefined ? [] : reachRooms(at, bits);
		if (rooms.length === near.size && rooms.every((z) => near.has(z))) return;
		near = new Set(rooms);
		watcher.setNear(rooms);
	};
	const reachTimer = setInterval(updateReach, 100);
	// Never keep a Node process alive for this.
	(reachTimer as { unref?: () => void }).unref?.();
	return {
		...typed,
		prediction,
		earth: ground,
		arrival,
		connectForArrival: async (zone) => {
			const authority = typed.client.authority;
			if (authority?.zoneId === zone && authority.connection === confirmedConnection && authority.connection.state === 'open') {
				return typed.client.connect(zone);
			}
			const attempt = beginArrival(arrival.snapshot() === undefined ? 'initial' : 'reconnect', zone);
			try {
				return await typed.client.connect(zone);
			} catch (error) {
				arrival.cancel(attempt);
				throw error;
			}
		},
		noteArrivalInput: (sequence) => {
			if (sequence !== undefined && confirmedConnection !== undefined && typed.client.authority?.connection === confirmedConnection) {
				sampledInput = true;
				const attempt = arrival.snapshot();
				if (attempt !== undefined) arrival.setReady(attempt.id, 'controls', confirmedConnection.canSendInput() && (prediction?.loaded() ?? true));
			}
		},
		reportArrivalFrame,
		arrivalStatus: () => {
			const attempt = arrival.snapshot();
			if (attempt === undefined) return '—';
			if (attempt.status === 'playable') return `${attempt.kind} · ${attempt.firstPlayableMs!.toFixed(1)} ms`;
			return `${attempt.kind} · ${attempt.status} (${Object.keys(attempt.readyAt).length}/4 gates)`;
		},
		hello: hello.get,
		streetSeconds,
		world: () => world,
		profile: () => profile,
		training: () => training,
		room: () => typed.client.authority?.zoneId,
		me,
		position: () => {
			const entity = me();
			return entity === undefined ? undefined : worldOf(entity);
		},
		unsaved,
		pures,
		ready: Promise.all([hello.ready, prediction?.ready, pures.ready]).then(([h]) => h),
		neighbours: () => watcher?.states() ?? new Map(),
		near: () => near,
		wakeRooms: () => wake,
		setWakeRooms(on) {
			wake = on;
			updateReach();
		},
		content,
		shots,
		rangedStats,
		aimShot,
		verdict(id) {
			const known = shots.get(id)?.verdict;
			if (known !== undefined) return Promise.resolve(known);
			return new Promise((resolve) => waiters.set(id, resolve));
		},
		close: () => {
			const attempt = arrival.snapshot();
			if (attempt !== undefined) arrival.cancel(attempt.id);
			offDisconnect?.();
			clearInterval(reachTimer);
			watcher?.stop();
			typed.client.close();
		}
	};
}

/** Polls the services' leaderboard snapshot (the board is a projection of the cells). */
export function createBoardWatcher(pitApi: MobPitApi | undefined, everyMs = 500): Readonly<{
	board(): BoardSnapshot | undefined;
	on(handler: (value: BoardSnapshot) => void): () => void;
	stop(): void;
}> {
	let current: BoardSnapshot | undefined;
	const handlers = new Set<(value: BoardSnapshot) => void>();
	let stopped = false;
	const poll = async () => {
		while (pitApi && !stopped) {
			try {
				const { snapshot } = await pitApi.leaderboard();
				if (current === undefined || snapshot.version !== current.version) {
					current = snapshot;
					for (const h of handlers) h(snapshot);
				}
			} catch {
				// Services restarting: try again.
			}
			await new Promise((r) => setTimeout(r, everyMs));
		}
	};
	void poll();
	return {
		board: () => current,
		on: (handler) => {
			handlers.add(handler);
			return () => handlers.delete(handler);
		},
		stop: () => {
			stopped = true;
		}
	};
}

/** `/dev/mobpit/*` (dev only; none of these take an identity or a reward). */
export class MobPitApi {
	readonly base: string;
	readonly roomsBase: string;

	/** `base`: the services' origin; `roomsBase`: celld's (both default to the page's). */
	constructor(base = '', roomsBase = base) {
		this.base = base;
		this.roomsBase = roomsBase;
	}

	/**
	 * The room a returning guest starts in: its last room (presence cell,
	 * verified on the server from the guest token), else the entrance.
	 */
	async startRoom(guest: string | undefined): Promise<string> {
		const { zone } = await this.#json<{ zone: string; resumed: boolean }>('/dev/mobpit/start', guest === undefined ? {} : { guest });
		return parseRoom(zone) === undefined ? DEFAULT_ZONE : zone;
	}

	/** The hoods around `room`, their boroughs and the city (tier cells). */
	tiers(room: string): Promise<TiersAround> {
		return this.#json(`/dev/mobpit/tiers?room=${encodeURIComponent(room)}`);
	}

	/** Every room the zone status read model knows. */
	rooms(): Promise<{ rooms: RoomStatus[] }> {
		return this.#json('/dev/mobpit/rooms');
	}

	/** A room object's debug JSON, straight from the room on celld (does not wake it). */
	async roomInfo(zone: string): Promise<RoomInfo> {
		const response = await fetch(`${this.roomsBase}/zones/${encodeURIComponent(zone)}/info`);
		if (!response.ok) throw new Error(`room info ${zone}: HTTP ${response.status}`);
		return (await response.json()) as RoomInfo;
	}

	/** The player's presence cell. */
	presence(principal: string): Promise<{ presence: { zone: string; status: string } | null }> {
		return this.#json(`/dev/mobpit/presence?principal=${encodeURIComponent(principal)}`);
	}

	stats(): Promise<Record<string, unknown>> {
		return this.#json('/dev/mobpit/stats');
	}

	crawlers(): Promise<{ crawlers: { principal: string; name: string; xp: number; kills: number; level: number }[] }> {
		return this.#json('/dev/mobpit/crawlers');
	}

	leaderboard(member?: string): Promise<{ snapshot: BoardSnapshot; me: { kills: BoardPosition; xp: BoardPosition } | null }> {
		const query = member === undefined ? '' : `?member=${encodeURIComponent(member)}`;
		return this.#json(`/dev/mobpit/leaderboard${query}`);
	}

	rebuild(): Promise<RebuildReport> {
		return this.#json('/dev/mobpit/leaderboard/rebuild', {});
	}

	/** The world's live content and every pack. */
	content(): Promise<ContentInfo> {
		return this.#json('/dev/mobpit/content');
	}

	/**
	 * **Admin** (the services' admin secret): roll `version` out to every
	 * room (freeze → apply → resume with `notes`; `hard` reloads old
	 * clients at once instead of at the entrance).
	 */
	async rollout(secret: string, request: { version: string; notes?: string; hard?: boolean; freezeMs?: number }): Promise<{ version: string; notes: string }> {
		const response = await fetch(`${this.base}/dev/mobpit/rollout`, {
			method: 'POST',
			headers: { 'content-type': 'application/json', 'x-game-admin-secret': secret },
			body: JSON.stringify(request)
		});
		if (!response.ok) throw new Error(`rollout: HTTP ${response.status} ${await response.text()}`);
		return (await response.json()) as { version: string; notes: string };
	}

	async #json<T>(path: string, body?: unknown): Promise<T> {
		const response = await fetch(`${this.base}${path}`, {
			method: body === undefined ? 'GET' : 'POST',
			headers: body === undefined ? undefined : { 'content-type': 'application/json' },
			body: body === undefined ? undefined : JSON.stringify(body)
		});
		if (!response.ok) throw new Error(`${path}: HTTP ${response.status} ${await response.text()}`);
		return (await response.json()) as T;
	}
}
