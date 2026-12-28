/**
 * Multi-zone game client: one authoritative connection (the zone that owns
 * the player) plus observer connections to neighbouring zones, merged into
 * one rendered world tagged by zone. Follows Handoff messages by connecting
 * to the target zone with the transfer ticket and swapping authority without
 * blanking the rendered world.
 */
import {
	GameConnection,
	type GameCloseInfo,
	type GameConnectionOptions,
	type GameReconnectOptions,
	type GameScheduler,
	type GameSocketFactory,
	type GameTicketSource,
	defaultScheduler
} from './connection.js';
import { Emitter } from './emitter.js';
import type {
	DeltaMessage,
	ErrorMessage,
	EventMessage,
	FreezeMessage,
	HandoffMessage,
	KickMessage,
	ResumeMessage,
	WelcomeMessage,
	WorldPoint
} from './messages.js';
import { AdaptiveDelay, type AdaptiveDelayOptions } from './pacing.js';
import { Predictor, type Correction, type PredictorOptions } from './prediction.js';
import {
	EntityReplica,
	type EntityFields,
	type InterpolationPolicy,
	type ReplicaEntity
} from './replica.js';

export type ZoneRole = 'authority' | 'observer' | 'retired';

/** One zone known to the client. */
export type GameZoneView = Readonly<{
	zoneId: string;
	role: ZoneRole;
	connection: GameConnection;
	replica: EntityReplica;
}>;

export type RenderedEntity = Readonly<{
	/** `${zoneId}:${id}` — entity ids are only unique within a zone. */
	key: string;
	zoneId: string;
	id: number;
	kind: number;
	kindName: string;
	fields: EntityFields;
	/** From the authoritative zone (vs. observed neighbour / retired). */
	authoritative: boolean;
	/** The locally controlled, predicted entity. */
	predicted: boolean;
	stale: boolean;
}>;

export type ControlledEntityResolver = (
	context: Readonly<{ zoneId: string; welcome: WelcomeMessage; replica: EntityReplica }>
) => number | undefined;

export type GamePredictionOptions<TInput> = PredictorOptions<TInput> &
	Readonly<{
		/**
		 * Encode an input to its game-defined payload bytes. `context`
		 * carries the interpolation delay / view tick the player is looking
		 * at, for server-side lag compensation.
		 */
		encodeInput(input: TInput, context: GameInputContext): Uint8Array;
		/**
		 * Which entity the player controls in a zone. Re-evaluated on every
		 * authoritative Delta until it returns an id; `setControlledEntity`
		 * overrides it (e.g. from a game Event).
		 */
		controlledEntity?: ControlledEntityResolver;
		/**
		 * Continue the controlled entity's prediction through a handoff: its
		 * fields re-expressed in the target zone's frame (e.g. a
		 * cell offset when positions are zone-local), or undefined to hold
		 * it still as before. When given, inputs sampled while the handoff
		 * is in flight are predicted (with the target's frame) and sent to
		 * the target once it welcomes the player, and the switch to the
		 * target's own state is eased instead of snapped: the handoff's
		 * latency is hidden.
		 */
		handoffFrame?: (fields: EntityFields, from: string, to: string) => EntityFields | undefined;
		/**
		 * Start from the last drawn pose (default) or the simulation endpoint
		 * ('predicted'). For translated zone coordinates, 'interpolated' takes
		 * the endpoint and keeps drawing the in-progress step during transfer.
		 * With smoothSteps disabled it behaves like 'predicted'.
		 */
		handoffPose?: 'drawn' | 'predicted' | 'interpolated';
		/**
		 * Unacknowledged inputs the client runs ahead of the room, also
		 * across a handoff (default 256). At the limit `sendInput` does
		 * nothing, so the entity stands still until the room catches up.
		 * Set it to the host's input capacity: the room drops what is over
		 * that, and the entity would be thrown back by as much.
		 */
		maxPending?: number;
		/**
		 * Draw each predicted step as motion over its input interval
		 * (fixed-timestep interpolation; default true). The controlled
		 * entity is then drawn up to one input interval behind its
		 * prediction, but moves smoothly on a display faster than the tick
		 * rate instead of in tick-sized hops against a smooth camera. False
		 * draws the prediction itself, the instant it is made.
		 */
		smoothSteps?: boolean;
	}>;

/** What the player sees when an input is sampled (lag compensation). */
export type GameInputContext = Readonly<{
	zoneId: string;
	/** Render delay behind the server clock (ms). */
	interpolationDelayMs: number;
	/** Server tick of the interpolated world being rendered. */
	viewTick: number;
	/** Estimated current server tick (also sent as Input.client_tick). */
	clientTick: number;
}>;

