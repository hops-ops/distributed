import type { GraphqlVariables } from '../../types.js';
import type { DistributedTrustedPreset } from '../../protocol.js';
import { canonicalizeOperationVariables } from '../identity/codec.js';
import { compareCodeUnits } from '../../lib/compare-code-units.js';
import type { ReplicaOperationArtifact } from '../types.js';
import type {
	ReplicaIndexMaintenanceDecision,
	ReplicaIndexMaintenanceRegistry,
	ReplicaIndexMembershipHold,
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
	reason,
	stale,
	unchanged,
	type RegisteredPlan
} from './engine.js';

class PurposeBuiltIndexMaintenanceRegistry
	implements ReplicaIndexMaintenanceRegistry
{
	readonly #plans = new Map<string, readonly RegisteredPlan[]>();
	#nextRegistration = 0;

	registerOperation<TData, TVariables extends GraphqlVariables>(
		artifact: ReplicaOperationArtifact<TData, TVariables>,
		variables: TVariables
	): ReplicaIndexPlanRegistration {
		const canonicalVariables = canonicalizeOperationVariables(artifact, variables);
		const id = `${artifact.id}:${canonicalValue(canonicalVariables)}:${++this.#nextRegistration}`;
		this.#plans.set(id, compilePlans(id, artifact, canonicalVariables));
		let active = true;
		return Object.freeze({
			id,
			dispose: () => {
				if (!active) return;
				active = false;
				this.#plans.delete(id);
			}
		});
	}

	evaluate(
		snapshot: ReplicaIndexMaintenanceSnapshot,
		layers: readonly ReplicaIndexSemanticLayer[],
		trustedPresets: readonly DistributedTrustedPreset[] = Object.freeze([]),
		holds: readonly ReplicaIndexMembershipHold[] = Object.freeze([])
	): readonly ReplicaIndexMaintenanceDecision[] {
		const applied = applyLayers((key) => snapshot.record(key), layers);
		if (
			applied.recordChanges.length === 0 &&
			applied.relationshipChanges.length === 0 &&
			applied.allDependencies.size === 0 &&
			holds.length === 0
		) {
			// A plan is only ever affected by a change a layer carries.
			return Object.freeze([]);
		}
		const heldModels = new Set(holds.map(({ model }) => model));
		const plansByIndex = instantiatePlans(
			[...this.#plans.values()].flat(),
			snapshot,
			applied,
			heldModels
		);
		const decisions: ReplicaIndexMaintenanceDecision[] = [];
		for (const [indexKey, { index, plans }] of [...plansByIndex].sort(
			([left], [right]) => compareCodeUnits(left, right)
		)) {
			const affected = plans.filter((plan) => planAffected(plan, index, applied));
			const holding = plans.filter(
				({ targetModel }) =>
					targetModel !== undefined && heldModels.has(targetModel)
			);
			if (affected.length === 0 && holding.length === 0) continue;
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
			// Holds never decide an index alone: one they cannot place stays as is.
			if (
				decision.kind !== 'stale' &&
				new Set(holding.map(({ signature }) => signature)).size === 1
			) {
				decision = holdMemberships(
					holding[0]!,
					index,
					decision,
					applied,
					holds,
					trustedPresets
				);
			}
			decisions.push(decision);
		}
		return Object.freeze(decisions);
	}

	clear(): void {
		this.#plans.clear();
	}
}

export function createReplicaIndexMaintenanceRegistry(): ReplicaIndexMaintenanceRegistry {
	return new PurposeBuiltIndexMaintenanceRegistry();
}
