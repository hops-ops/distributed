import type { GraphqlVariables } from '../../types.js';
import type { DistributedTrustedPreset } from '../../protocol.js';
import { canonicalizeOperationVariables } from '../identity/codec.js';
import { compareCodeUnits } from '../../lib/compare-code-units.js';
import type { ReplicaOperationArtifact } from '../types.js';
import type {
	ReplicaIndexMaintenanceDecision,
	ReplicaIndexMaintenanceIndex,
	ReplicaIndexMaintenanceRegistry,
	ReplicaIndexMembershipHold,
	ReplicaIndexMembershipHolds,
	ReplicaIndexMaintenanceSnapshot,
	ReplicaIndexPlanRegistration,
	ReplicaIndexSemanticLayer
} from './types.js';
import {
	applyLayers,
	canonicalValue,
	compilePlans,
	evaluatePlan,
	holdMemberships,
	instantiatePlans,
	planAffected,
	plansForIndex,
	reason,
	stale,
	unchanged,
	type AppliedChanges,
	type InstantiatedPlans,
	type RegisteredPlan
} from './engine.js';

const NO_HOLDS: ReplicaIndexMembershipHolds = new Map();
const NO_PRESETS: readonly DistributedTrustedPreset[] = Object.freeze([]);

class PurposeBuiltIndexMaintenanceRegistry
	implements ReplicaIndexMaintenanceRegistry
{
	readonly #plans = new Map<string, readonly RegisteredPlan[]>();
	/** The last placement of each held index, and what it was placed from. */
	readonly #placements = new Map<
		string,
		{
			readonly inputs: readonly unknown[];
			readonly decision: ReplicaIndexMaintenanceDecision;
		}
	>();
	#nextRegistration = 0;

	registerOperation<TData, TVariables extends GraphqlVariables>(
		artifact: ReplicaOperationArtifact<TData, TVariables>,
		variables: TVariables
	): ReplicaIndexPlanRegistration {
		const canonicalVariables = canonicalizeOperationVariables(artifact, variables);
		const id = `${artifact.id}:${canonicalValue(canonicalVariables)}:${++this.#nextRegistration}`;
		this.#plans.set(id, compilePlans(id, artifact, canonicalVariables));
		this.#placements.clear();
		let active = true;
		return Object.freeze({
			id,
			dispose: () => {
				if (!active) return;
				active = false;
				this.#plans.delete(id);
				this.#placements.clear();
			}
		});
	}

	evaluate(
		snapshot: ReplicaIndexMaintenanceSnapshot,
		layers: readonly ReplicaIndexSemanticLayer[],
		trustedPresets: readonly DistributedTrustedPreset[] = NO_PRESETS,
		holds: ReplicaIndexMembershipHolds = NO_HOLDS
	): readonly ReplicaIndexMaintenanceDecision[] {
		const applied = applyLayers((key) => snapshot.record(key), layers);
		const changed =
			applied.recordChanges.length > 0 ||
			applied.relationshipChanges.length > 0 ||
			applied.allDependencies.size > 0;
		for (const key of this.#placements.keys()) {
			if (!holds.has(key)) this.#placements.delete(key);
		}
		// A plan is only ever affected by a change a layer carries.
		if (!changed && holds.size === 0) return Object.freeze([]);
		const plans = [...this.#plans.values()].flat();
		const plansByIndex = changed
			? instantiatePlans(plans, snapshot, applied)
			: new Map<string, InstantiatedPlans>();
		const decisions: ReplicaIndexMaintenanceDecision[] = [];
		const held = new Map<string, ReplicaIndexMaintenanceDecision>();
		for (const [indexKey, rows] of holds) {
			if (plansByIndex.has(indexKey)) continue;
			const index = snapshot.index(indexKey);
			if (index === undefined) continue;
			// No layer touches this index: unless it or a held row changed, it
			// is placed as it was.
			const placed = this.#placeHeld(
				plans,
				index,
				unchanged(indexKey),
				applied,
				rows,
				trustedPresets
			);
			if (placed.kind !== 'unchanged') held.set(indexKey, placed);
		}
		for (const [indexKey, { index, plans: indexPlans }] of plansByIndex) {
			const affected = indexPlans.filter((plan) => planAffected(plan, index, applied));
			const rows = holds.get(indexKey);
			if (affected.length === 0 && rows === undefined) continue;
			let decision = unchanged(indexKey);
			if (affected.length > 0) {
				const signatures = new Set(affected.map(({ signature }) => signature));
				if (signatures.size !== 1) {
					decisions.push(
						stale(
							indexKey,
							reason(
								'conflicting_index_plan',
								['indexes', indexKey],
								'multiple active artifacts disagree about one semantic index plan'
							)
						)
					);
					continue;
				}
				decision = evaluatePlan(affected[0]!, index, applied, trustedPresets);
			}
			if (rows !== undefined && decision.kind !== 'stale') {
				decision = this.#placeHeld(
					plans,
					index,
					decision,
					applied,
					rows,
					trustedPresets
				);
			}
			decisions.push(decision);
		}
		decisions.push(...held.values());
		return Object.freeze(
			decisions.sort((left, right) => compareCodeUnits(left.indexKey, right.indexKey))
		);
	}

	/**
	 * Insert the rows held in `index` into `decision`. An index no layer
	 * changes keeps its last placement while neither it nor a held row (nor
	 * its parent) changed, so a write elsewhere costs no hold work.
	 */
	#placeHeld(
		plans: readonly RegisteredPlan[],
		index: ReplicaIndexMaintenanceIndex,
		decision: ReplicaIndexMaintenanceDecision,
		applied: AppliedChanges,
		rows: readonly ReplicaIndexMembershipHold[],
		trustedPresets: readonly DistributedTrustedPreset[]
	): ReplicaIndexMaintenanceDecision {
		const reusable = decision.kind === 'unchanged';
		const inputs = [
			index,
			rows,
			trustedPresets,
			...rows.map(({ key }) => applied.records.get(key)?.fields),
			index.metadata.parent === undefined
				? undefined
				: applied.records.get(index.metadata.parent)?.fields
		];
		const previous = this.#placements.get(index.key);
		if (
			reusable &&
			previous !== undefined &&
			previous.inputs.length === inputs.length &&
			previous.inputs.every((input, at) => input === inputs[at])
		) {
			return previous.decision;
		}
		const models = new Set(rows.map(({ model }) => model));
		const holding = plansForIndex(plans, index).filter(
			({ targetModel }) => targetModel !== undefined && models.has(targetModel)
		);
		// Holds never decide an index alone: one they cannot place stays as is.
		const placed =
			new Set(holding.map(({ signature }) => signature)).size === 1
				? holdMemberships(holding[0]!, index, decision, applied, rows, trustedPresets)
				: decision;
		if (reusable) this.#placements.set(index.key, { inputs, decision: placed });
		else this.#placements.delete(index.key);
		return placed;
	}

	clear(): void {
		this.#plans.clear();
		this.#placements.clear();
	}
}

export function createReplicaIndexMaintenanceRegistry(): ReplicaIndexMaintenanceRegistry {
	return new PurposeBuiltIndexMaintenanceRegistry();
}
