import { GraphqlHttpError } from '@hops-ops/distributed';
import {
	createDistributedSvelteKitServer,
	type SveltekitDistributedPageData,
	type SveltekitServerLoadEventLike
} from '@hops-ops/distributed/sveltekit';

import { DISTRIBUTED_BOUNDARY_OPERATIONS } from '$distributed';
import { engineRoleFromGroups } from '$lib/roles';
import { graphqlHttpUrl } from '$lib/server/graphql';

type LoadEvent = SveltekitServerLoadEventLike<App.Locals>;
type Session = NonNullable<
	Awaited<ReturnType<LoadEvent['locals']['auth']>>
>;

/**
 * One root loader owns every compiler-discovered user-safe `@load` operation.
 * A fresh replica is created per request and no GraphQL work runs for routes
 * absent from the generated registry.
 */
export const distributed = createDistributedSvelteKitServer<Session, LoadEvent>({
	boundaries: DISTRIBUTED_BOUNDARY_OPERATIONS,
	getSession: (event) => event.locals.auth(),
	getRole: (session) => engineRoleFromGroups(session?.user?.groups),
	getUrl: graphqlHttpUrl
});

type LoadedPage = SveltekitDistributedPageData & { gqlError: string | null };

/**
 * Auth.js renews the access token before it expires (`auth.ts`), so the API
 * refuses one (401) only when that renewal failed. The page then renders with
 * the refusal in `gqlError`, as any other SSR GraphQL failure; signing out and
 * in again is the user's.
 */
export async function renderRefusedCredential(
	load: Promise<LoadedPage>,
	page: Omit<LoadedPage, 'gqlError'>
): Promise<LoadedPage> {
	try {
		return await load;
	} catch (error) {
		if (error instanceof GraphqlHttpError && error.status === 401) {
			return { ...page, gqlError: error.message };
		}
		throw error;
	}
}
