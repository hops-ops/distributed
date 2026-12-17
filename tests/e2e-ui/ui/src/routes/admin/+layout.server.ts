import { error } from '@sveltejs/kit';
import {
	createDistributedSvelteKitServer,
	type SveltekitDistributedPageData
} from '@hops-ops/distributed/sveltekit';

import { DISTRIBUTED_BOUNDARY_OPERATIONS } from '$distributed/admin';
import { engineRoleFromGroups, isAdminEngineRole } from '$lib/roles';
import { renderRefusedCredential } from '$lib/server/distributed';
import { graphqlHttpUrl } from '$lib/server/graphql';

import type { LayoutServerLoad } from './$types';

type LoadEvent = Parameters<LayoutServerLoad>[0];
type Session = NonNullable<
	Awaited<ReturnType<LoadEvent['locals']['auth']>>
>;

/**
 * Elevated GraphQL is a separate generated surface and nested client boundary.
 * Role failure happens before the server adapter can issue any GraphQL request.
 */
const distributed = createDistributedSvelteKitServer<Session, LoadEvent>({
	boundaries: DISTRIBUTED_BOUNDARY_OPERATIONS,
	getSession: (event) => event.locals.auth(),
	getRole: (session) => {
		const role = engineRoleFromGroups(session?.user?.groups);
		if (!isAdminEngineRole(role)) {
			error(
				403,
				'Admin role required — sign in as admin (Zitadel: admin / Password1!)'
			);
		}
		return role;
	},
	getUrl: graphqlHttpUrl
});

export const load: LayoutServerLoad = (async (event) => {
	const session = await event.locals.auth();
	return renderRefusedCredential(distributed.load(event), {
		session,
		accessToken: session?.accessToken ?? null,
		engineRole: engineRoleFromGroups(session?.user?.groups)
	});
}) satisfies (event: LoadEvent) => Promise<SveltekitDistributedPageData>;
