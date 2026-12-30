import type { ReplicaIndexMaintenanceReason } from './types.js';

/** Apart from the rules, which the replica does not import. */
export function formatReplicaIndexStaleReason(
	reasonValue: ReplicaIndexMaintenanceReason
): string {
	const path =
		reasonValue.path.length === 0
			? ''
			: `:${reasonValue.path.map(String).join('.')}`;
	return `query-plan:${reasonValue.code}${path}`;
}
