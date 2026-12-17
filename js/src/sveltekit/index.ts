export { authFromPageData, type PageGraphqlData } from './auth.js';
export {
	createDistributedLeaderboardStore,
	loadDistributedLeaderboard,
	useDistributedLeaderboard,
	type DistributedLeaderboardLive,
	type DistributedLeaderboardOperation,
	type DistributedLeaderboardSnapshot,
	type DistributedLeaderboardStore,
	type UseDistributedLeaderboardOptions
} from './leaderboard.js';
export {
	distributedReloadLifecycle,
	registerDistributedReloadClient,
	registerDistributedReloadState,
	validateDistributedReloadLocation,
	validateDistributedReloadState,
	type DistributedReloadLifecycle,
	type DistributedReloadOptions,
	type DistributedReloadStateDeclaration
} from './lifecycle.js';
export {
	parseDistributedGenerationEnvelope,
	type DistributedGenerationEnvelope
} from '../generation.js';

export {
	defineDistributedBoundaryBinding,
	defineDistributedBoundaryOperation,
	resolveDistributedBoundaryVariables,
	type DistributedBoundaryBinding,
	type DistributedBoundaryOperation,
	type DistributedBoundaryPlan,
	type DistributedBoundaryVariableContext,
	type DistributedBoundaryVariableSource,
	type DistributedBoundaryVariableSources
} from './boundary-variables.js';
export type { DistributedSearchParamSource, DistributedSearchScalar } from './search-variables.js';
export {
	constant,
	defineGraphqlIslandBindings,
	forwardedProp,
	omitVariable,
	routeParam,
	searchParam,
	sessionClaim
} from './island-bindings.js';
export {
	DistributedSvelteKitBoundaryController,
	type DistributedSvelteKitBoundaryInstance,
	type DistributedSvelteKitBoundaryLocation,
	type DistributedSvelteKitLocationContext,
	type SveltekitBoundaryLifecycleDiagnostic,
	type SveltekitBoundaryRetention
} from './boundary-lifecycle.js';
export {
	defineDistributedSvelteKitOperation,
	provideDistributedSvelteKitClient,
	retainDistributedSvelteKitBoundary,
	useDistributedLiveConnection,
	useDistributedSvelteKitClient,
	useDistributedSvelteKitCommands
} from './context.js';
export {
	bindSveltekitOperation,
	createPageDataSessionSource,
	createDistributedSvelteKit,
	sessionSourceFromPageData,
	type CreateDistributedSvelteKitOptions,
	type DistributedSvelteKitClient,
	type SveltekitBoundOperation,
	type SveltekitBoundBoundaryOperation,
	type SveltekitDistributedPageData,
	type SveltekitPageDataSessionSource,
	type SveltekitPageDataSource,
	type SveltekitQuerySnapshot,
	type SveltekitQueryStore,
	type SveltekitWindowOperation,
	type UseSveltekitOperationOptions
} from './replica.js';
export type {
	SveltekitWindowSnapshot,
	SveltekitWindowStore,
	UseSveltekitWindowOptions
} from './window.js';
// The framework-neutral client contracts, under this entry's names.
export type {
	DistributedCommandRuntimeFactory as SveltekitCommandRuntimeFactory,
	DistributedCommandRuntimeFactoryOptions as SveltekitCommandRuntimeFactoryOptions,
	DistributedCommandRuntimeLike as SveltekitCommandRuntimeLike,
	DistributedHydrationAuthority as SveltekitReplicaAuthority,
	DistributedHydration as SveltekitReplicaHydration,
	DistributedSessionSource as SveltekitSessionSource
} from '../client.js';
export {
	createDistributedSvelteKitServer,
	type CreateDistributedSvelteKitServerOptions,
	type DistributedSvelteKitServer,
	type SveltekitServerLoadEventLike
} from './server-replica.js';
