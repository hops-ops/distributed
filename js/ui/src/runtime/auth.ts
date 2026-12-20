import type { UiErrorState, UiSession } from './types.js';

export function requireAuthenticated(session: UiSession): UiErrorState | undefined {
	if (session.status === 'authenticated' && session.userId !== null) return undefined;
	if (session.status === 'forbidden') {
		return { code: 'FORBIDDEN', message: 'You do not have access to this action' };
	}
	if (session.status === 'expired') {
		return { code: 'SESSION_EXPIRED', message: 'Your session expired. Sign in again.' };
	}
	return { code: 'UNAUTHENTICATED', message: 'Sign in to continue' };
}

export function requireRole(session: UiSession, roles: readonly string[]): UiErrorState | undefined {
	const denied = requireAuthenticated(session);
	if (denied !== undefined) return denied;
	if (session.role !== null && roles.includes(session.role)) return undefined;
	return { code: 'FORBIDDEN', message: 'Your role cannot perform this action' };
}
