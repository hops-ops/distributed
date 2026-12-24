export type FriendshipStatus = 'none' | 'outgoing' | 'incoming' | 'friends' | 'blocked';

export type SocialMember = Readonly<{
	id: string;
	name: string;
	handle: string;
	bio?: string;
	avatarUrl?: string;
	friendship: FriendshipStatus;
	blocked: boolean;
	muted: boolean;
	role?: string;
}>;

export type SocialState = Readonly<{
	members: readonly SocialMember[];
	selfId: string | null;
}>;

export type MailMessage = Readonly<{
	id: string;
	fromName: string;
	subject: string;
	body: string;
	claimed: boolean;
	attachment?: string;
	createdAt: string;
}>;

export type MailState = Readonly<{
	messages: readonly MailMessage[];
}>;
