import { GraphqlHttpError } from '@hops-ops/distributed';
import { distributed, publicGraphqlUrl } from '$lib/server/distributed';

const signedOut = { session: null, accessToken: null, engineRole: null, gqlError: null, graphqlUrl: publicGraphqlUrl() };

/**
 * Session + the SSR seed of every generated `@load` query on the route
 * (`$distributed`). Signed-out visitors run no GraphQL.
 *
 * The API Bearer is minted on every session read (or is the provider's
 * access token, which this demo does not refresh), so there is nothing to
 * renew: a credential the API refuses (401) renders as signed out, and the
 * sign-in form on `/` replaces the session.
 */
export const load = async (event) => {
	const session = await event.locals.auth();
	if (!session?.user) return signedOut;
	try {
		return { ...(await distributed.load(event)), graphqlUrl: publicGraphqlUrl() };
	} catch (error) {
		if (error instanceof GraphqlHttpError && error.status === 401) return signedOut;
		throw error;
	}
};
