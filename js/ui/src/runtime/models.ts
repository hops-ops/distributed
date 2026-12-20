/** Domain read models consumed by the UI components. */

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

export type NotificationItem = Readonly<{
	id: string;
	title: string;
	body: string;
	createdAt: string;
	read: boolean;
	href?: string;
}>;

export type NotificationState = Readonly<{
	items: readonly NotificationItem[];
}>;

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

export type Lesson = Readonly<{
	id: string;
	title: string;
	completed: boolean;
}>;

export type CourseModule = Readonly<{
	id: string;
	title: string;
	lessons: readonly Lesson[];
}>;

export type CourseState = Readonly<{
	courseId: string;
	title: string;
	modules: readonly CourseModule[];
	certificateId: string | null;
	completedAt: string | null;
}>;

export type Reaction = Readonly<{
	emoji: string;
	count: number;
	reacted: boolean;
}>;

export type Comment = Readonly<{
	id: string;
	authorId: string;
	authorName: string;
	body: string;
	createdAt: string;
	pending?: boolean;
}>;

export type CommunityPost = Readonly<{
	id: string;
	authorId: string;
	authorName: string;
	body: string;
	createdAt: string;
	category: string;
	reactions: readonly Reaction[];
	comments: readonly Comment[];
	pending?: boolean;
}>;

export type CommunityState = Readonly<{
	spaceId: string;
	categories: readonly string[];
	posts: readonly CommunityPost[];
}>;

export type LeaderboardRow = Readonly<{
	rank: number;
	memberId: string;
	name: string;
	points: number;
	level: number;
}>;

export type EngagementState = Readonly<{
	points: number;
	level: number;
	streakDays: number;
	streakActiveToday: boolean;
	leaderboard: readonly LeaderboardRow[];
}>;

export type OrgMembership = Readonly<{
	id: string;
	name: string;
	role: string;
}>;

export type OrgMember = Readonly<{
	id: string;
	name: string;
	email: string;
	role: string;
}>;

export type AccessState = Readonly<{
	orgs: readonly OrgMembership[];
	currentOrgId: string | null;
	members: readonly OrgMember[];
	features: Readonly<Record<string, boolean>>;
	roles: readonly string[];
}>;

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

export type TradeOfferItem = Readonly<{
	itemId: string;
	name: string;
	quantity: number;
}>;

export type TradeState = Readonly<{
	tradeId: string | null;
	partnerName: string | null;
	mine: readonly TradeOfferItem[];
	theirs: readonly TradeOfferItem[];
	myLocked: boolean;
	theirLocked: boolean;
	myConfirmed: boolean;
	theirConfirmed: boolean;
	status: 'idle' | 'open' | 'locked' | 'completed' | 'cancelled';
}>;

export type InventoryItem = Readonly<{
	id: string;
	name: string;
	quantity: number;
	slot: number;
	icon?: string;
}>;

export type InventoryState = Readonly<{
	slots: number;
	items: readonly InventoryItem[];
}>;

export type WalletState = Readonly<{
	currency: string;
	balance: number;
	pending: number;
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

export type CommunityWorld = Readonly<{
	presence: PresenceState;
	notifications: NotificationState;
	social: SocialState;
	learning: CourseState;
	community: CommunityState;
	engagement: EngagementState;
	access: AccessState;
	party: PartyState;
	match: MatchState;
	trade: TradeState;
	inventory: InventoryState;
	wallet: WalletState;
	mail: MailState;
}>;