export type GameClientOptions<TInput> = Readonly<{
	/** WebSocket URL for a zone, e.g. `(z) => \`wss://game.example/zones/${z}\``. */
	url: (zoneId: string) => string;
	/** Fresh player ticket for a zone (joins and post-grace rejoins). */
	ticket: GameTicketSource;
	/** Observer ticket for a zone. Defaults to `ticket` with `role: 'observer'`. */
	observerTicket?: GameTicketSource;
	contentVersion?: string;
	capabilities?: number;
	socket?: GameSocketFactory;
	scheduler?: GameScheduler;
	reconnect?: false | GameReconnectOptions;
	pingIntervalMs?: number;
	/**
	 * Render delay behind the server clock: a fixed number of ms, or a
	 * function of the zone. Default: adaptive per zone (`AdaptiveDelay`,
	 * `rtt / 2 + 2 patch intervals + 2 × jitter`, slewed slowly, tuned with
	 * `adaptiveDelay`), because the clock estimates the server's present and
	 * a fixed delay below the one-way latency renders states not yet received.
	 */
	interpolationDelayMs?: number | ((zone: GameZoneView) => number);
	/** Tuning of the default adaptive interpolation delay. */
	adaptiveDelay?: AdaptiveDelayOptions;
	/** Render the controlled entity predicted (default true); see `setPredictionEnabled`. */
	predictionEnabled?: boolean;
	interpolation?: InterpolationPolicy;
	staleGraceMs?: number;
	historyMs?: number;
	prediction?: GamePredictionOptions<TInput>;
	/** Give up on a handoff target without a Welcome after this long (default 10000 ms). */
	handoffTimeoutMs?: number;
	/** On refusal, return the transfer ticket (native default) or request fresh admission to the source (celld). */
	handoffRecovery?: 'return' | 'rejoin-source';
	/** Called on content reload requests from any zone (see GameConnection). */
	reloadContent?: GameConnectionOptions['reloadContent'];
	/** After a handoff, keep the previous zone rendered this long once the target delivered its first Delta. Default 500 ms. */
	handoffRetainMs?: number;
	/** Default input dt (ms) when `sendInput` omits it. Default: 1000 / tickRate. */
	inputDtMs?: number;
	onListenerError?: (error: unknown) => void;
}>;

/** One transfer attempt. Durations are local, measured from starting the connection. */
export type HandoffMetrics = Readonly<{
	from: string;
	to: string;
	stage: 'target' | 'return';
	outcome: 'complete' | 'forwarded' | 'failed';
	welcomeMs?: number;
	durationMs: number;
	replayedInputs: number;
	reason?: string;
}>;

export type GameClientEvents = {
	handoffMetrics: [HandoffMetrics];
	authority: [string, WelcomeMessage];
	welcome: [string, WelcomeMessage];
	delta: [string, DeltaMessage];
	event: [string, EventMessage];
	freeze: [string, FreezeMessage];
	resume: [string, ResumeMessage];
	kick: [string, KickMessage];
	error: [string, ErrorMessage];
	handoff: [{ from: string; to: string; message: HandoffMessage }];
	handoffComplete: [{ from: string; to: string }];
	handoffFailed: [{ from: string; to: string; stage: 'target' | 'return'; reason: string }];
	reloadRequired: [string, import('./connection.js').GameReloadRequest];
	correction: [Correction];
	zoneClosed: [string, GameCloseInfo];
};

/** A queue is what waits through this many Deltas, not a burst or a late Delta. */
const WAITS = 20;

type Zone = {
	zoneId: string;
	role: ZoneRole;
	connection: GameConnection;
	replica: EntityReplica;
	offs: (() => void)[];
	firstDeltaSeen: boolean;
	dropTimer?: unknown;
	handoff?: {
		from: string;
		to: string;
		stage: HandoffMetrics['stage'];
		started: number;
		welcomeMs?: number;
		replayedInputs: number;
	};
};

export class GameClient<TInput = unknown> {
	readonly #options: GameClientOptions<TInput>;
	readonly #scheduler: GameScheduler;
	readonly #emitter: Emitter<GameClientEvents>;
	readonly #zones = new Map<string, Zone>();
	readonly #retired = new Map<string, Zone>();
	/** Connections superseded by a new one sharing their replica; not rendered. */
	readonly #priors = new Set<Zone>();
	readonly #predictor: Predictor<TInput> | undefined;
	#authority: Zone | undefined;
	#controlledOverride: number | undefined;
	/** Last rendered controlled entity (held through a handoff). */
	#lastControlled: RenderedEntity | undefined;
	/**
	 * Handoff in flight: the controlled entity is drawn frozen at its last
	 * predicted state until the target zone binds it, instead of the source
	 * zone's interpolated (older) copy.
	 */
	#handoffBridge: RenderedEntity | undefined;
	/** Several source replicas can still be visible during a fast crossing. */
	readonly #handedOff = new WeakMap<EntityReplica, number>();
	/** Waiting inputs at each of the last Deltas (`waitingInputs`). */
	readonly #waits: number[] = [];
	/** Inputs cross independently of whether an avatar is available to draw. */
	#carry:
		| {
				zoneId: string;
				pose?: RenderedEntity;
				motion?: Predictor<TInput>;
				unsent: { input: TInput; dtMs: number }[];
			}
		| undefined;
	#closed = false;
	/** The player's world position (`setPosition`): observed zones focus on it. */
	#position: WorldPoint | undefined;
	#contentVersion: string;
	#predictionEnabled: boolean;
	/** Adaptive delay per zone, keyed by the replica (shared across a zone's connections). */
	readonly #delays = new WeakMap<EntityReplica, AdaptiveDelay>();

