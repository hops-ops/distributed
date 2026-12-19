/** Game-defined readiness for one arrival, measured with a monotonic clock. */
export type PlayableArrivalMetrics<Gate extends string, Kind extends string = string> = Readonly<{
	id: number;
	kind: Kind;
	destination?: string;
	status: 'pending' | 'playable' | 'cancelled';
	startedAt: number;
	/** Times, in the same clock as startedAt, at which the currently ready gates were reached. */
	readyAt: Readonly<Partial<Record<Gate, number>>>;
	/** The first completed frame for which every gate was ready. */
	renderedAt?: number;
	firstPlayableMs?: number;
}>;

/**
 * Measures a game's first playable frame independently of transport and rendering.
 * Each begin returns a new attempt id. Pass it through asynchronous work so
 * completion from an earlier destination cannot satisfy the current attempt.
 * Report rendered only after completing a frame with the required content;
 * changing the last readiness gate alone never records playability.
 */
export class PlayableArrival<Gate extends string, Kind extends string = string> {
	readonly #gates: ReadonlySet<Gate>;
	readonly #now: () => number;
	#lastTime = -Infinity;
	#id = 0;
	#attempt?: Omit<PlayableArrivalMetrics<Gate, Kind>, 'readyAt'>;
	#readyAt = new Map<Gate, number>();

	constructor(requiredGates: readonly Gate[], now: () => number = () => performance.now()) {
		this.#gates = new Set(requiredGates);
		this.#now = now;
	}

	begin(kind: Kind, destination?: string): number {
		this.#readyAt.clear();
		this.#attempt = { id: ++this.#id, kind, destination, status: 'pending', startedAt: this.#time() };
		return this.#id;
	}

	setReady(attempt: number, gate: Gate, ready = true): void {
		if (!this.#pending(attempt) || !this.#gates.has(gate)) return;
		if (!ready) this.#readyAt.delete(gate);
		else if (!this.#readyAt.has(gate)) this.#readyAt.set(gate, this.#time());
	}

	rendered(attempt: number): void {
		const pending = this.#attempt;
		if (pending === undefined || !this.#pending(attempt) || this.#readyAt.size !== this.#gates.size) return;
		const renderedAt = this.#time();
		this.#attempt = { ...pending, status: 'playable', renderedAt, firstPlayableMs: renderedAt - pending.startedAt };
	}

	cancel(attempt: number): void {
		if (this.#attempt?.id === attempt && this.#attempt.status === 'pending') {
			this.#attempt = { ...this.#attempt, status: 'cancelled' };
		}
	}

	snapshot(): PlayableArrivalMetrics<Gate, Kind> | undefined {
		return this.#attempt && {
			...this.#attempt,
			readyAt: Object.fromEntries(this.#readyAt) as Partial<Record<Gate, number>>
		};
	}

	#pending(attempt: number): boolean {
		return this.#attempt?.id === attempt && this.#attempt.status === 'pending';
	}

	#time(): number {
		this.#lastTime = Math.max(this.#lastTime, this.#now());
		return this.#lastTime;
	}
}
