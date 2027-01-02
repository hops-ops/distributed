import type { CacheEngine, CacheIndex } from '../../internal/cache-engine.js';
import type { GraphqlVariables } from '../../types.js';
import {
	compareDistributedDecimal,
	type DistributedDecimalString,
	type DistributedLiveCursor,
	type DistributedProtocolEnvelope,
	type DistributedQuerySnapshot
} from '../../protocol.js';
import { replicaIndexKey, resolveArguments } from '../identity/keys.js';
import type { ReplicaOperationArtifact } from '../types.js';
import {
	compareIndexVector,
	incrementCanonicalDecimal,
	indexClockMap,
	latestCursors,
	protocolInvalid
} from './clocks.js';
import { hasMembers, type ReplicaIndexMemberships } from './helpers.js';
import { serializeOperationProtocolGroup } from './hydration.js';
import type {
	OperationProtocolGroup,
	OperationProtocolSource,
	OperationProtocolState,
	ParsedReplicaHydration,
	RetiredOperation,
	SerializedOperationProtocolGroup,
	SharedIndexDisposition
} from './types.js';

/**
 * The protocol state of every operation: for its query and its live stream,
 * the indexes each wrote and at which local revision, their causal clocks and
 * resume cursors, and which of the two currently owns the result. Also the
 * local revision counter that orders index writes, and the per-operation
 * generation that fences callbacks of a superseded source.
 */
export class OperationProtocols {
	readonly #engine: CacheEngine;
	readonly #groups = new Map<string, OperationProtocolGroup>();
	readonly #generations = new Map<string, number>();
	/**
	 * Never goes back, also not when the replica is emptied: the answer that
	 * empties it is written under the revision of its own request, and the next
	 * one must be higher.
	 */
	#nextIndexRevision = '0';

	constructor(engine: CacheEngine) {
		this.#engine = engine;
	}

	get nextIndexRevision(): string {
		return this.#nextIndexRevision;
	}