	constructor(options: GameClientOptions<TInput>) {
		this.#options = options;
		this.#contentVersion = options.contentVersion ?? '';
		this.#scheduler = options.scheduler ?? defaultScheduler;
		this.#emitter = new Emitter(options.onListenerError);
		this.#predictor =
			options.prediction === undefined ? undefined : new Predictor(options.prediction);
		this.#predictionEnabled = options.predictionEnabled ?? true;
	}

	/** Whether `render` shows the controlled entity at its predicted state. */
	get predictionEnabled(): boolean {
		return this.#predictionEnabled;
	}

	/**
	 * Toggle prediction at runtime. Off, the controlled entity is rendered
	 * like every other entity (interpolated, one RTT + delay behind the
	 * keys). Inputs keep being recorded and reconciled either way, so
	 * switching back on is seamless.
	 */
	setPredictionEnabled(enabled: boolean): void {
		this.#predictionEnabled = enabled;
	}

	on<K extends keyof GameClientEvents>(
		type: K,
		listener: (...args: GameClientEvents[K]) => void
	): () => void {
		return this.#emitter.on(type, listener);
	}

	/**
	 * Content version this client runs: `options.contentVersion`, then the
	 * version the authoritative connection presented after a reload, or the
	 * one set with `setContentVersion`. Every new connection (handoff
	 * target, observer, rejoin) presents it in Hello.
	 */
	get contentVersion(): string {
		return this.#contentVersion;
	}

