/** The in-memory demo combines the individual domain contracts. */
import type { PresenceState } from '../domains/players/models.js';
import type { NotificationState } from '../domains/notifications/models.js';
import type { SocialState, MailState } from '../domains/relationships/models.js';
import type { CourseState } from '../domains/learning/models.js';
import type { CommunityState } from '../domains/community/models.js';
import type { EngagementState } from '../domains/engagement/models.js';
import type { AccessState } from '../domains/access/models.js';
import type { PartyState } from '../domains/groups/models.js';
import type { MatchState } from '../domains/matches/models.js';
import type { TradeState, InventoryState, WalletState } from '../domains/economy/models.js';

export type * from '../domains/players/models.js';
export type * from '../domains/notifications/models.js';
export type * from '../domains/relationships/models.js';
export type * from '../domains/learning/models.js';
export type * from '../domains/community/models.js';
export type * from '../domains/engagement/models.js';
export type * from '../domains/access/models.js';
export type * from '../domains/groups/models.js';
export type * from '../domains/matches/models.js';
export type * from '../domains/economy/models.js';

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
