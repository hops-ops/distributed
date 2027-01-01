/**
 * Follows a live query whose server sends only what changed.
 *
 * `src/graphql/difference.rs` finds the difference between two results and
 * `docs/live-query-delivery.md` describes the frame. Here it is applied to the
 * last frame, so everything after the transport gets complete results, as if
 * the server had sent them.
 */
import { DISTRIBUTED_PROTOCOL_VERSION } from './protocol.js';

/** A row's entry in `snapshot.records`; `path` leads to it from the data. */
type Evidence = Readonly<Record<string, unknown> & { path?: readonly string[] }>;

/** What makes a value of the last result the one of the next. */
type Change =
	/** Another value. The paths of its rows start at it. */
	| { readonly value: unknown; readonly records?: readonly Evidence[] }
	/** The same object: its changed members, and its new revision. */
	| {
			readonly fields: Readonly<Record<string, Change>>;
			readonly revision?: readonly [incarnation: string, revision: string];
	  }
	/** All items of the list: runs of old ones, changed ones and new ones. */
	| { readonly items: readonly Item[] };

type Item =
	| readonly [place: number, count: number]
	| readonly [place: number, change: Change]
	| Change;

type Payload = Readonly<{
	data?: Readonly<Record<string, unknown>> | null;
	errors?: unknown;
	extensions?: Readonly<{
		distributed?: Readonly<Record<string, unknown>> & {
			readonly snapshot?: { readonly records?: readonly Evidence[] };
			readonly live?: { readonly mode?: string; readonly frame?: number };
			readonly difference?: {
				readonly frame: number;
				readonly change?: Change;
				readonly records?: readonly Evidence[];
				readonly indexes?: readonly { readonly resume?: unknown }[];
				readonly observations?: readonly unknown[];
			};
		};
	}>;
}>;

/** A complete frame, and what the next difference needs to know of it. */
export type FollowedFrame = Readonly<{
	payload: unknown;
	/** Which frame of its subscription it is; 0 if the server does not count. */
	number: number;
	/** The evidence of each row, by the object that shows it. */
	rows: ReadonlyMap<unknown, Evidence>;
}>;

/**
 * The complete frame after `last`: `payload` itself, or `last` with the
 * changes `payload` has. `undefined` when it is not the next one, because a
 * frame was lost, repeated or overtaken, or does not fit, or when it says
 * anything besides what changed, or when `last` has errors, of which a
 * difference cannot say what became.
 */
export function follow(
	last: FollowedFrame | undefined,
	payload: unknown
): FollowedFrame | undefined {
	const { data, errors, extensions } = (payload ?? {}) as Payload;
	const protocol = extensions?.distributed;
	const rows = new Map<unknown, Evidence>();
	if (protocol?.difference === undefined) {
		const number = protocol?.live?.frame;
		if (number === undefined) return { payload, number: 0, rows };
		if (number !== (last?.number ?? 0) + 1) return undefined;
		note(data, protocol?.snapshot?.records, rows);
		return { payload, number, rows };
	}
	// Every member that a difference can have, as `DistributedDifferenceV1` in
	// `src/graphql/protocol/evidence.rs`.
	const { protocolVersion, difference, ...beside } = protocol;
	const {
		frame: number,
		change,
		records: nowhere = [],
		indexes = [],
		observations = [],
		...unknown
	} = difference ?? {};
	if (!last?.number || number !== last.number + 1) return undefined;
	// Whoever checks the frame that this makes sees the envelope of `last`. So
	// what the difference has of one must be nothing.
	if (
		(data ?? null) !== null ||
		errors !== undefined ||
		protocolVersion !== DISTRIBUTED_PROTOCOL_VERSION ||
		Object.keys({ ...beside, ...unknown }).length > 0 ||
		![nowhere, indexes, observations].every(Array.isArray)
	) {
		return undefined;
	}
	const before = last.payload as Payload;
	if (before.errors !== undefined) return undefined;
	const envelope = before.extensions?.distributed;
	// A subscription has one root field.
	const [root] = Object.entries(before.data ?? {});
	if (envelope === undefined || root === undefined) return undefined;

	const known = new Map(last.rows);
	let value = root[1];
	try {
		if (change !== undefined) value = apply(change, value, known);
	} catch {
		return undefined;
	}
	const records = [...nowhere];
	const collect = (shown: unknown, path: readonly string[]): void => {
		if (shown === null || typeof shown !== 'object') return;
		const evidence = known.get(shown);
		if (evidence !== undefined) {
			rows.set(shown, evidence);
			records.push({ ...evidence, path });
		}
		for (const [key, child] of Object.entries(shown)) collect(child, [...path, key]);
	};
	collect(value, [root[0]]);
	return {
		number,
		rows,
		payload: {
			data: { [root[0]]: value },
			extensions: {
				distributed: {
					...envelope,
					snapshot: { ...envelope.snapshot, records, indexes, observations },
					live: {
						...envelope.live,
						reset: envelope.live?.mode === 'snapshot',
						cursors: indexes.map((index) => index.resume),
						frame: number
					}
				}
			}
		}
	};
}

/** Remember the rows of a value that came whole. */
function note(
	value: unknown,
	records: readonly Evidence[] | undefined,
	rows: Map<unknown, Evidence>
): void {
	for (const evidence of records ?? []) {
		if (evidence.path === undefined) continue;
		const row = evidence.path.reduce<unknown>(
			(parent, key) => (parent as Record<string, unknown> | undefined)?.[key],
			value
		);
		rows.set(row, evidence);
	}
}

/** Throws when `change` is not one of `value`. Unchanged parts are shared. */
function apply(change: Change, value: unknown, rows: Map<unknown, Evidence>): unknown {
	if ('value' in change) {
		note(change.value, change.records, rows);
		return change.value;
	}
	if ('items' in change) {
		if (!Array.isArray(value)) throw new TypeError('not a list');
		const left = new Set<number>(value.keys());
		const take = (place: number): unknown => {
			if (!left.delete(place)) throw new RangeError('no such item, or it is taken');
			return value[place];
		};
		return change.items.flatMap((item) => {
			if (!isPlaced(item)) return [apply(item, undefined, rows)];
			const [place, what] = item;
			if (typeof what !== 'number') return [apply(what, take(place), rows)];
			if (!Number.isInteger(what) || what < 1) throw new RangeError('no such run');
			return Array.from({ length: what }, (_, n) => take(place + n));
		});
	}
	if (value === null || typeof value !== 'object' || Array.isArray(value)) {
		throw new TypeError('not an object');
	}
	const next: Record<string, unknown> = { ...value };
	for (const [key, changed] of Object.entries(change.fields)) {
		if (!Object.hasOwn(next, key)) throw new RangeError('no such field');
		next[key] = apply(changed, next[key], rows);
	}
	const evidence = rows.get(value);
	if (evidence !== undefined) {
		const [incarnation, revision] = change.revision ?? [
			evidence.incarnation,
			evidence.revision
		];
		rows.set(next, { ...evidence, incarnation, revision });
	} else if (change.revision !== undefined) {
		throw new TypeError('not a row with a revision');
	}
	return next;
}

function isPlaced(
	item: Item
): item is readonly [place: number, count: number] | readonly [place: number, change: Change] {
	return Array.isArray(item);
}
