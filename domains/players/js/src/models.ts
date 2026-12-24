export type PresenceStatus = 'online' | 'away' | 'offline';

export type PresenceMember = Readonly<{
	id: string;
	name: string;
	status: PresenceStatus;
	lastSeenAt?: string;
	avatarUrl?: string;
}>;

export type PresenceState = Readonly<{
	members: readonly PresenceMember[];
	selfId: string | null;
}>;
