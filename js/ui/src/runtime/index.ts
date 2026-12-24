export { createUiCommandId } from './ids.js';
export { requireAuthenticated, requireRole } from './auth.js';
export { provideDistributedUi, resolveUiClient, useDistributedUi } from './context.js';
export {
	createOptimisticStore,
	OptimisticStore,
	type OptimisticStoreOptions,
	type OptimisticStoreSnapshot
} from './optimistic-store.js';
export { createOptimisticRuneStore, OptimisticRuneStore } from './rune-store.js';
export { createMemoryUiClient, createDefaultWorld, type MemoryUiClient } from './memory-client.js';
export {
	commandResultFromUnknown,
	createReplicaUiClient,
	type ReplicaLike,
	type ReplicaUiAdapterOptions,
	type ReplicaWatchLike
} from './replica-adapter.js';
export { bindDomainStore, seedChannel } from './bind.js';
export { courseProgress, moduleProgress } from '../domains/learning/progress.js';
export type * from './models.js';
export type * from './types.js';
