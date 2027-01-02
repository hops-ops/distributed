import { sameSession } from '../../distributed-replica/hydration.js';
import { ReplicaCommandRuntimeError } from '../errors.js';
import type { ReplicaCommandAuthoritySnapshot, ReplicaCommandSession } from '../types.js';
import type { PageCommand } from './order.js';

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
	command: PageCommand,
	authority: ReplicaCommandAuthoritySnapshot
): void {
	const { commandId, session } = command;
	if (!isOfSession(session, authority)) {
		throw new ReplicaCommandRuntimeError(
			session.expects === undefined
				? 'REPLICA_COMMAND_SCOPE_INVALIDATED'
				: 'REPLICA_COMMAND_AUTHORITY_UNAVAILABLE',
			{ commandId }
		);
	}
	command.generation = authority.generation;
	// It is known by now whose that is, if it was not as it was issued.
	const { user, tenant } = authority.scope!;
	if (user !== undefined) command.session = { user, tenant };
}

function isOfSession(
	{ generation: since, expects, ...issued }: ReplicaCommandSession,
	{ generation, scope }: ReplicaCommandAuthoritySnapshot
): boolean {
	if (scope === undefined) return false;
	// Another scope, in which the server names nobody either, is of another generation.
	return since === undefined
		? sameSession(issued, scope)
		: since === generation && (expects === undefined || expects === scope.user);
}

/**
 * Whether one that has failed is prepared once more, as it is not kept: if its user has
 * other rights by now. The server decides by these, and runs its id once, whatever became
 * of it before.
 */
export function mayRepeat(
	{ kept, generation, session }: PageCommand,
	error: unknown,
	authority: () => ReplicaCommandAuthoritySnapshot
): boolean {
	const { code } = (error ?? {}) as { code?: unknown };
	return (
		!kept &&
		// Not if its store or its caller has given it up, nor in a runtime that is disposed.
		(code === 'REPLICA_COMMAND_SCOPE_INVALIDATED' || code === 'REPLICA_COMMAND_TRANSPORT_AMBIGUOUS') &&
		generation !== authority().generation &&
		isOfSession(session, authority())
	);
}
