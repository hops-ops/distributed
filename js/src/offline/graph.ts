import { visibleRecord } from '../internal/cache-engine/graph.js';
import { parseSnapshot } from '../internal/cache-engine/helpers.js';
import type {
	CacheGraph,
	StoredField,
	CacheValue,
	StoredIndex,
	StoredRecord,
	VisibleRecord
} from '../internal/cache-engine/types.js';
import type { StoredQuery } from './database.js';

/**
 * The stored queries under the server's rows, for `CacheEngine.setUnderlay`.
 *
 * The server's word wins wherever there is one: a row it deleted or created
 * again, a column or a list it sent. (A list it could not load is no word.)
 * What the copy fills in is marked: a field in `stale`, a list with the stale
 * reason `offline-copy`. Where stored queries share a row, the newer one is
 * shown; where they share a list, the one that was saved last.
 *
 * Throws if a stored query does not read as one.
 */
export function copyUnder(queries: readonly StoredQuery[]): (base: CacheGraph) => CacheGraph {
	const rows = new Map<string, StoredRecord>();
	const lists = new Map<string, StoredIndex>();
	for (const { cache } of [...queries].sort((a, b) => a.saved - b.saved)) {
		const { records, indexes } = parseSnapshot(cache);
		for (const [key, row] of records) rows.set(key, newer(rows.get(key), row));
		for (const [key, list] of indexes) {
			lists.set(key, { ...list, metadata: { ...list.metadata!, staleReason: 'offline-copy' } });
		}
	}
	return (base) => {
		const shown = new Map<string, { held: VisibleRecord | undefined; row: VisibleRecord }>();
		const record = (key: string): VisibleRecord | undefined => {
			const held = base.record(key);
			const copied = visibleRecord(rows.get(key));
			if (copied === undefined) return held;
			if (held !== undefined && (held.tombstoned || held.incarnation !== copied.incarnation)) {
				return held;
			}
			const known = shown.get(key);
			if (known !== undefined && known.held === held) return known.row;
			const row: VisibleRecord = {
				...(held ?? copied),
				fields: new Map([...copied.fields, ...(held?.fields ?? [])]),
				stale: new Set([...copied.fields.keys()].filter((name) => !held?.fields.has(name)))
			};
			shown.set(key, { held, row });
			return row;
		};
		const index = (key: string): StoredIndex | undefined => {
			const held = base.index(key);
			const list = lists.get(key);
			if (list === undefined || (held !== undefined && !unloaded(held))) return held;
			const records = list.records.filter((row) => base.record(row)?.tombstoned !== true);
			return records.length === list.records.length ? list : { ...list, records };
		};
		return {
			record,
			index,
			*indexKeys() {
				yield* base.indexKeys();
				for (const key of lists.keys()) if (base.index(key) === undefined) yield key;
			}
		};
	};
}

/** The mark that an unknown list failed to load (`markIndexStale`). */
function unloaded({ deleted, metadata, staleRevision }: StoredIndex): boolean {
	return deleted && metadata === undefined && staleRevision !== undefined;
}

/** Two stored states of one row: the later life, and in it the later fields. */
function newer(one: StoredRecord | undefined, other: StoredRecord): StoredRecord {
	if (one === undefined || one.incarnation < other.incarnation) return other;
	if (one.incarnation > other.incarnation) return one;
	const fields = new Map<string, StoredField<CacheValue>>(one.fields);
	for (const [name, field] of other.fields) {
		if ((fields.get(name)?.revision ?? 0n) <= field.revision) fields.set(name, field);
	}
	return { ...(one.revision < other.revision ? other : one), fields };
}