	/**
	 * The app patched its content live to `version` (no reload round-trip):
	 * present it on every new connection and on reconnects of the current
	 * ones.
	 */
	setContentVersion(version: string): void {
		this.#contentVersion = version;
		for (const zone of [...this.#zones.values(), ...this.#retired.values(), ...this.#priors]) {
			zone.connection.setContentVersion(version);
		}
	}

	/** The authoritative zone, if any. */
	get authority(): GameZoneView | undefined {
		return this.#authority;
	}

	get predictor(): Predictor<TInput> | undefined {
		return this.#predictor;
	}

	/** Commands awaiting acknowledgement, including those carried into a new zone before Welcome. */
	get pendingInputCount(): number {
		return (this.#predictor?.pending.length ?? 0) + (this.#carry?.unsent.length ?? 0);
	}

	/**
	 * Inputs that wait in the authority's queue: the unacknowledged ones that
	 * the round trip does not explain, at the least over the last Deltas.
	 */
	get waitingInputs(): number {
		return this.#waits.length < WAITS ? 0 : Math.min(...this.#waits);
	}

	/** Simulation pose in the authority's frame, including while awaiting its first Delta. */
	predicted(): EntityFields | undefined {
		return this.#predictor?.predicted() ?? this.#carry?.pose?.fields;
	}

	/** Every zone currently rendered (authority, observers, retired). */
	zones(): GameZoneView[] {
		return [...this.#zones.values(), ...this.#retired.values()];
	}

	zone(zoneId: string): GameZoneView | undefined {
		return this.#zones.get(zoneId) ?? this.#retired.get(zoneId);
	}

	/** Join `zoneId` as the player's authoritative zone. */
	connect(zoneId: string, initialTicket?: string): Promise<WelcomeMessage> {
		this.#assertOpen();
		const previous = this.#authority;
		if (previous?.zoneId === zoneId) return previous.connection.connect();
		this.#carry = undefined;
		this.#handoffBridge = undefined;
		this.#lastControlled = undefined;
		this.#predictor?.bind(undefined);
		const zone = this.#adopt(zoneId, 'authority', initialTicket);
		this.#authority = zone;
		if (previous !== undefined) this.#retire(previous, false);
		return zone.connection.connect();
	}

	/**
	 * Observe a neighbouring zone (read-only; merged into `render`). With
	 * `near` the observer says it is near the zone (celld zones: with a
	 * ticket that grants `wake` it wakes the zone and keeps it awake; see
	 * `setNear`).
	 */
	observe(zoneId: string, options: { near?: boolean } = {}): Promise<WelcomeMessage> {
		this.#assertOpen();
		const existing = this.#zones.get(zoneId);
		if (existing !== undefined) {
			if (options.near !== undefined && existing.role === 'observer') existing.connection.setNear(options.near);
			return existing.connection.connect();
		}
		return this.#adopt(zoneId, 'observer', undefined, options.near).connection.connect();
	}

	/**
	 * Say whether an observed zone is near (keep it awake) or not (a passive
	 * watcher), without reconnecting. No-op for zones not observed.
	 */
	setNear(zoneId: string, near: boolean): void {
		const zone = this.#zones.get(zoneId);
		if (zone?.role === 'observer') zone.connection.setNear(near);
	}

	/**
	 * Where the player is: world coordinates, or local to `zoneId` (its own
	 * zone, converted with that zone's Welcome `origin`). Every observed
	 * zone that declares its origin (`Zone::origin`) is then told where the
	 * player is in its own coordinates (`Focus`), now and after each
	 * (re)connect, so each neighbour sends what the player's view covers
	 * there. Call it every frame or tick; connections throttle it. Ignored
	 * while `zoneId`'s origin is unknown. Zones without an origin are
	 * focused by hand (`setFocus`).
	 */
	setPosition(x: number, y: number, zoneId?: string): void {
		if (!Number.isFinite(x) || !Number.isFinite(y)) return;
		let at: WorldPoint = { x, y };
		if (zoneId !== undefined) {
			const origin = this.zone(zoneId)?.connection.welcome?.origin;
			if (origin === undefined) return;
			at = { x: origin.x + x, y: origin.y + y };
		}
		this.#position = at;
		for (const zone of this.#zones.values()) this.#focus(zone);
	}

	/** The player's last world position (`setPosition`). */
	get position(): WorldPoint | undefined {
		return this.#position;
	}

	/** An observed, placed zone looks at the player's position. */
	#focus(zone: Zone): void {
		const at = this.#position;
		const origin = zone.connection.welcome?.origin;
		if (zone.role !== 'observer' || at === undefined || origin === undefined) return;
		zone.connection.setFocus(at.x - origin.x, at.y - origin.y);
	}

	/**
	 * Tell an observed zone where this client is looking, in that zone's
	 * local coordinates (`GameConnection.setFocus`), for zones that do not
	 * declare an origin or odd cases (prefer `setPosition`). No-op for zones
	 * not observed.
	 */
	setFocus(zoneId: string, x: number, y: number): void {
		const zone = this.#zones.get(zoneId);
		if (zone?.role === 'observer') zone.connection.setFocus(x, y);
	}

	/** Stop observing a zone. */
	unobserve(zoneId: string): void {
		const zone = this.#zones.get(zoneId);
		if (zone === undefined || zone.role !== 'observer') return;
		this.#drop(zone);
	}

	/** Override which entity is controlled (e.g. announced by a game Event). */
	setControlledEntity(id: number | undefined): void {
		this.#controlledOverride = id;
		this.#bindControlled(true);
		this.#settleBridge();
	}

	/**
	 * Send an input on the authoritative connection and apply it to the
	 * prediction. Returns the sequence number, or undefined if not sent
	 * (yet: a handoff keeps it for the target) or at `maxPending`.
	 */
	sendInput(input: TInput, dtMs?: number): number | undefined {
		const authority = this.#authority;
		const prediction = this.#options.prediction;
		if (authority === undefined || prediction === undefined) return undefined;
		if (this.pendingInputCount >= (prediction.maxPending ?? 256)) return undefined;
		const connection = authority.connection;
		const tickRate = connection.welcome?.tickRate || 30;
		const dt = dtMs ?? this.#options.inputDtMs ?? 1000 / tickRate;
		const carry = this.#carry;
		if (carry !== undefined) {
			// Handoff in flight: keep predicting what is drawn.
			if (carry.pose !== undefined) {
				carry.motion?.advance(input, dt, this.#scheduler.now());
				const fields = carry.motion?.predicted() ?? this.#predictor!.step(carry.pose.fields, input, dt);
				carry.pose = { ...carry.pose, fields };
			}
			if (!connection.canSendInput()) {
				carry.unsent.push({ input, dtMs: dt });
				return undefined;
			}
		}
		return this.#send(authority, input, dt);
	}

	#send(authority: Zone, input: TInput, dtMs: number): number | undefined {
		const connection = authority.connection;
		if (!connection.canSendInput()) return undefined;
		const context = this.inputContext(authority)!;
		const seq = connection.sendInput(this.#options.prediction!.encodeInput(input, context), context.clientTick);
		if (seq === undefined) return undefined;
		const smooth = this.#options.prediction!.smoothSteps !== false;
		this.#predictor!.record(seq, input, dtMs, smooth ? this.#scheduler.now() : undefined);
		return seq;
	}

	/** Interpolation delay and view tick for inputs sampled now. */
	inputContext(zone: GameZoneView | undefined = this.#authority): GameInputContext | undefined {
		if (zone === undefined) return undefined;
		const delay = this.interpolationDelay(zone);
		const serverNow = zone.connection.serverNow();
		return {
			zoneId: zone.zoneId,
			interpolationDelayMs: delay,
			viewTick: zone.connection.tickAt(serverNow - delay),
			clientTick: zone.connection.tickAt(serverNow)
		};
	}

	/** Send raw input bytes (no prediction). */
	sendRawInput(payload: Uint8Array): number | undefined {
		return this.#authority?.connection.sendInput(payload);
	}

	/** Render delay in effect for a zone. */
	interpolationDelay(zone: GameZoneView): number {
		const configured = this.#options.interpolationDelayMs;
		if (typeof configured === 'number') return configured;
		if (typeof configured === 'function') return configured(zone);
		return this.adaptiveDelay(zone)!.sample(zone, this.#scheduler.now());
	}

	/**
	 * The adaptive delay controller of a zone (undefined when a fixed
	 * `interpolationDelayMs` is configured): `value`, `target(zone)`,
	 * `settled(zone)` for HUDs and tests.
	 */
	adaptiveDelay(zone: GameZoneView): AdaptiveDelay | undefined {
		if (this.#options.interpolationDelayMs !== undefined) return undefined;
		let delay = this.#delays.get(zone.replica);
		if (delay === undefined) {
			delay = new AdaptiveDelay(this.#options.adaptiveDelay);
			this.#delays.set(zone.replica, delay);
		}
		return delay;
	}

	/**
	 * The merged world to draw now: every zone sampled at its own
	 * `serverNow - interpolationDelay`, the controlled entity at its predicted
	 * (present) state with correction smoothing (and, with `smoothSteps`,
	 * partway through its last step).
	 */
	render(): RenderedEntity[] {
		const out: RenderedEntity[] = [];
		const now = this.#scheduler.now();
		const predictor = this.#predictor;
		const controlled =
			this.#predictionEnabled && predictor?.active === true && this.#authority !== undefined
				? predictor.entityId
				: undefined;
		let mine: RenderedEntity | undefined;
		for (const zone of this.zones()) {
			const delay = this.interpolationDelay(zone);
			zone.replica.interpolationDelayMs = delay;
			const renderTime = zone.connection.serverNow() - delay;
			const authoritative = zone === this.#authority;
			for (const entity of zone.replica.sample(renderTime)) {
				if (this.#predictionEnabled && entity.id === this.#handedOff.get(zone.replica)) continue;
				const isControlled = authoritative && entity.id === controlled && !entity.stale;
				const item = rendered(
					zone.zoneId,
					entity,
					authoritative,
					isControlled,
					isControlled ? predictor!.current(now) : undefined
				);
				if (item.predicted) mine = item;
				out.push(item);
			}
		}
		const bridge = this.#carry?.pose ?? this.#handoffBridge;
		if (this.#predictionEnabled && bridge !== undefined) {
			const fields = this.#carry?.motion?.current(now);
			out.push(fields === undefined ? bridge : { ...bridge, fields });
		}
		this.#lastControlled = mine;
		return out;
	}

	/** Close every connection (graceful Leave on the authority). */
	close(): void {
		if (this.#closed) return;
		this.#closed = true;
		for (const zone of [...this.#zones.values(), ...this.#retired.values(), ...this.#priors]) {
			this.#drop(zone);
		}
		this.#authority = undefined;
		this.#predictor?.bind(undefined);
		this.#carry = undefined;
		this.#handoffBridge = undefined;
	}

	#assertOpen(): void {
		if (this.#closed) throw new Error('GameClient is closed');
	}

	#connectionOptions(
		zoneId: string,
		role: 'authority' | 'observer',
		initialTicket?: string,
		near?: boolean
	): GameConnectionOptions {
		const o = this.#options;
		const observerTicket: GameTicketSource =
			o.observerTicket ?? ((request) => o.ticket({ ...request, role: 'observer' }));
		return {
			url: o.url(zoneId),
			zoneId,
			role: role === 'authority' ? 'player' : 'observer',
			near: role === 'observer' && near === true,
			ticket: role === 'authority' ? o.ticket : observerTicket,
			initialTicket,
			contentVersion: this.#contentVersion,
			capabilities: o.capabilities,
			socket: o.socket,
			scheduler: this.#scheduler,
			reconnect: o.reconnect,
			pingIntervalMs: o.pingIntervalMs,
			reloadContent: o.reloadContent,
			onListenerError: o.onListenerError
		};
	}

	/**
	 * Create the zone entry for `zoneId` in `role`. An existing view of the
	 * same zone (observer, or retired after a handoff) hands its replica over
	 * so already-rendered entities continue without a gap.
	 */
	#adopt(zoneId: string, role: 'authority' | 'observer', initialTicket?: string, near?: boolean): Zone {
		const prior = this.#zones.get(zoneId) ?? this.#retired.get(zoneId);
		const replica =
			prior?.replica ??
			new EntityReplica({
				interpolation: this.#options.interpolation,
				staleGraceMs: this.#options.staleGraceMs,
				historyMs: this.#options.historyMs
			});
		const connection = new GameConnection(this.#connectionOptions(zoneId, role, initialTicket, near));
		const zone: Zone = { zoneId, role, connection, replica, offs: [], firstDeltaSeen: false };
		if (prior !== undefined) {
			// Keep the previous feed until admission settles. If the new
			// connection fails before Welcome, a near observer would otherwise
			// keep the room awake until the entire client closed.
			this.#zones.delete(zoneId);
			this.#retired.delete(zoneId);
			if (prior.dropTimer !== undefined) this.#scheduler.clearTimeout(prior.dropTimer);
			const release = () => {
				offWelcome();
				offClose();
				this.#closeConnection(prior);
			};
			const offWelcome = connection.on('welcome', release);
			const offClose = connection.on('close', release);
			prior.role = 'retired';
			this.#priors.add(prior);
		}
		this.#zones.set(zoneId, zone);
		this.#wire(zone);
		return zone;
	}

	#wire(zone: Zone): void {
		const c = zone.connection;
		zone.offs.push(
			c.on('welcome', (welcome) => {
				// A reload (Kick(RELOAD) / VERSION_MISMATCH) changed what this
				// connection presents: later connections must present it too.
				if (zone === this.#authority && c.contentVersion !== this.#contentVersion) {
					this.setContentVersion(c.contentVersion);
				}
				// Welcome leaves stale entities visible. A fast round trip
				// must keep hiding the old avatar until it is recreated.
				if (zone === this.#authority && this.#handoffBridge === undefined) this.#handedOff.delete(zone.replica);
				zone.replica.reset(welcome.schema, c.serverNow());
				zone.replica.interpolationDelayMs = this.interpolationDelay(zone);
				zone.firstDeltaSeen = false;
				if (zone === this.#authority) {
					this.#predictor?.resetSession();
					this.#bindControlled(true);
					// Replay before authority listeners can submit newer inputs.
					const attempt = zone.handoff;
					if (attempt !== undefined && attempt.welcomeMs === undefined) {
						attempt.welcomeMs = this.#scheduler.now() - attempt.started;
						if (this.#carry?.zoneId === zone.zoneId) {
							for (const { input, dtMs } of this.#carry.unsent.splice(0)) {
								if (this.#send(zone, input, dtMs) !== undefined) attempt.replayedInputs++;
							}
						}
					}
					this.#emitter.emit('authority', zone.zoneId, welcome);
				}
				this.#focus(zone);
				this.#emitter.emit('welcome', zone.zoneId, welcome);
			}),
			c.on('delta', (delta) => this.#onDelta(zone, delta)),
			c.on('event', (event) => this.#emitter.emit('event', zone.zoneId, event)),
			c.on('freeze', (m) => this.#emitter.emit('freeze', zone.zoneId, m)),
			c.on('resume', (m) => this.#emitter.emit('resume', zone.zoneId, m)),
			c.on('kick', (m) => this.#emitter.emit('kick', zone.zoneId, m)),
			c.on('error', (m) => this.#emitter.emit('error', zone.zoneId, m)),
			c.on('handoff', (m) => this.#onHandoff(zone, m)),
			c.on('reloadRequired', (r) => this.#emitter.emit('reloadRequired', zone.zoneId, r)),
			c.on('close', (info) => {
				if (zone === this.#authority) {
					this.#carry = undefined;
					this.#handoffBridge = undefined;
					this.#predictor?.bind(undefined);
				}
				if (zone === this.#authority && zone.handoff?.welcomeMs !== undefined) {
					this.#finishHandoff(zone, 'failed', `closed before first delta: ${info.reason}`);
				}
				this.#emitter.emit('zoneClosed', zone.zoneId, info);
			})
		);
	}

	#onDelta(zone: Zone, delta: DeltaMessage): void {
		zone.replica.applyDelta(delta, zone.connection.tickTime(delta.serverTick));
		const prior = this.#handedOff.get(zone.replica);
		if (zone.role !== 'retired' && prior !== undefined && zone.replica.has(prior)) {
			this.#handedOff.delete(zone.replica);
		}
		if (!zone.firstDeltaSeen) {
			zone.firstDeltaSeen = true;
			if (zone === this.#authority) this.#scheduleRetiredDrop();
		}
		if (zone === this.#authority && this.#predictor !== undefined) {
			this.#bindControlled(false);
			const id = this.#predictor.entityId;
			const entity = id === undefined ? undefined : zone.replica.get(id);
			if (entity !== undefined && !this.#predictor.active) {
				this.#predictor.bind(id, zone.replica.schema?.byId.get(entity.kind), entity.fields, delta.ackSeq);
			}
			// Ack even before an Event tells us which avatar to bind.
			const correction = this.#predictor.reconcile(delta.ackSeq, entity?.fields, this.#scheduler.now());
			this.#settleBridge();
			this.#noteWaits(zone.connection);
			if (correction !== undefined && Object.keys(correction.resolved).length > 0) {
				this.#emitter.emit('correction', correction);
			}
		}
		this.#emitter.emit('delta', zone.zoneId, delta);
		if (zone === this.#authority) this.#finishHandoff(zone, 'complete');
	}

	#noteWaits({ clock, welcome }: GameConnection): void {
		// The last round trip: the smoothed one is slow to notice a longer way.
		const rtt = clock.samples.at(-1)?.rtt;
		if (rtt === undefined) {
			// A new connection: what waited at the last one says nothing here.
			this.#waits.length = 0;
			return;
		}
		const underWay = Math.ceil((rtt * (welcome?.tickRate || 30)) / 1000);
		this.#waits.push(Math.max(0, this.pendingInputCount - underWay));
		if (this.#waits.length > WAITS) this.#waits.shift();
	}

	/** The first usable pose may arrive via either a Delta or setControlledEntity. */
	#settleBridge(): void {
		if (!this.#predictor?.active) return;
		const pose = this.#carry?.pose;
		if (pose !== undefined) this.#predictor.easeFrom(pose.fields, this.#scheduler.now(), this.#carry?.motion);
		this.#carry = undefined;
		this.#handoffBridge = undefined;
	}

	#bindControlled(force: boolean): void {
		const predictor = this.#predictor;
		const authority = this.#authority;
		if (predictor === undefined || authority === undefined) return;
		const welcome = authority.connection.welcome;
		let id = this.#controlledOverride;
		if (id === undefined && welcome !== undefined) {
			id = this.#options.prediction?.controlledEntity?.({
				zoneId: authority.zoneId,
				welcome,
				replica: authority.replica
			});
		}
		if (!force && id === predictor.entityId) return;
		const entity = id === undefined ? undefined : authority.replica.get(id);
		predictor.bind(
			id,
			entity === undefined ? undefined : authority.replica.schema?.byId.get(entity.kind),
			entity?.fields
		);
	}

	#onHandoff(zone: Zone, message: HandoffMessage): void {
		if (zone !== this.#authority) return;
		this.#finishHandoff(zone, 'forwarded');
		const from = zone.zoneId;
		const to = message.targetZone;
		this.#emitter.emit('handoff', { from, to, message });
		if (this.#authority !== zone) return;
		const prediction = this.#options.prediction;
		const id = this.#predictor?.entityId;
		const entity = id === undefined ? undefined : zone.replica.get(id);
		const fields = this.#predictor?.predicted();
		// A second handoff can arrive before a frame, or even before this
		// zone's first Delta. In that case rebase the previous bridge again.
		const simulated = entity !== undefined && fields !== undefined
			? rendered(from, entity, true, true, fields)
			: this.#carry?.pose;
		const drawn = this.#lastControlled?.id === id ? this.#lastControlled : undefined;
		const sourceMotion = this.#carry?.motion ?? this.#predictor;
		const endpoint = prediction?.handoffPose === 'predicted' || prediction?.handoffPose === 'interpolated';
		const last = endpoint ? simulated ?? drawn : drawn ?? simulated;
		this.#lastControlled = undefined;
		if (id !== undefined) this.#handedOff.set(zone.replica, id);
		if (last !== undefined) this.#handoffBridge = { ...last, stale: false };
		this.#carry = undefined;
		if (prediction?.handoffFrame !== undefined) {
			const next = last && prediction.handoffFrame(last.fields, from, to);
			// Returning undefined explicitly opts out for this crossing.
			if (last === undefined || next !== undefined) {
				const pose = last && {
					...last, key: `${to}:${last.id}`, zoneId: to, stale: false,
					fields: { ...last.fields, ...next }
				};
				const unsent = (this.#predictor?.pending ?? [])
					.filter((p) => p.seq > message.ackSeq)
					.map(({ input, dtMs }) => ({ input, dtMs }));
				const motion = pose !== undefined && prediction.handoffPose === 'interpolated' && prediction.smoothSteps !== false
					? sourceMotion?.translated(pose.fields)
					: undefined;
				this.#carry = { zoneId: to, pose, motion, unsent };
			}
		}
		this.#controlledOverride = undefined;
		this.#predictor?.bind(undefined);
		// Keep rendering the old zone until the new authority has content.
		this.#retire(zone, true);
		this.#attemptHandoff(from, to, message.transferTicket, 'target');
	}

	#finishHandoff(zone: Zone, outcome: HandoffMetrics['outcome'], reason?: string): void {
		if (zone.handoff === undefined) return;
		const { started, ...attempt } = zone.handoff;
		zone.handoff = undefined;
		const durationMs = this.#scheduler.now() - started;
		this.#emitter.emit('handoffMetrics', { ...attempt, outcome, durationMs, reason });
		if (outcome === 'complete') {
			this.#emitter.emit('handoffComplete', { from: attempt.from, to: zone.zoneId });
		}
	}

	/** Native servers accept a return ticket. celld only redeems it at the destination. */
	#attemptHandoff(from: string, to: string, ticket: string, stage: 'target' | 'return'): void {
		const zoneId = stage === 'target' ? to : from;
		const started = this.#scheduler.now();
		const target = this.#adopt(zoneId, 'authority', ticket);
		target.handoff = { from, to, stage, started, replayedInputs: 0 };
		this.#authority = target;
		const connection = target.connection;
		let done = false;
		const offs: (() => void)[] = [];
		const finish = () => {
			done = true;
			this.#scheduler.clearTimeout(timer);
			for (const off of offs) off();
		};
		const fail = (reason: string) => {
			if (done) return;
			finish();
			if (this.#closed || this.#authority !== target) return;
			this.#finishHandoff(target, 'failed', reason);
			this.#emitter.emit('handoffFailed', { from, to, stage, reason });
			if (this.#closed || this.#authority !== target) return;
			this.#handoffBridge = undefined;
			this.#carry = undefined;
			connection.close({ leave: false });
			if (this.#closed || this.#authority !== target) return;
			// Keep the zone's replica rendering while the next attempt runs.
			this.#retire(target, true);
			if (stage === 'target' && this.#options.handoffRecovery !== 'rejoin-source') {
				this.#attemptHandoff(from, to, ticket, 'return');
			} else {
				this.#authority = this.#adopt(from, 'authority');
				void this.#authority.connection.connect().catch(() => undefined);
			}
		};
		const timer = this.#scheduler.setTimeout(
			() => fail('timeout'),
			this.#options.handoffTimeoutMs ?? 10_000
		);
		target.offs.push(finish);
		offs.push(
			connection.on('welcome', finish),
			connection.on('error', (error) => {
				if (connection.welcome === undefined) fail(`error ${error.code}: ${error.message}`);
			}),
			connection.on('close', (info) => fail(`closed: ${info.reason}`))
		);
		void connection.connect().catch(() => undefined);
	}

	#retire(zone: Zone, keepRendering: boolean): void {
		if (this.#zones.get(zone.zoneId) === zone) this.#zones.delete(zone.zoneId);
		if (!keepRendering) {
			this.#drop(zone);
			return;
		}
		zone.role = 'retired';
		this.#retired.set(zone.zoneId, zone);
		if (this.#authority?.firstDeltaSeen) this.#scheduleRetiredDrop();
	}

	#scheduleRetiredDrop(): void {
		const retain = this.#options.handoffRetainMs ?? 500;
		for (const zone of this.#retired.values()) {
			if (zone.dropTimer !== undefined) continue;
			zone.dropTimer = this.#scheduler.setTimeout(() => {
				zone.dropTimer = undefined;
				if (this.#retired.get(zone.zoneId) === zone) this.#drop(zone);
			}, retain);
		}
	}

	#closeConnection(zone: Zone): void {
		for (const off of zone.offs) off();
		zone.offs = [];
		zone.connection.close({ leave: zone.role !== 'retired' });
		this.#priors.delete(zone);
		if (this.#retired.get(zone.zoneId) === zone) this.#retired.delete(zone.zoneId);
	}

	#drop(zone: Zone): void {
		if (zone.dropTimer !== undefined) this.#scheduler.clearTimeout(zone.dropTimer);
		this.#closeConnection(zone);
		if (this.#zones.get(zone.zoneId) === zone) this.#zones.delete(zone.zoneId);
	}
}

function rendered(
	zoneId: string,
	entity: ReplicaEntity,
	authoritative: boolean,
	predicted: boolean,
	predictedFields: EntityFields | undefined
): RenderedEntity {
	return {
		key: `${zoneId}:${entity.id}`,
		zoneId,
		id: entity.id,
		kind: entity.kind,
		kindName: entity.kindName,
		fields: predictedFields === undefined ? entity.fields : { ...entity.fields, ...predictedFields },
		authoritative,
		predicted: predicted && predictedFields !== undefined,
		stale: entity.stale
	};
}
