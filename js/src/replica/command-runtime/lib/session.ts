import { sameSession } from '../../distributed-replica/hydration.js';
import { ReplicaCommandRuntimeError } from '../errors.js';
import type {
	CapturedAuthority,
	ReplicaCommandAuthoritySnapshot,
	ReplicaCommandSession
} from '../types.js';

/**
 * Whose session a command is issued in, if that is now: of the user, in their tenant, whom
 * the server has named to the page. As long as it has named nobody, it is the one that the
 * page hears of first, and that has to be of the `user` for whom a store was opened.
 */
export function commandSession(
	{ generation, scope }: ReplicaCommandAuthoritySnapshot,
	user: string | undefined
): ReplicaCommandSession {
	if (scope === undefined) return { generation, expects: user ?? null };
	return scope.user === undefined ? { generation } : { user: scope.user, tenant: scope.tenant };
}

/**
 * The one place that decides whose command it is. Every command is prepared under an
 * authority before it is sent, each time, and names the scope of that to the server, which
 * refuses it in any other. So it is enough that none is prepared under the authority of
 * another session than it was issued in, for whatever it has waited in between.
 */
export function assertCommandSession(
	{ generation: since, expects, ...issued }: ReplicaCommandSession,
	{ generation, scope }: CapturedAuthority,
	commandId: string
): void {
	// Another scope, in which the server names nobody either, is of another generation.
	const same =
		since === undefined
			? sameSession(issued, scope)
			: since === generation && (expects === undefined || expects === scope.user);
	if (same) return;
	throw new ReplicaCommandRuntimeError(
		expects === undefined
			? 'REPLICA_COMMAND_SCOPE_INVALIDATED'
			: 'REPLICA_COMMAND_AUTHORITY_UNAVAILABLE',
		{ commandId }
	);
}

/** Whether one that has ended so is prepared once more if its user has other rights by then. */
export function mayRepeat(error: unknown): boolean {
	return (
		error instanceof ReplicaCommandRuntimeError &&
		(error.code === 'REPLICA_COMMAND_SCOPE_INVALIDATED' ||
			error.code === 'REPLICA_COMMAND_TRANSPORT_AMBIGUOUS')
	);
}
