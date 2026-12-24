import { createUiCommandId } from './ids.js';
import type {
	AccessState,
	CommunityState,
	CommunityWorld,
	CourseState,
	EngagementState,
	InventoryState,
	MailState,
	MatchState,
	NotificationState,
	PartyState,
	PresenceState,
	SocialState,
	TradeState,
	WalletState
} from './models.js';
import type {
	UiClient,
	UiCommandRequest,
	UiCommandResult,
	UiConnectionState,
	UiLiveEvent,
	UiSession
} from './types.js';

export type MemoryClientOptions = Readonly<{
	session?: UiSession;
	world?: Partial<CommunityWorld>;
	reject?: ReadonlySet<string> | readonly string[];
	fail?: ReadonlySet<string> | readonly string[];
	delayMs?: number;
}>;

const defaultSession: UiSession = {
	userId: 'user-self',
	displayName: 'You',
	role: 'member',
	tenantId: 'org-1',
	status: 'authenticated'
};

export function createDefaultWorld(selfId = 'user-self'): CommunityWorld {
	return {
		presence: {
			selfId,
			members: [
				{ id: selfId, name: 'You', status: 'online' },
				{ id: 'user-ada', name: 'Ada', status: 'online' },
				{ id: 'user-lin', name: 'Lin', status: 'away' },
				{ id: 'user-mo', name: 'Mo', status: 'offline' }
			]
		},
		notifications: {
			items: [
				{
					id: 'n1',
					title: 'Ada mentioned you',
					body: 'Come look at the pit board.',
					createdAt: '2026-12-19T18:00:00.000Z',
					read: false
				},
				{
					id: 'n2',
					title: 'Lesson unlocked',
					body: 'Doorway tactics is ready.',
					createdAt: '2026-12-19T16:00:00.000Z',
					read: true
				}
			]
		},
		social: {
			selfId,
			members: [
				{
					id: 'user-ada',
					name: 'Ada',
					handle: 'ada',
					bio: 'Room scout',
					friendship: 'friends',
					blocked: false,
					muted: false,
					role: 'moderator'
				},
				{
					id: 'user-lin',
					name: 'Lin',
					handle: 'lin',
					friendship: 'incoming',
					blocked: false,
					muted: false
				},
				{
					id: 'user-mo',
					name: 'Mo',
					handle: 'mo',
					friendship: 'none',
					blocked: false,
					muted: true
				}
			]
		},
		learning: {
			courseId: 'course-pit',
			title: 'Mob Pit basics',
			certificateId: null,
			completedAt: null,
			modules: [
				{
					id: 'mod-1',
					title: 'Movement',
					lessons: [
						{ id: 'les-1', title: 'Walk the grid', completed: true },
						{ id: 'les-2', title: 'Doorways', completed: false }
					]
				},
				{
					id: 'mod-2',
					title: 'Combat',
					lessons: [{ id: 'les-3', title: 'Telegraphs', completed: false }]
				}
			]
		},
		community: {
			spaceId: 'space-pit',
			categories: ['general', 'lfg', 'guides'],
			posts: [
				{
					id: 'post-1',
					authorId: 'user-ada',
					authorName: 'Ada',
					body: 'Hood boss is up in pit.2.1.',
					createdAt: '2026-12-19T17:00:00.000Z',
					category: 'lfg',
					reactions: [
						{ emoji: '🔥', count: 2, reacted: false },
						{ emoji: '👍', count: 1, reacted: true }
					],
					comments: [
						{
							id: 'c1',
							authorId: 'user-lin',
							authorName: 'Lin',
							body: 'On my way.',
							createdAt: '2026-12-19T17:05:00.000Z'
						}
					]
				}
			]
		},
		engagement: {
			points: 120,
			level: 3,
			streakDays: 4,
			streakActiveToday: true,
			leaderboard: [
				{ rank: 1, memberId: 'user-ada', name: 'Ada', points: 240, level: 5 },
				{ rank: 2, memberId: selfId, name: 'You', points: 120, level: 3 },
				{ rank: 3, memberId: 'user-lin', name: 'Lin', points: 90, level: 2 }
			]
		},
		access: {
			currentOrgId: 'org-1',
			roles: ['member', 'moderator', 'admin'],
			features: { certificates: true, trading: true, mail: true },
			orgs: [
				{ id: 'org-1', name: 'Pit Guild', role: 'member' },
				{ id: 'org-2', name: 'Night Watch', role: 'admin' }
			],
			members: [
				{ id: selfId, name: 'You', email: 'you@example.test', role: 'member' },
				{ id: 'user-ada', name: 'Ada', email: 'ada@example.test', role: 'moderator' }
			]
		},
		party: {
			selfId,
			partyId: 'party-1',
			members: [
				{ id: selfId, name: 'You', ready: false, leader: true },
				{ id: 'user-ada', name: 'Ada', ready: true, leader: false }
			],
			invites: [
				{ id: 'inv-1', fromId: 'user-lin', fromName: 'Lin', partyId: 'party-2' }
			]
		},
		match: {
			status: 'idle',
			queuedAt: null,
			proposal: null,
			countdownSeconds: 0,
			lobby: []
		},
		trade: {
			tradeId: 'trade-1',
			partnerName: 'Ada',
			mine: [{ itemId: 'ore', name: 'Iron ore', quantity: 2 }],
			theirs: [{ itemId: 'potion', name: 'Health potion', quantity: 1 }],
			myLocked: false,
			theirLocked: false,
			myConfirmed: false,
			theirConfirmed: false,
			status: 'open'
		},
		inventory: {
			slots: 8,
			items: [
				{ id: 'ore', name: 'Iron ore', quantity: 4, slot: 0 },
				{ id: 'potion', name: 'Health potion', quantity: 2, slot: 1 }
			]
		},
		wallet: { currency: 'gold', balance: 350, pending: 0 },
		mail: {
			messages: [
				{
					id: 'mail-1',
					fromName: 'Quartermaster',
					subject: 'Pit stipend',
					body: 'Your weekly gold is attached.',
					claimed: false,
					attachment: '25 gold',
					createdAt: '2026-12-19T12:00:00.000Z'
				}
			]
		}
	};
}

