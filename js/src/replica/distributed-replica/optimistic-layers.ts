import type {
	BaseCacheWriter,
	CacheEngine
} from '../../internal/cache-engine.js';
import {
	DistributedProtocolError,
	type DistributedCommandMetadata,
	type DistributedObservedRecord,
	type DistributedProjectionObservation
} from '../../protocol.js';
import type { ReplicaIndexSemanticChange } from '../index-maintenance/types.js';
import type {
	ReplicaBaseWriter,
	ReplicaOptimisticWriter,
	ReplicaRevalidationPlan
} from '../types.js';
import { protocolInvalid } from './clocks.js';
import type { DiagnosticsReporter } from './diagnostics.js';
import { baseWriter } from './helpers.js';
import {
	assertReplicaOptimisticLayerId,
	captureReplicaOptimisticUpdate,
	cloneOptimisticReceipt,
	mergeReceiptProgress,
	observeReceipt,
	optimisticReceiptState,
	receiptHeldByBase,
	replayReplicaOptimisticUpdate,
	sameReceipt
} from './optimistic.js';
import type { OptimisticReceiptState } from './types.js';

type OptimisticReceiptPlan = {
	readonly updates: Map<string, OptimisticReceiptState>;
	/** Proven layers this result's transaction confirms. */
	readonly satisfied: string[];
	/** Proven layers whose memberships are still fenced: retired later. */
	readonly deferred: string[];
};

/**
 * Everything the replica keeps per pending command: its causal receipt, the
 * index memberships its projection delta inserted, a confirmation deferred
 * behind those memberships, and its freshness plan. The cache engine holds
 * the layers themselves.
 */
export class OptimisticLayers {
	readonly #engine: CacheEngine;
	readonly #diagnostics: DiagnosticsReporter;
	/** Whether the base holds a row at or past an observed revision. */
	readonly #holds: (revision: DistributedObservedRecord) => boolean;
	readonly #receipts = new Map<string, OptimisticReceiptState>();
	/**
	 * Record keys an Eventual projection delta holds in an index only through
	 * its layer (index maintenance inserted them). A later complete
	 * query/live index that omits them is behind command confirmation and
	 * must not shrink the visible list. Atomic rows use projected-record
	 * fences only — they have no @live that would otherwise clear this map.
	 */
	readonly #membershipFences = new Map<string, Map<string, Set<string>>>();
	readonly #deferredConfirms = new Set<string>();
	readonly #freshnessPlans = new Map<
		string,
		{ generation: number; plan: ReplicaRevalidationPlan }
	>();

	constructor(
		engine: CacheEngine,
		diagnostics: DiagnosticsReporter,
		holds: (revision: DistributedObservedRecord) => boolean
	) {
		this.#engine = engine;
		this.#diagnostics = diagnostics;
		this.#holds = holds;
	}

	receipt(id: string): OptimisticReceiptState | undefined {
		return this.#receipts.get(id);
	}

