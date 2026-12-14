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
import { unrefTimer, type Scheduler } from '../../lib/backoff.js';
import type {
	ReplicaIndexMembershipHold,
	ReplicaIndexMembershipHolds,
	ReplicaIndexSemanticChange
} from '../index-maintenance/types.js';
import type {
	ReplicaBaseWriter,
	ReplicaOptimisticWriter,
	ReplicaRevalidationPlan,
	ReplicaValue
} from '../types.js';
import { protocolInvalid } from './clocks.js';
import { MEMBERSHIP_HOLD_MS } from './constants.js';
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

const NO_HOLDS: ReplicaIndexMembershipHolds = new Map();
const NO_MEMBERSHIPS = Object.freeze({ held: 0, fenced: 0 });

type RecordFields = Readonly<Record<string, ReplicaValue>>;

/** A row a pending layer upserts, and its confirmed fields before it. */
type Upsert = {
	readonly model: string;
	/** Absent when the confirmed base lacked the row: the command creates it. */
	readonly before: RecordFields | undefined;
};

type OptimisticReceiptPlan = {
	readonly updates: Map<string, OptimisticReceiptState>;
	/** Proven layers this result's transaction confirms. */
	readonly satisfied: string[];
};

/**
 * What a confirmed command keeps after its layer retired: the list
 * membership of the rows it upserted, while the lists catch up with it.
 */
type MembershipHold = {
	readonly causationId: string | undefined;
	/** Scheduler time at which the hold ends whatever the lists show. */
	readonly expires: number;
	/** Held rows by record key. */
	readonly rows: Map<string, HeldRow>;
};

type HeldRow = Upsert & {
	/** Indexes that list the row only through this hold. */
	readonly held: Set<string>;
	/** Indexes whose own snapshot showed the row or covered the command. */
	readonly released: Set<string>;
};

/**
 * Everything the replica keeps per pending command (its causal receipt, the
 * rows its layer upserts, its freshness plan) and per confirmed command (its
 * membership hold). The cache engine holds the layers themselves.
 *
 * A hold keeps an Eventual row listed after its command is proven, because a
 * list's read model may lag the row's own (the proof). It contributes list
 * membership only, through index maintenance: the row's fields are the
 * confirmed base's (a row the base lacks is listed nowhere), and every server
 * snapshot is admitted; the hold adds the row to a list that lacks it.
 *
 * It holds a row in a list only where the command put it there. At proof,
 * those are the lists the optimistic view shows the row in and the confirmed
 * base does not. A list a result writes later is held when it lacks the row
 * and does not cover the command; index maintenance then places the row only
 * if the command created it or its fields before the command did not belong
 * to that list. A list that listed the row before is never held.
 *
 * For one index the hold ends when a snapshot of it includes the row or
 * observed the command (then an omission is authoritative); for every index
 * when the server tombstones the row, at `MEMBERSHIP_HOLD_MS` after proof, on
 * purge, and on cold hydration. A snapshot that can show neither (its
 * positions are not comparable, or it reports no observation of the command)
 * leaves the hold to that time bound.
 */
export class OptimisticLayers {
	readonly #engine: CacheEngine;
	readonly #diagnostics: DiagnosticsReporter;
	readonly #scheduler: Scheduler;
	/** Whether the base holds a row at or past an observed revision. */
	readonly #holds: (revision: DistributedObservedRecord) => boolean;
	/** Whether the server's latest evidence for a record is a tombstone. */
	readonly #tombstoned: (recordKey: string) => boolean;
	/** The visible lists must be derived again: a hold ended or released one. */
	readonly #membershipChanged: () => void;
	readonly #receipts = new Map<string, OptimisticReceiptState>();
	/** Rows (by record key) each pending layer upserts. */
	readonly #upserts = new Map<string, ReadonlyMap<string, Upsert>>();
	readonly #memberships = new Map<string, MembershipHold>();
	/** `membershipHolds()`, kept until a hold changes. */
	#heldIndexes: ReplicaIndexMembershipHolds | undefined;
	#expiryTimer: unknown;
	readonly #freshnessPlans = new Map<
		string,
		{ generation: number; plan: ReplicaRevalidationPlan }
	>();

	constructor(options: {
		engine: CacheEngine;
		diagnostics: DiagnosticsReporter;
		scheduler: Scheduler;
		holds: (revision: DistributedObservedRecord) => boolean;
		tombstoned: (recordKey: string) => boolean;
		membershipChanged: () => void;
	}) {
		this.#engine = options.engine;
		this.#diagnostics = options.diagnostics;
		this.#scheduler = options.scheduler;
		this.#holds = options.holds;
		this.#tombstoned = options.tombstoned;
		this.#membershipChanged = options.membershipChanged;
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
		this.#rememberUpserts(id, captured.changes);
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
	 * context with a command's projection delta.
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
		this.#rememberUpserts(id, captured.changes);
		return replaced;
	}