function asSet(value: ReadonlySet<string> | readonly string[] | undefined): Set<string> {
	if (value === undefined) return new Set();
	return value instanceof Set ? new Set(value) : new Set(value);
}

function cloneWorld(world: CommunityWorld): CommunityWorld {
	return structuredClone(world);
}

export type MemoryUiClient = UiClient &
	Readonly<{
		world(): CommunityWorld;
		setSession(session: UiSession): void;
		setConnection(state: UiConnectionState): void;
		emit(channel: string, event: UiLiveEvent): void;
		gap(channel: string): void;
		replaceWorld(next: CommunityWorld): void;
		commands: readonly UiCommandRequest[];
	}>;

export function createMemoryUiClient(options: MemoryClientOptions = {}): MemoryUiClient {
	let session = options.session ?? defaultSession;
	let world = cloneWorld({ ...createDefaultWorld(session.userId ?? 'user-self'), ...options.world });
	let connection: UiConnectionState = 'online';
	const reject = asSet(options.reject);
	const fail = asSet(options.fail);
	const seenCommands = new Map<string, UiCommandResult>();
	const live = new Map<string, Set<(event: UiLiveEvent) => void>>();
	const sessionListeners = new Set<(session: UiSession) => void>();
	const connectionListeners = new Set<(state: UiConnectionState) => void>();
	const commands: UiCommandRequest[] = [];
	let snapshotSeq = 0;

	const emit = (channel: string, event: UiLiveEvent): void => {
		const set = live.get(channel);
		if (set === undefined) return;
		for (const listener of [...set]) {
			try {
				listener(event);
			} catch {
				// Observer failures must not change command settlement.
			}
		}
	};

	const snapshot = (channel: string): void => {
		if (!(channel in world)) return;
		snapshotSeq += 1;
		emit(channel, {
			type: 'snapshot',
			payload: world[channel as keyof CommunityWorld],
			eventId: `snap-${channel}-${snapshotSeq}`
		});
	};

	const apply = (request: UiCommandRequest): UiCommandResult => {
		const previous = seenCommands.get(request.commandId);
		if (previous !== undefined) return previous;
		commands.push(request);
		if (session.status !== 'authenticated') {
			const result: UiCommandResult = {
				status: 'rejected',
				commandId: request.commandId,
				code: session.status === 'forbidden' ? 'FORBIDDEN' : 'UNAUTHENTICATED',
				message: session.status === 'forbidden' ? 'Forbidden' : 'Sign in required'
			};
			seenCommands.set(request.commandId, result);
			return result;
		}
		if (reject.has(request.name)) {
			const result: UiCommandResult = {
				status: 'rejected',
				commandId: request.commandId,
				code: 'REJECTED',
				message: `${request.name} was rejected`
			};
			seenCommands.set(request.commandId, result);
			return result;
		}
		if (fail.has(request.name)) {
			const result: UiCommandResult = {
				status: 'failed',
				commandId: request.commandId,
				message: `${request.name} failed`
			};
			seenCommands.set(request.commandId, result);
			return result;
		}

		const input = request.input as Record<string, unknown>;
		switch (request.name) {
			case 'presence.heartbeat': {
				world = {
					...world,
					presence: {
						...world.presence,
						members: world.presence.members.map((member) =>
							member.id === session.userId
								? { ...member, status: (input.status as PresenceState['members'][number]['status']) ?? 'online' }
								: member
						)
					}
				};
				snapshot('presence');
				break;
			}
			case 'notifications.markRead': {
				world = {
					...world,
					notifications: {
						items: world.notifications.items.map((item) =>
							item.id === input.id ? { ...item, read: true } : item
						)
					}
				};
				snapshot('notifications');
				break;
			}
			case 'notifications.markAllRead': {
				world = {
					...world,
					notifications: {
						items: world.notifications.items.map((item) => ({ ...item, read: true }))
					}
				};
				snapshot('notifications');
				break;
			}
			case 'notifications.dismiss': {
				world = {
					...world,
					notifications: {
						items: world.notifications.items.filter((item) => item.id !== input.id)
					}
				};
				snapshot('notifications');
				break;
			}
			case 'social.requestFriend': {
				world = updateMember(world, String(input.memberId), { friendship: 'outgoing' });
				snapshot('social');
				break;
			}
			case 'social.acceptFriend': {
				world = updateMember(world, String(input.memberId), { friendship: 'friends' });
				snapshot('social');
				break;
			}
			case 'social.cancelFriend':
			case 'social.removeFriend': {
				world = updateMember(world, String(input.memberId), { friendship: 'none' });
				snapshot('social');
				break;
			}
			case 'social.block': {
				world = updateMember(world, String(input.memberId), {
					blocked: Boolean(input.blocked),
					friendship: input.blocked ? 'blocked' : 'none'
				});
				snapshot('social');
				break;
			}
			case 'social.mute': {
				world = updateMember(world, String(input.memberId), { muted: Boolean(input.muted) });
				snapshot('social');
				break;
			}
			case 'learning.completeLesson': {
				world = { ...world, learning: completeLesson(world.learning, String(input.lessonId)) };
				snapshot('learning');
				break;
			}
			case 'community.createPost': {
				const post = {
					id: `post-${request.commandId}`,
					authorId: session.userId ?? 'anon',
					authorName: session.displayName ?? 'You',
					body: String(input.body ?? ''),
					createdAt: new Date().toISOString(),
					category: String(input.category ?? 'general'),
					reactions: [
						{ emoji: '👍', count: 0, reacted: false },
						{ emoji: '🔥', count: 0, reacted: false }
					],
					comments: []
				};
				world = {
					...world,
					community: { ...world.community, posts: [post, ...world.community.posts] }
				};
				snapshot('community');
				break;
			}
			case 'community.createComment': {
				world = {
					...world,
					community: {
						...world.community,
						posts: world.community.posts.map((post) =>
							post.id === input.postId
								? {
										...post,
										comments: [
											...post.comments,
											{
												id: `c-${request.commandId}`,
												authorId: session.userId ?? 'anon',
												authorName: session.displayName ?? 'You',
												body: String(input.body ?? ''),
												createdAt: new Date().toISOString()
											}
										]
									}
								: post
						)
					}
				};
				snapshot('community');
				break;
			}
			case 'community.toggleReaction': {
				world = {
					...world,
					community: {
						...world.community,
						posts: world.community.posts.map((post) =>
							post.id === input.postId
								? { ...post, reactions: toggleReaction(post.reactions, String(input.emoji)) }
								: post
						)
					}
				};
				snapshot('community');
				break;
			}
			case 'access.switchOrg': {
				world = { ...world, access: { ...world.access, currentOrgId: String(input.orgId) } };
				snapshot('access');
				break;
			}
			case 'access.inviteMember': {
				world = {
					...world,
					access: {
						...world.access,
						members: [
							...world.access.members,
							{
								id: `invite-${request.commandId}`,
								name: String(input.email),
								email: String(input.email),
								role: String(input.role ?? 'member')
							}
						]
					}
				};
				snapshot('access');
				break;
			}
			case 'access.setRole': {
				world = {
					...world,
					access: {
						...world.access,
						members: world.access.members.map((member) =>
							member.id === input.memberId ? { ...member, role: String(input.role) } : member
						)
					}
				};
				snapshot('access');
				break;
			}
			case 'party.invite': {
				snapshot('party');
				break;
			}
			case 'party.accept': {
				world = {
					...world,
					party: {
						...world.party,
						partyId: String(input.partyId ?? 'party-2'),
						invites: world.party.invites.filter((invite) => invite.id !== input.inviteId),
						members: [
							{ id: session.userId ?? 'self', name: session.displayName ?? 'You', ready: false, leader: false },
							{ id: 'user-lin', name: 'Lin', ready: false, leader: true }
						]
					}
				};
				snapshot('party');
				break;
			}
			case 'party.decline': {
				world = {
					...world,
					party: {
						...world.party,
						invites: world.party.invites.filter((invite) => invite.id !== input.inviteId)
					}
				};
				snapshot('party');
				break;
			}
			case 'party.kick': {
				world = {
					...world,
					party: {
						...world.party,
						members: world.party.members.filter((member) => member.id !== input.memberId)
					}
				};
				snapshot('party');
				break;
			}
			case 'party.leave': {
				world = { ...world, party: { ...world.party, partyId: null, members: [] } };
				snapshot('party');
				break;
			}
			case 'party.ready': {
				world = {
					...world,
					party: {
						...world.party,
						members: world.party.members.map((member) =>
							member.id === session.userId ? { ...member, ready: Boolean(input.ready) } : member
						)
					}
				};
				snapshot('party');
				break;
			}
			case 'match.join': {
				world = {
					...world,
					match: {
						...world.match,
						status: 'queued',
						queuedAt: new Date().toISOString()
					}
				};
				snapshot('match');
				break;
			}
			case 'match.cancel': {
				world = {
					...world,
					match: { ...world.match, status: 'idle', queuedAt: null, proposal: null }
				};
				snapshot('match');
				break;
			}
			case 'match.accept': {
				world = {
					...world,
					match: {
						...world.match,
						status: 'ready',
						countdownSeconds: 5,
						proposal:
							world.match.proposal === null
								? null
								: {
										...world.match.proposal,
										accepted: [...world.match.proposal.accepted, session.userId ?? 'self']
									}
					}
				};
				snapshot('match');
				break;
			}
			case 'match.decline': {
				world = {
					...world,
					match: { ...world.match, status: 'idle', proposal: null, countdownSeconds: 0 }
				};
				snapshot('match');
				break;
			}
			case 'trade.offer': {
				world = {
					...world,
					trade: {
						...world.trade,
						mine: [
							...world.trade.mine,
							{
								itemId: String(input.itemId),
								name: String(input.name ?? input.itemId),
								quantity: Number(input.quantity ?? 1)
							}
						]
					}
				};
				snapshot('trade');
				break;
			}
			case 'trade.lock': {
				world = { ...world, trade: { ...world.trade, myLocked: true, status: 'locked' } };
				snapshot('trade');
				break;
			}
			case 'trade.confirm': {
				world = {
					...world,
					trade: { ...world.trade, myConfirmed: true, status: 'completed' }
				};
				snapshot('trade');
				break;
			}
			case 'trade.cancel': {
				world = {
					...world,
					trade: {
						...world.trade,
						status: 'cancelled',
						myLocked: false,
						myConfirmed: false
					}
				};
				snapshot('trade');
				break;
			}
			case 'inventory.transfer': {
				const quantity = Number(input.quantity ?? 1);
				const item = world.inventory.items.find((entry) => entry.id === input.itemId);
				if (!Number.isFinite(quantity) || quantity <= 0 || item === undefined || item.quantity < quantity) {
					const result: UiCommandResult = {
						status: 'rejected',
						commandId: request.commandId,
						code: 'INVALID_TRANSFER',
						message: 'Transfer quantity exceeds available stock'
					};
					seenCommands.set(request.commandId, result);
					return result;
				}
				world = {
					...world,
					inventory: transferItem(world.inventory, String(input.itemId), quantity)
				};
				snapshot('inventory');
				break;
			}
			case 'mail.claim': {
				const message = world.mail.messages.find((entry) => entry.id === input.id);
				if (message === undefined || message.claimed) {
					const result: UiCommandResult = {
						status: 'rejected',
						commandId: request.commandId,
						code: 'ALREADY_CLAIMED',
						message: 'Mail attachment is already claimed'
					};
					seenCommands.set(request.commandId, result);
					return result;
				}
				world = {
					...world,
					mail: {
						messages: world.mail.messages.map((entry) =>
							entry.id === input.id ? { ...entry, claimed: true } : entry
						)
					},
					wallet:
						message.attachment !== undefined
							? { ...world.wallet, balance: world.wallet.balance + 25 }
							: world.wallet
				};
				snapshot('mail');
				snapshot('wallet');
				break;
			}
			default: {
				const result: UiCommandResult = {
					status: 'rejected',
					commandId: request.commandId,
					code: 'UNKNOWN_COMMAND',
					message: `Unknown command ${request.name}`
				};
				seenCommands.set(request.commandId, result);
				return result;
			}
		}

		const result: UiCommandResult = { status: 'succeeded', commandId: request.commandId };
		seenCommands.set(request.commandId, result);
		return result;
	};

	return {
		session: () => session,
		subscribeSession: (listener) => {
			sessionListeners.add(listener);
			return () => sessionListeners.delete(listener);
		},
		connection: () => connection,
		subscribeConnection: (listener) => {
			connectionListeners.add(listener);
			return () => connectionListeners.delete(listener);
		},
		execute: async <TInput, TOutput = unknown>(request: UiCommandRequest<TInput>) => {
			if (options.delayMs !== undefined && options.delayMs > 0) {
				await new Promise((resolve) => setTimeout(resolve, options.delayMs));
			}
			return apply(request) as UiCommandResult<TOutput>;
		},
		subscribeLive: (channel, listener) => {
			let set = live.get(channel);
			if (set === undefined) {
				set = new Set();
				live.set(channel, set);
			}
			set.add(listener);
			return () => set!.delete(listener);
		},
		refresh: async (channel) => {
			snapshot(channel);
		},
		read: (channel) => (channel in world ? world[channel as keyof CommunityWorld] : undefined),
		world: () => world,
		setSession: (next) => {
			session = next;
			for (const listener of [...sessionListeners]) listener(session);
		},
		setConnection: (state) => {
			connection = state;
			for (const listener of [...connectionListeners]) listener(state);
			for (const channel of live.keys()) {
				emit(channel, { type: 'connection', connection: state });
				if (state === 'online') emit(channel, { type: 'reconnect', eventId: createUiCommandId() });
			}
		},
		emit,
		gap: (channel) => {
			emit(channel, { type: 'history_gap', reason: 'retention', eventId: createUiCommandId() });
		},
		replaceWorld: (next) => {
			world = cloneWorld(next);
		},
		commands
	};
}