	create(
		id: string,
		update: (writer: ReplicaOptimisticWriter) => void,
		semanticChanges: readonly ReplicaIndexSemanticChange[]
	): void {
		assertReplicaOptimisticLayerId(id);
		if (this.#engine.optimisticLayerState(id) !== undefined) {
			throw new Error(`optimistic layer already exists: ${id}`);
		}
		if (typeof update !== 'function') {
			throw new TypeError('optimistic layer update must be a function');
		}
		const captured = captureReplicaOptimisticUpdate(
			id,
			update,
			semanticChanges
		);
		this.#engine.createOptimisticLayer(
			id,
			(writer) => replayReplicaOptimisticUpdate(writer, captured.operations),
			captured.context
		);
		if (!this.#diagnostics.enabled) return;
		const recordChanges = captured.operations.filter(
			(operation) =>
				operation.kind === 'write-record' ||
				operation.kind === 'tombstone-record'
		).length;
		this.#diagnostics.layerCreated(
			id,
			recordChanges,
			captured.operations.length - recordChanges,
			recordChanges + semanticChanges.length
		);
	}

	/**
	 * Atomically replace a layer's record operations and semantic index
	 * context with a command's projection delta, fencing each index
	 * membership the delta's records hold only through the layer.
	 */
	replace(
		id: string,
		update: (writer: ReplicaOptimisticWriter) => void,
		semanticChanges: readonly ReplicaIndexSemanticChange[]
	): boolean {
		assertReplicaOptimisticLayerId(id);
		const captured = captureReplicaOptimisticUpdate(id, update, semanticChanges);
		const replaced = this.#engine.replaceOptimisticLayer(
			id,
			(_reader, writer) =>
				replayReplicaOptimisticUpdate(writer, captured.operations),
			captured.context
		);
		// An unchanged replacement (the delta equals the preview) still fences.
		this.#fenceMemberships(
			id,
			captured.operations.flatMap((operation) =>
				operation.kind === 'write-record' ? [operation.write.key] : []
			)
		);
		return replaced;
	}

	/**
	 * Accept a command's layer and fold in its receipt or status. Returns
	 * whether the command still awaits proof here: a layer whose every
	 * observed row revision the base already holds is proven, and retires
	 * (or, while its memberships are fenced, waits only on those fences).
	 */
	markAccepted(id: string, receipt?: DistributedCommandMetadata): boolean {
		if (receipt !== undefined && receipt.commandId !== id) {
			throw new TypeError('optimistic layer id must equal the causal command id');
		}
		const accepted = this.#engine.markOptimisticLayerAccepted(id);
		if (!accepted || this.#deferredConfirms.has(id)) return false;
		this.#diagnostics.layerAccepted(id, true);
		if (receipt === undefined) {
			this.#diagnostics.receiptAccepted(id, undefined);
			this.#diagnostics.sync();
			return true;
		}
		const next = optimisticReceiptState(receipt);
		const current = this.#receipts.get(id);
		if (current !== undefined && !sameReceipt(current, next)) {
			throw new DistributedProtocolError(
				'DISTRIBUTED_PROTOCOL_INVALID',
				'extensions.distributed.command'
			);
		}
		if (current !== undefined) mergeReceiptProgress(next, current);
		this.#receipts.set(id, next);
		this.#diagnostics.receiptAccepted(id, next);
		this.#diagnostics.sync();
		this.#retireIfHeld(id, next);
		return (
			this.#engine.optimisticLayerState(id) !== undefined &&
			!this.#deferredConfirms.has(id)
		);
	}

	/**
	 * Retire every accepted layer the base now proves: a frame or fetch
	 * stored each row its receipt names at or past the projected revision.
	 * A later revision replaces the layer rather than sitting under it.
	 */
	retireHeld(): void {
		for (const [id, receipt] of [...this.#receipts]) {
			this.#retireIfHeld(id, receipt);
		}
	}

	#retireIfHeld(id: string, receipt: OptimisticReceiptState): void {
		if (
			this.#deferredConfirms.has(id) ||
			this.#engine.optimisticLayerState(id) === undefined ||
			!receiptHeldByBase(receipt, this.#holds)
		) {
			return;
		}
		this.confirm(id, () => undefined);
	}

	/**
	 * Confirm a command's layer. While a later complete index has yet to echo
	 * a membership the layer inserted, the layer stays and only the base
	 * write happens; `flushDeferredConfirms` retires it afterwards.
	 */
	confirm<T>(id: string, update: (writer: ReplicaBaseWriter) => T): T {
		if (this.#hasMembershipFence(id)) {
			this.#deferredConfirms.add(id);
			return this.#engine.batch((writer) => update(baseWriter(writer)));
		}
		return this.confirmWithCacheWriter(id, (writer) =>
			update(baseWriter(writer))
		);
	}

	/** Confirmation for protocol code that must atomically seal indexes. */
	confirmWithCacheWriter<T>(
		id: string,
		update: (writer: BaseCacheWriter) => T
	): T {
		const result = this.#engine.confirmOptimisticLayer(id, update);
		this.#diagnostics.retireLayer(
			id,
			'retired',
			'atomic',
			this.#receipts.get(id)
		);
		this.#forget(id);
		this.#diagnostics.sync();
		return result;
	}

	reject(id: string): boolean {
		const rejected = this.#engine.rejectOptimisticLayer(id);
		if (rejected) {
			this.#diagnostics.retireLayer(
				id,
				'rejected',
				'rejected',
				this.#receipts.get(id)
			);
		}
		this.#forget(id);
		if (rejected) this.#diagnostics.sync();
		return rejected;
	}

	planReceipts(
		command: DistributedCommandMetadata | undefined,
		observations: readonly DistributedProjectionObservation[],
		satisfactionAdmissible: boolean
	): OptimisticReceiptPlan {
		const updates = new Map<string, OptimisticReceiptState>();
		if (
			command !== undefined &&
			this.#engine.optimisticLayerState(command.commandId) !== undefined
		) {
			const proposed = optimisticReceiptState(command);
			const current = this.#receipts.get(command.commandId);
			if (current !== undefined && !sameReceipt(current, proposed)) {
				protocolInvalid('extensions.distributed.command');
			}
			if (current !== undefined) mergeReceiptProgress(proposed, current);
			updates.set(command.commandId, proposed);
		}
		for (const [id, receipt] of this.#receipts) {
			if (!updates.has(id)) {
				updates.set(id, cloneOptimisticReceipt(receipt));
			}
		}
		for (const receipt of updates.values()) {
			for (const observation of observations) {
				observeReceipt(receipt, observation);
			}
		}
		/*
		 * An observation proves the read model has the write, not that this
		 * result shows it: a fetch can start before the projector commits.
		 * A receipt whose every expectation names its projected revision is
		 * therefore left to `retireHeld`, which compares that revision with
		 * the row the base holds once this result committed.
		 */
		const proven = satisfactionAdmissible
			? [...updates]
					.filter(([, receipt]) => {
						const keys = [...receipt.expectations.keys()];
						return (
							keys.length > 0 &&
							keys.every((key) => receipt.observed.has(key)) &&
							!keys.every((key) => receipt.revisions.has(key))
						);
					})
					.map(([id]) => id)
			: [];
		return {
			updates,
			satisfied: proven.filter((id) => !this.#hasMembershipFence(id)),
			deferred: proven.filter((id) => this.#hasMembershipFence(id))
		};
	}

	/**
	 * Keep the receipt progress of a committed result. Layers in
	 * `plan.satisfied` were confirmed by that transaction and retire here;
	 * those in `plan.deferred` wait for `flushDeferredConfirms`.
	 */
	commitReceipts(plan: OptimisticReceiptPlan): void {
		for (const [id, receipt] of plan.updates) {
			if (plan.satisfied.includes(id)) {
				this.#diagnostics.retireLayer(id, 'retired', 'atomic', receipt);
				this.#forget(id);
			} else {
				this.#accept(id, receipt);
				if (plan.deferred.includes(id)) this.#deferredConfirms.add(id);
			}
		}
	}

	/** A result without a snapshot carries only a command receipt. */
	applyReceiptOnly(command: DistributedCommandMetadata | undefined): void {
		if (command === undefined) return;
		const plan = this.planReceipts(command, command.observations, true);
		for (const [id, receipt] of plan.updates) this.#accept(id, receipt);
		this.retireHeld();
	}

	#accept(id: string, receipt: OptimisticReceiptState): void {
		this.#receipts.set(id, receipt);
		this.#engine.markOptimisticLayerAccepted(id);
		this.#diagnostics.layerAccepted(id, false);
		this.#diagnostics.receiptAccepted(id, receipt);
	}

	/**
	 * A base writer that refuses a complete index omitting a membership a
	 * pending command inserted, and releases the memberships an accepted index
	 * echoes. Indexes in `ownedElsewhere` stay with their independent owner.
	 */
	guardIndexWriter(
		writer: BaseCacheWriter,
		ownedElsewhere?: ReadonlySet<string>
	): BaseCacheWriter {
		const skip = (key: string): boolean => ownedElsewhere?.has(key) === true;
		return {
			recordClock: (key) => writer.recordClock(key),
			writeRecord: (write) => writer.writeRecord(write),
			tombstoneRecord: (key, revision, incarnation) =>
				writer.tombstoneRecord(key, revision, incarnation),
			discardRecord: (key) => writer.discardRecord(key),
			writeIndex: (write) => {
				if (skip(write.key)) return false;
				const recordsForIndex = this.#membershipFences.get(write.key);
				if (write.complete === true && recordsForIndex !== undefined) {
					const visible =
						this.#engine.read(
							(reader) => reader.index(write.key)?.records
						) ?? [];
					for (const recordKey of recordsForIndex.keys()) {
						if (
							visible.includes(recordKey) &&
							!write.records.includes(recordKey)
						) {
							return false;
						}
					}
				}
				const wrote = writer.writeIndex(write);
				if (wrote && recordsForIndex !== undefined) {
					for (const recordKey of write.records) {
						recordsForIndex.delete(recordKey);
					}
					if (recordsForIndex.size === 0) {
						this.#membershipFences.delete(write.key);
					}
				}
				return wrote;
			},
			markIndexStale: (key, reason, revision) =>
				!skip(key) && writer.markIndexStale(key, reason, revision),
			/*
			 * A handoff may discard and rewrite an index within one result, so
			 * a deletion keeps its fences; `flushDeferredConfirms` drops them
			 * once the base no longer holds the index.
			 */
			deleteIndex: (key, revision) =>
				!skip(key) && writer.deleteIndex(key, revision)
		};
	}

	/**
	 * Retire the layers whose deferred confirmation is no longer fenced. Call
	 * after any change that may release a fence: a result, or a collection
	 * that removed fenced indexes.
	 */
	flushDeferredConfirms(): void {
		this.#pruneMembershipFences();
		for (const commandId of [...this.#deferredConfirms]) {
			if (this.#hasMembershipFence(commandId)) continue;
			this.#deferredConfirms.delete(commandId);
			if (this.#engine.optimisticLayerState(commandId) === undefined) {
				continue;
			}
			this.confirmWithCacheWriter(commandId, () => undefined);
		}
	}

	registerFreshness(
		commandId: string,
		plan: ReplicaRevalidationPlan,
		generation: number
	): void {
		this.#pruneFreshness(generation);
		if (!this.#freshnessPlans.has(commandId) && this.#freshnessPlans.size >= 256) {
			throw new Error('too many pending causal commands');
		}
		this.#freshnessPlans.set(commandId, { generation, plan });
	}

	/** The freshness plans of commands still pending in this generation. */
	pendingFreshness(generation: number): ReplicaRevalidationPlan[] {
		this.#pruneFreshness(generation);
		return [...this.#freshnessPlans.values()].map((entry) => entry.plan);
	}

	#pruneFreshness(generation: number): void {
		for (const [id, entry] of this.#freshnessPlans) {
			if (
				entry.generation !== generation ||
				this.#engine.optimisticLayerState(id) === undefined
			) {
				this.#freshnessPlans.delete(id);
			}
		}
	}

	/**
	 * Forget everything scoped to the authorization generation, or to a cache
	 * a cold hydration replaced (with its layers).
	 */
	clear(): void {
		this.#receipts.clear();
		this.#membershipFences.clear();
		this.#deferredConfirms.clear();
		this.#freshnessPlans.clear();
	}

	/**
	 * A layer left the cache (confirmed, proven or rejected): drop its
	 * membership fences, receipt, deferred confirmation and freshness plan.
	 * A fenced layer is confirmed only once its fences released, so no
	 * membership it inserted is left unprotected.
	 */
	#forget(id: string): void {
		this.#clearMembershipFences(id);
		this.#receipts.delete(id);
		this.#deferredConfirms.delete(id);
		this.#freshnessPlans.delete(id);
	}

	/**
	 * Fence every membership of `records` that index maintenance derives from
	 * the layers and the confirmed base lacks: only a complete index that
	 * echoes it may release it. Reads only the derived indexes, so the work
	 * follows the pending changes, not the cache.
	 */
	#fenceMemberships(commandId: string, records: readonly string[]): void {
		this.#clearMembershipFences(commandId);
		if (records.length === 0) return;
		for (const write of this.#engine.derivedIndexWrites()) {
			const inserted = records.filter((recordKey) =>
				write.records.includes(recordKey)
			);
			if (inserted.length === 0) continue;
			const confirmed = new Set(
				this.#engine.readConfirmed((base) => base.index(write.key)?.records) ??
					[]
			);
			for (const recordKey of inserted) {
				if (confirmed.has(recordKey)) continue;
				let recordsForIndex = this.#membershipFences.get(write.key);
				if (recordsForIndex === undefined) {
					recordsForIndex = new Map();
					this.#membershipFences.set(write.key, recordsForIndex);
				}
				let owners = recordsForIndex.get(recordKey);
				if (owners === undefined) {
					owners = new Set();
					recordsForIndex.set(recordKey, owners);
				}
				owners.add(commandId);
			}
		}
	}

	#hasMembershipFence(commandId: string): boolean {
		for (const recordsForIndex of this.#membershipFences.values()) {
			for (const owners of recordsForIndex.values()) {
				if (owners.has(commandId)) return true;
			}
		}
		return false;
	}

	/**
	 * Drop the fences on indexes the base no longer holds (collected,
	 * discarded or deleted): nothing is left for them to protect.
	 */
	#pruneMembershipFences(): void {
		for (const indexKey of [...this.#membershipFences.keys()]) {
			if (
				this.#engine.readConfirmed((base) => base.index(indexKey)) ===
				undefined
			) {
				this.#membershipFences.delete(indexKey);
			}
		}
	}

	/** Release every membership a command fences. */
	#clearMembershipFences(commandId: string): void {
		for (const [indexKey, recordsForIndex] of this.#membershipFences) {
			for (const [recordKey, owners] of recordsForIndex) {
				owners.delete(commandId);
				if (owners.size === 0) recordsForIndex.delete(recordKey);
			}
			if (recordsForIndex.size === 0) {
				this.#membershipFences.delete(indexKey);
			}
		}
	}
}