	/**
	 * Accept a command's layer and fold in its receipt or status. Returns
	 * whether the layer remains: one whose every observed row revision the
	 * base already holds is proven, and retires here.
	 */
	markAccepted(id: string, receipt?: DistributedCommandMetadata): boolean {
		if (receipt !== undefined && receipt.commandId !== id) {
			throw new TypeError('optimistic layer id must equal the causal command id');
		}
		const accepted = this.#engine.markOptimisticLayerAccepted(id);
		if (!accepted) return false;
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
		return this.#engine.optimisticLayerState(id) !== undefined;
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
			this.#engine.optimisticLayerState(id) === undefined ||
			!receiptHeldByBase(receipt, this.#holds)
		) {
			return;
		}
		this.#holdingProven(
			[id],
			() => receipt.causationId,
			() => this.confirmWithCacheWriter(id, () => undefined)
		);
	}

	/**
	 * Confirm a layer with an authoritative base write: it keeps nothing, as
	 * the writer (or the revalidation that preceded it) is the authority.
	 */
	confirm<T>(id: string, update: (writer: ReplicaBaseWriter) => T): T {
		return this.confirmWithCacheWriter(id, (writer) =>
			update(baseWriter(writer))
		);
	}

	/**
	 * Confirmation for protocol code that must atomically seal indexes. It
	 * writes the indexes itself, so it keeps no membership hold.
	 */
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

	/**
	 * Run a result's base update in the transaction that confirms the layers
	 * `plan` proves, each keeping its rows' list membership.
	 */
	confirmProven<T>(
		plan: OptimisticReceiptPlan,
		update: (writer: BaseCacheWriter) => T
	): T {
		if (plan.satisfied.length === 0) return this.#engine.batch(update);
		return this.#holdingProven(
			plan.satisfied,
			(id) => plan.updates.get(id)?.causationId,
			() => this.#engine.confirmOptimisticLayers(plan.satisfied, update)
		);
	}

	/**
	 * Run `confirm`, which retires the proven layers `ids`, with each one's
	 * membership hold already in place: the transaction derives the lists
	 * with it, so no list drops a row in between. A failed one keeps none.
	 */
	#holdingProven<T>(
		ids: readonly string[],
		causationId: (id: string) => string | undefined,
		confirm: () => T
	): T {
		const held = ids.filter((id) => this.#hold(id, causationId(id)));
		try {
			return confirm();
		} catch (error) {
			for (const id of held) this.#memberships.delete(id);
			this.#heldIndexes = undefined;
			throw error;
		}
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
		const satisfied = satisfactionAdmissible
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
		return { updates, satisfied };
	}

	/**
	 * Keep the receipt progress of a committed result. Layers in
	 * `plan.satisfied` were confirmed by that transaction and retire here.
	 */
	commitReceipts(plan: OptimisticReceiptPlan): void {
		for (const [id, receipt] of plan.updates) {
			if (plan.satisfied.includes(id)) {
				this.#diagnostics.retireLayer(id, 'retired', 'atomic', receipt);
				this.#forget(id);
			} else {
				this.#accept(id, receipt);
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
	 * The rows confirmed commands hold, by the index each is held in, as index
	 * maintenance applies them. The same map until a hold changes. A row two
	 * commands hold stays in every index either one holds it in.
	 */
	membershipHolds(): ReplicaIndexMembershipHolds {
		if (this.#memberships.size === 0) return NO_HOLDS;
		if (this.#heldIndexes !== undefined) return this.#heldIndexes;
		const indexes = new Map<string, ReplicaIndexMembershipHold[]>();
		for (const hold of this.#memberships.values()) {
			for (const [key, row] of hold.rows) {
				const held: ReplicaIndexMembershipHold = Object.freeze({
					model: row.model,
					key,
					...(row.before === undefined ? {} : { before: row.before })
				});
				for (const indexKey of row.held) {
					const rows = indexes.get(indexKey);
					if (rows === undefined) indexes.set(indexKey, [held]);
					else rows.push(held);
				}
			}
		}
		this.#heldIndexes = indexes;
		return indexes;
	}

	/**
	 * Settle the holds against a committed result, for each index it `wrote`:
	 * a held row the index includes, or whose command its snapshot `observed`
	 * (that list's projector has the command, so its omission is the truth),
	 * is released there; a row it lacks and does not cover is held there,
	 * unless that index released it before. A row the server tombstoned ends
	 * everywhere. Costs nothing without holds.
	 *
	 * An observation names the program that projected it, which is not the
	 * index's projector name, but a model has one projector: an observation
	 * of the held row's model is one by the projector of the lists of it.
	 */
	settleMemberships(
		wrote: readonly string[],
		observed: readonly DistributedProjectionObservation[]
	): void {
		if (this.#memberships.size === 0) return;
		let changed = false;
		const covering = new Set<string>(
			observed.map(({ causationId, model }) => `${causationId}\0${model}`)
		);
		for (const indexKey of wrote) {
			let records: ReadonlySet<string> | undefined;
			for (const hold of this.#memberships.values()) {
				for (const [key, row] of hold.rows) {
					if (row.released.has(indexKey)) continue;
					records ??= new Set(
						this.#engine.readConfirmed((base) => base.index(indexKey)?.records) ??
							[]
					);
					if (
						records.has(key) ||
						(hold.causationId !== undefined &&
							covering.has(`${hold.causationId}\0${row.model}`))
					) {
						row.held.delete(indexKey);
						row.released.add(indexKey);
						changed = true;
					} else if (!row.held.has(indexKey)) {
						row.held.add(indexKey);
						changed = true;
					}
				}
			}
		}
		for (const [id, hold] of this.#memberships) {
			for (const key of hold.rows.keys()) {
				if (!this.#tombstoned(key)) continue;
				hold.rows.delete(key);
				changed = true;
			}
			if (hold.rows.size === 0) this.#memberships.delete(id);
		}
		if (changed) this.#membershipsChanged();
	}

	/**
	 * Diagnostic counts: rows held per command, and (index, row) memberships
	 * the visible lists show only through a hold.
	 */
	membershipCounts(): { readonly held: number; readonly fenced: number } {
		let held = 0;
		const keys = new Set<string>();
		for (const hold of this.#memberships.values()) {
			held += hold.rows.size;
			for (const key of hold.rows.keys()) keys.add(key);
		}
		if (held === 0) return NO_MEMBERSHIPS;
		let fenced = 0;
		for (const write of this.#engine.derivedIndexWrites()) {
			const base = new Set(
				this.#engine.readConfirmed((reader) => reader.index(write.key)?.records) ??
					[]
			);
			for (const key of write.records) {
				if (keys.has(key) && !base.has(key)) fenced += 1;
			}
		}
		return { held, fenced };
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
	 * a cold hydration replaced (with its layers). The caller replaces the
	 * cache, which derives the lists again.
	 */
	clear(): void {
		this.#receipts.clear();
		this.#upserts.clear();
		this.#memberships.clear();
		this.#heldIndexes = undefined;
		if (this.#expiryTimer !== undefined) {
			this.#scheduler.clearTimeout(this.#expiryTimer);
			this.#expiryTimer = undefined;
		}
		this.#freshnessPlans.clear();
	}

	/** A layer left the cache (confirmed, proven or rejected). */
	#forget(id: string): void {
		this.#receipts.delete(id);
		this.#upserts.delete(id);
		this.#freshnessPlans.delete(id);
	}

	#rememberUpserts(
		id: string,
		changes: readonly ReplicaIndexSemanticChange[]
	): void {
		// A replaced layer keeps the fields its rows had before the command.
		const previous = this.#upserts.get(id);
		const rows = new Map<string, Upsert>();
		for (const change of changes) {
			if (change.kind === 'upsert') {
				rows.set(
					change.key,
					previous?.get(change.key) ?? {
						model: change.model,
						before: this.#engine.readConfirmed(
							(base) => base.record(change.key)?.fields as RecordFields | undefined
						)
					}
				);
			} else if (change.kind === 'delete') {
				rows.delete(change.key);
			}
		}
		if (rows.size === 0) this.#upserts.delete(id);
		else this.#upserts.set(id, rows);
	}

	/**
	 * Start holding the rows a retiring layer upserted, in the lists its
	 * optimistic view shows them in and the confirmed base does not; false if
	 * it upserted none. Lists written later are settled as results arrive.
	 */
	#hold(id: string, causationId: string | undefined): boolean {
		const upserts = this.#upserts.get(id);
		if (upserts === undefined) return false;
		const rows: MembershipHold['rows'] = new Map();
		for (const [key, upsert] of upserts) {
			rows.set(key, { ...upsert, held: new Set(), released: new Set() });
		}
		for (const write of this.#engine.derivedIndexWrites()) {
			let base: readonly string[] | undefined;
			for (const [key, row] of rows) {
				if (!write.records.includes(key)) continue;
				base ??=
					this.#engine.readConfirmed((reader) => reader.index(write.key)?.records) ??
					[];
				(base.includes(key) ? row.released : row.held).add(write.key);
			}
		}
		this.#memberships.set(id, {
			causationId,
			expires: this.#scheduler.now() + MEMBERSHIP_HOLD_MS,
			rows
		});
		this.#heldIndexes = undefined;
		this.#scheduleExpiry();
		return true;
	}

	/** The visible lists must be derived again: a hold changed. */
	#membershipsChanged(): void {
		this.#heldIndexes = undefined;
		this.#membershipChanged();
	}

	/** Every hold ends after the same time, so the timer follows the oldest. */
	#scheduleExpiry(): void {
		if (this.#expiryTimer !== undefined || this.#memberships.size === 0) return;
		let due = Infinity;
		for (const hold of this.#memberships.values()) due = Math.min(due, hold.expires);
		this.#expiryTimer = this.#scheduler.setTimeout(() => {
			this.#expiryTimer = undefined;
			const now = this.#scheduler.now();
			let changed = false;
			for (const [id, hold] of this.#memberships) {
				if (hold.expires > now) continue;
				this.#memberships.delete(id);
				changed = true;
			}
			if (changed) this.#membershipsChanged();
			this.#scheduleExpiry();
		}, Math.max(0, due - this.#scheduler.now()));
		unrefTimer(this.#expiryTimer);
	}
}
