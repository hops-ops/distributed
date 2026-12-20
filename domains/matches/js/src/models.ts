import type { PartyMember } from '#domains/groups/models.js';

export type MatchQueueStatus = 'idle' | 'queued' | 'proposed' | 'ready' | 'in_match';

export type MatchProposal = Readonly<{
	id: string;
	expiresAt: string;
	accepted: readonly string[];
	declined: readonly string[];
}>;

export type MatchState = Readonly<{
	status: MatchQueueStatus;
	queuedAt: string | null;
	proposal: MatchProposal | null;
	countdownSeconds: number;
	lobby: readonly PartyMember[];
}>;
