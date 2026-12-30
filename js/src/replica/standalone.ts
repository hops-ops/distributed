import { replicaCommandIndexMaintenance } from './command-runtime/symbols.js';
import type { ReplicaCommandAuthorityHost } from './command-runtime/types.js';
import { createDistributedReplica as createReplica } from './distributed-replica/index.js';
import { createReplicaIndexMaintenanceRegistry } from './index-maintenance/registry.js';
import type { DistributedReplica, DistributedReplicaOptions } from './types.js';

/**
 * The replica of the framework-neutral entry, which ships the list rules
 * itself: it takes optimistic layers from the start, without a command
 * runtime. A framework client constructs the bare replica instead and leaves
 * the rules to its command runtime.
 */
export function createDistributedReplica(
	options: DistributedReplicaOptions = {}
): DistributedReplica {
	const replica: ReplicaCommandAuthorityHost = createReplica(options);
	replica[replicaCommandIndexMaintenance]!(createReplicaIndexMaintenanceRegistry);
	return replica;
}