function updateMember(
	world: CommunityWorld,
	memberId: string,
	patch: Partial<SocialState['members'][number]>
): CommunityWorld {
	return {
		...world,
		social: {
			...world.social,
			members: world.social.members.map((member) =>
				member.id === memberId ? { ...member, ...patch } : member
			)
		}
	};
}

function completeLesson(course: CourseState, lessonId: string): CourseState {
	const modules = course.modules.map((courseModule) => ({
		...courseModule,
		lessons: courseModule.lessons.map((lesson) =>
			lesson.id === lessonId ? { ...lesson, completed: true } : lesson
		)
	}));
	const done = modules.every((courseModule) => courseModule.lessons.every((lesson) => lesson.completed));
	return {
		...course,
		modules,
		certificateId: done ? `cert-${course.courseId}` : course.certificateId,
		completedAt: done ? new Date().toISOString() : course.completedAt
	};
}

function toggleReaction(
	reactions: CommunityState['posts'][number]['reactions'],
	emoji: string
): CommunityState['posts'][number]['reactions'] {
	return reactions.map((reaction) => {
		if (reaction.emoji !== emoji) return reaction;
		const reacted = !reaction.reacted;
		return { ...reaction, reacted, count: Math.max(0, reaction.count + (reacted ? 1 : -1)) };
	});
}

function transferItem(inventory: InventoryState, itemId: string, quantity: number): InventoryState {
	return {
		...inventory,
		items: inventory.items
			.map((item) => (item.id === itemId ? { ...item, quantity: item.quantity - quantity } : item))
			.filter((item) => item.quantity > 0)
	};
}

export type {
	AccessState,
	CommunityState,
	CourseState,
	EngagementState,
	MailState,
	MatchState,
	NotificationState,
	PartyState,
	PresenceState,
	TradeState,
	WalletState
};
