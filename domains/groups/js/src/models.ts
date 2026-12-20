export type PartyMember = Readonly<{
	id: string;
	name: string;
	ready: boolean;
	leader: boolean;
}>;

export type PartyInvite = Readonly<{
	id: string;
	fromId: string;
	fromName: string;
	partyId: string;
}>;

export type PartyState = Readonly<{
	partyId: string | null;
	members: readonly PartyMember[];
	invites: readonly PartyInvite[];
	selfId: string | null;
}>;
