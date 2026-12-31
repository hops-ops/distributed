/**
 * Follows a live query whose server sends only what changed.
 *
 * `src/graphql/difference.rs` finds the difference between two results and
 * `docs/live-query-delivery.md` describes the frame. Here it is applied to the
 * last frame, so everything after the transport gets complete results, as if
 * the server had sent them.
 */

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
 * frame was lost, repeated or overtaken, or does not fit.
 */
export function follow(
	last: FollowedFrame | undefined,
	payload: unknown
): FollowedFrame | undefined {
	const { data, extensions } = (payload ?? {}) as Payload;
	const protocol = extensions?.distributed;
	const difference = protocol?.difference;
	const number = difference?.frame ?? protocol?.live?.frame;
	if (number !== undefined && number !== (last?.number ?? 0) + 1) return undefined;
	const rows = new Map<unknown, Evidence>();
	if (number === undefined || difference === undefined) {
		if (number !== undefined) note(data, protocol?.snapshot?.records, rows);
		return { payload, number: number ?? 0, rows };
	}
	const before = last?.payload as Payload | undefined;
	const envelope = before?.extensions?.distributed;
	// A subscription has one root field.
	const [root] = Object.entries(before?.data ?? {});
	if (last === undefined || envelope === undefined || root === undefined) return undefined;

	const known = new Map(last.rows);
	let value = root[1];
	try {
		if (difference.change !== undefined) value = apply(difference.change, value, known);
	} catch {
		return undefined;
	}
	const records = [...(difference.records ?? [])];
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
	const indexes = difference.indexes ?? [];
	return {
		number,
		rows,
		payload: {
			data: { [root[0]]: value },
			extensions: {
				distributed: {
					...envelope,
					protocolVersion: protocol?.protocolVersion,
					snapshot: {
						...envelope.snapshot,
						records,
						indexes,
						observations: difference.observations ?? []
					},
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
		const last = value as readonly unknown[];
		return change.items.flatMap((item) => {
			if (!isPlaced(item)) return [apply(item, undefined, rows)];
			const [place, what] = item;
			const count = typeof what === 'number' ? what : 1;
			if (place + count > last.length) throw new RangeError('no such item');
			return typeof what === 'number'
				? last.slice(place, place + count)
				: [apply(what, last[place], rows)];
		});
	}
	const next = { ...(value as Record<string, unknown>) };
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
	}
	return next;
}

function isPlaced(
	item: Item
): item is readonly [place: number, count: number] | readonly [place: number, change: Change] {
	return Array.isArray(item);
}