	allocateIndexRevision(): string {
		this.#nextIndexRevision = incrementCanonicalDecimal(
			this.#nextIndexRevision
		);
		return this.#nextIndexRevision;
	}

	/** An operation's state, to read. Change it through this class. */
	group(key: string): Readonly<OperationProtocolGroup> | undefined {
		return this.#groups.get(key);
	}

	/** The state of one source of an operation, created on first use. */
	state(
		key: string,
		operation: string,
		source: OperationProtocolSource
	): OperationProtocolState {
		let group = this.#groups.get(key);
		if (group === undefined) {
			group = {};
			this.#groups.set(key, group);
		}
		const current = group[source];
		if (current !== undefined) {
			if (current.operation !== operation) {
				protocolInvalid('extensions.distributed.operation');
			}
			return current;
		}
		const created: OperationProtocolState = {
			operation,
			indexClocks: new Map(),
			indexKeys: new Set(),
			pathRecords: new Map(),
			cursors: Object.freeze([])
		};
		group[source] = created;
		return created;
	}

	generation(key: string): number {
		return this.#generations.get(key) ?? 0;
	}

	advance(key: string): void {
		this.#generations.set(key, this.generation(key) + 1);
	}

	/**
	 * Make `source` the owner of an operation's result, discarding the indexes
	 * the previous owner wrote. Returns whether ownership changed hands.
	 */
	activate<TData, TVariables extends GraphqlVariables>(
		key: string,
		source: OperationProtocolSource,
		artifact: ReplicaOperationArtifact<TData, TVariables>,
		variables: TVariables
	): boolean {
		const group = this.#groups.get(key);
		if (group === undefined) return false;
		const previous = group.active;
		if (previous === source) return false;
		if (previous !== undefined) {
			const discardedStates = new Set(
				[group.query, group.live].filter(
					(state): state is OperationProtocolState =>
						state !== undefined
				)
			);
			const revisionsByKey = new Map<string, Set<string>>();
			for (const state of [group.query, group.live]) {
				if (state?.indexRevision === undefined) continue;
				for (const indexKey of state.indexKeys) {
					let revisions = revisionsByKey.get(indexKey);
					if (revisions === undefined) {
						revisions = new Set();
						revisionsByKey.set(indexKey, revisions);
					}
					revisions.add(state.indexRevision);
				}
			}
			for (const root of artifact.roots) {
				const indexKey = replicaIndexKey({
					field: root.field,
					arguments: resolveArguments(
						root.arguments,
						variables,
						root.coverage
					)
				});
				let revisions = revisionsByKey.get(indexKey);
				if (revisions === undefined) {
					revisions = new Set();
					revisionsByKey.set(indexKey, revisions);
				}
				for (const state of [group.query, group.live]) {
					if (state?.indexRevision !== undefined) {
						revisions.add(state.indexRevision);
					}
				}
			}
			const confirmedFences = this.#engine.confirmedIndexFences([
				...revisionsByKey.keys()
			]);
			const ownedKeys = [...revisionsByKey].flatMap(
				([indexKey, revisions]) => {
					const revision = confirmedFences.get(indexKey);
					return revision !== undefined &&
						revisions.has(revision) &&
						!this.#claimedByAnother(
							indexKey,
							revision,
							discardedStates
						)
						? [indexKey]
						: [];
				}
			);
			this.#engine.discardIndexes(ownedKeys);
		}
		group.active = source;
		if (previous === undefined) return false;
		this.advance(key);
		return true;
	}

	/** Whether positions say if the stream of an operation or another one has the later result. */
	ordered(key: string, other: string): boolean {
		const left = this.#groups.get(key)?.live;
		const { query, live } = this.#groups.get(other) ?? {};
		const right = live?.snapshotScope === undefined ? query : live;
		return (
			left?.snapshotScope !== undefined &&
			right?.snapshotScope !== undefined &&
			compareIndexVector(
				left.indexClocks,
				[...right.indexClocks].map(([projection, clock]) => ({ projection, ...clock }))
			) !== 'incomparable'
		);
	}

	/** The indexes that a result has written, as they are now. */
	lists(said: ReplicaIndexMemberships | undefined): Map<string, CacheIndex> | undefined {
		if (said === undefined) return undefined;
		return this.#engine.readConfirmed((reader) => {
			const lists = new Map<string, CacheIndex>();
			for (const [indexKey, membership] of said) {
				const index = membership && reader.index(indexKey);
				if (index) lists.set(indexKey, index);
			}
			return lists;
		});
	}

	/** The local revision at which an index was written last. */
	fence(indexKey: string): string | undefined {
		return this.#engine.confirmedIndexFences([indexKey]).get(indexKey);
	}

	/**
	 * Write an index as it was before, or with the rows that `said` has, and without
	 * those that are gone for good. One that has the same rows stays as it is: if it is
	 * stale it has been asked for, and a write now would be newer than the answer.
	 */
	rewrite(
		list: CacheIndex,
		{ records, nullValue } = {
			records: list.records,
			nullValue: list.metadata?.nullValue === true
		}
	): CacheIndex {
		const now = () => this.#engine.readConfirmed((reader) => reader.index(list.key));
		const current = now();
		const { parentRevision: _, parentIncarnation: __, ...metadata } = list.metadata!;
		const { coverage } = metadata;
		if (current?.complete && hasMembers(current, { records, nullValue })) return current;
		this.#engine.batch((writer) => {
			const there = records.filter(
				(record) => writer.recordClock(record)?.tombstoned !== true
			);
			writer.writeIndex({
				key: list.key,
				revision: this.allocateIndexRevision(),
				records: there,
				complete: list.complete,
				metadata: {
					...metadata,
					coverage:
						coverage.kind === 'offset'
							? { ...coverage, returned: there.length }
							: coverage,
					nullValue
				}
			});
		});
		return now() ?? list;
	}

	/**
	 * How an incoming snapshot compares with what the other operations last wrote of
	 * the indexes that it shares with them.
	 */
	sharedIndexDisposition(
		currentKey: string,
		incomingIndexKeys: Iterable<string>,
		snapshot: DistributedQuerySnapshot
	): SharedIndexDisposition {
		const unordered = new Set<string>();
		const incoming = [...incomingIndexKeys];
		if (!snapshot.indexesComparable) return { unordered: new Set(incoming) };
		const confirmedRevisions = this.#engine.confirmedIndexFences(incoming);
		let higher = false;
		let equalRevision: string | undefined;
		// An owner wrote one of the incoming indexes last, at its own revision.
		const ownerRevisions = new Set(confirmedRevisions.values());
		for (const [key, group] of this.#groups) {
			for (const state of [group.query, group.live]) {
				const revision = state?.indexRevision;
				if (state === undefined || revision === undefined) continue;
				// What its own positions say is known. Its stream may have none.
				if (key === currentKey && state.snapshotScope !== undefined) continue;
				/*
				 * Snapshot scope is bound to one operation plan instance and is
				 * not a cross-artifact identity. Shared semantic indexes are
				 * comparable through their projection/scope/position vector.
				 */
				const disposition =
					state.indexClocks.size === 0 && snapshot.indexes.length === 0
						? 'equal'
						: compareIndexVector(state.indexClocks, snapshot.indexes);
				/*
				 * One response is a coherent replacement graph. If its vector
				 * straddles the owners of two shared indexes, accepting only part
				 * would fabricate a snapshot the server never produced, so
				 * preserve the current graph. It is older whoever has written the
				 * index since.
				 */
				if (
					disposition === 'lower' &&
					incoming.some((indexKey) => state.indexKeys.has(indexKey))
				) {
					return { disposition, unordered };
				}
				if (!ownerRevisions.has(revision)) continue;
				const owned = incoming.filter(
					(indexKey) =>
						confirmedRevisions.get(indexKey) === revision &&
						state.indexKeys.has(indexKey)
				);
				if (owned.length === 0) continue;
				if (disposition === 'higher') higher = true;
				else if (disposition === 'equal') {
					if (
						equalRevision === undefined ||
						compareDistributedDecimal(revision, equalRevision) > 0
					) {
						equalRevision = revision;
					}
				} else for (const indexKey of owned) unordered.add(indexKey);
			}
		}
		// A comparable sibling must not promote an index that does not compare.
		if (unordered.size > 0) return { unordered };
		if (higher) return { disposition: 'higher', unordered };
		return equalRevision === undefined
			? { unordered }
			: { disposition: 'equal', indexRevision: equalRevision, unordered };
	}

	resumeCursors(key: string): readonly DistributedLiveCursor[] {
		const group = this.#groups.get(key);
		if (group?.active === 'query' && group.query?.cursors.length) {
			return group.query.cursors;
		}
		if (group?.active === 'live' && group.live?.cursors.length) {
			return group.live.cursors;
		}
		return group?.live?.cursors.length
			? group.live.cursors
			: (group?.query?.cursors ?? Object.freeze([]));
	}

	/** Drop a source's state and the indexes only it owns. */
	discardSnapshot<TData, TVariables extends GraphqlVariables>(
		state: OperationProtocolState,
		artifact: ReplicaOperationArtifact<TData, TVariables>,
		variables: TVariables
	): void {
		const keys = new Set(state.indexKeys);
		for (const root of artifact.roots) {
			keys.add(
				replicaIndexKey({
					field: root.field,
					arguments: resolveArguments(
						root.arguments,
						variables,
						root.coverage
					)
				})
			);
		}
		const indexRevision = state.indexRevision;
		const discardedStates = new Set([state]);
		const confirmedFence = this.#engine.confirmedIndexFences([...keys]);
		const ownedKeys =
			indexRevision === undefined
				? []
				: [...keys].filter(
						(key) =>
							confirmedFence.get(key) === indexRevision &&
							!this.#claimedByAnother(
								key,
								indexRevision,
								discardedStates
							)
					);
		this.#engine.discardIndexes(ownedKeys);
		this.reset(state);
	}

	reset(state: OperationProtocolState): void {
		this.resetCausal(state);
		state.indexRevision = undefined;
		state.indexKeys.clear();
		state.pathRecords.clear();
	}

	/** Drop what requires a comparable causal vector; keep membership. */
	resetCausal(state: OperationProtocolState): void {
		state.snapshotScope = undefined;
		state.indexClocks = new Map();
		state.cursors = Object.freeze([]);
	}

	/** Remember which record each response path of an admitted result named. */
	rememberPaths(
		state: OperationProtocolState,
		pathRecords: ReadonlyMap<string, string>
	): void {
		for (const [path, recordKey] of pathRecords) {
			state.pathRecords.set(path, recordKey);
		}
	}

	/** Record which indexes an admitted snapshot wrote for one source, and how. */
	commitSnapshot(
		state: OperationProtocolState,
		written: {
			readonly writeIndexes: boolean;
			readonly indexRevision: string;
			readonly indexKeys: readonly string[];
			readonly snapshot: DistributedQuerySnapshot;
			readonly live: DistributedProtocolEnvelope['live'];
		}
	): void {
		const { snapshot, live } = written;
		if (written.writeIndexes) {
			if (!snapshot.indexesComparable) this.resetCausal(state);
			state.indexRevision = written.indexRevision;
			for (const indexKey of written.indexKeys) state.indexKeys.add(indexKey);
			if (snapshot.indexesComparable) {
				state.snapshotScope = snapshot.scopeToken;
				state.indexClocks = indexClockMap(snapshot.indexes);
				state.cursors = latestCursors(snapshot, live);
			}
		} else if (live?.reset === true || !snapshot.indexesComparable) {
			state.cursors = Object.freeze([]);
		}
	}

	/** A completed stream, or an invalid frame, no longer owns the result; a query may take it. */
	releaseLiveOwnership(key: string): void {
		const group = this.#groups.get(key);
		if (group?.active === 'live') group.active = undefined;
	}

	/** Identifies the last result written for an operation, however it arrived. */
	written(key: string): RetiredOperation['written'] {
		const group = this.#groups.get(key);
		return {
			group,
			query: group?.query?.indexRevision,
			live: group?.live?.indexRevision
		};
	}

	/** Forget an operation, and discard the indexes that no other one has. */
	collect(key: string): void {
		const group = this.#groups.get(key);
		this.#groups.delete(key);
		this.#generations.delete(key);
		const others = [...this.#groups.values()].flatMap(({ query, live }) =>
			[query, live].flatMap((state) => state?.indexKeys ?? [])
		);
		this.#engine.discardIndexes(
			[group?.query, group?.live].flatMap((state) =>
				[...(state?.indexKeys ?? [])].filter(
					(indexKey) => !others.some((indexKeys) => indexKeys.has(indexKey))
				)
			)
		);
	}

	clear(): void {
		this.#groups.clear();
		this.#generations.clear();
	}

	/** Replace the state with a dehydrated one's (cold hydration). */
	restore(parsed: ParsedReplicaHydration): void {
		this.#groups.clear();
		for (const [key, group] of parsed.operationProtocols) {
			this.#groups.set(key, group);
		}
		this.#generations.clear();
		for (const [key, generation] of parsed.operationGenerations) {
			this.#generations.set(key, generation);
		}
		this.advanceIndexRevisionTo(parsed.nextIndexRevision);
	}

	/**
	 * Merge a same-scope dehydrated state (soft navigation, second SSR seed).
	 * A route seed is not a transport handoff: its query-only protocol must
	 * not replace a retained layout's live cursor or generation. Returns the
	 * indexes the current state keeps, which the seed must not overwrite: those
	 * of operations with an open stream are among them.
	 */
	merge(
		parsed: ParsedReplicaHydration,
		streaming: (key: string) => boolean
	): ReadonlySet<string> {
		const retainedIndexes = new Set<string>();
		for (const [operationKey, { live }] of this.#groups) {
			if (live === undefined || !streaming(operationKey)) continue;
			for (const key of live.indexKeys) retainedIndexes.add(key);
		}
		for (const [key, group] of parsed.operationProtocols) {
			const previous = this.#groups.get(key);
			const before = previous?.query;
			const incoming = group.query;
			if (
				incoming !== undefined &&
				[...incoming.indexKeys].some((index) => retainedIndexes.has(index))
			) continue;
			if (before !== undefined && incoming !== undefined) {
				const disposition = before.snapshotScope === incoming.snapshotScope
					? compareIndexVector(
						before.indexClocks,
						[...incoming.indexClocks].map(
							([projection, clock]) => ({ projection, ...clock })
						)
					)
					: 'incomparable';
				if (disposition === 'lower' || disposition === 'incomparable') {
					for (const index of incoming.indexKeys) retainedIndexes.add(index);
					continue;
				}
			}
			this.#groups.set(key, {
				...group,
				...(previous?.live === undefined ? {} : { live: previous.live })
			});
		}
		for (const [key, generation] of parsed.operationGenerations) {
			// These are replica-local callback fences, not comparable server clocks.
			if (!this.#generations.has(key)) {
				this.#generations.set(key, generation);
			}
		}
		return retainedIndexes;
	}

	advanceIndexRevisionTo(revision: string): void {
		if (
			compareDistributedDecimal(
				revision as DistributedDecimalString,
				this.#nextIndexRevision as DistributedDecimalString
			) > 0
		) {
			this.#nextIndexRevision = revision;
		}
	}

	/**
	 * Serialize the rendered operations and every other operation that
	 * governs a reachable index or record clock.
	 */
	dehydrate(
		rendered: Iterable<string>,
		reachableIndexKeys: ReadonlySet<string>,
		clockRecordKeys: ReadonlySet<string>
	): readonly SerializedOperationProtocolGroup[] {
		const operationKeys = new Set(rendered);
		for (const [key, group] of this.#groups) {
			const governsReachableState = [group.query, group.live].some(
				(state) =>
					state !== undefined &&
					(
						[...state.indexKeys].some((indexKey) =>
							reachableIndexKeys.has(indexKey)
						) ||
						[...state.pathRecords.values()].some((recordKey) =>
							clockRecordKeys.has(recordKey)
						)
					)
			);
			if (governsReachableState) operationKeys.add(key);
		}
		return Object.freeze(
			[...operationKeys].sort().flatMap((key) => {
				const group = this.#groups.get(key);
				if (group === undefined) return [];
				return [
					serializeOperationProtocolGroup(key, group, this.generation(key))
				];
			})
		);
	}

	#claimedByAnother(
		indexKey: string,
		revision: string,
		excluded: ReadonlySet<OperationProtocolState>
	): boolean {
		for (const group of this.#groups.values()) {
			for (const state of [group.query, group.live]) {
				if (
					state !== undefined &&
					!excluded.has(state) &&
					state.indexRevision === revision &&
					state.indexKeys.has(indexKey)
				) {
					return true;
				}
			}
		}
		return false;
	}
}
