import { env } from '$env/dynamic/private';
import { guestAuth, signIn } from '../auth';

export const load = () => ({
	guestAuth: guestAuth(),
	devAuth: env.GAME_DEV_AUTH === '1',
	oidcAuth: Boolean(env.OIDC_ISSUER && env.OIDC_CLIENT_ID && env.OIDC_CLIENT_SECRET)
});

export const actions = { default: signIn };
