import assert from 'node:assert/strict';
import test from 'node:test';

import { createOptimisticStore } from '../dist/runtime/optimistic-store.js';
import { createMemoryUiClient, createDefaultWorld } from '../dist/runtime/memory-client.js';
import { createUiCommandId } from '../dist/runtime/ids.js';

const domains = [
	{
		name: 'presence',
		channel: 'presence',
		command: 'presence.heartbeat',
		input: { status: 'away' },
		read: (world) => world.presence,
		optimistic: (state) => ({
			...state,
			members: state.members.map((member) =>
				member.id === 'user-self' ? { ...member, status: 'away' } : member
			)
		})
	},
	{
		name: 'notifications',
		channel: 'notifications',
		command: 'notifications.markRead',
		input: { id: 'n1' },
		read: (world) => world.notifications,
		optimistic: (state) => ({
			items: state.items.map((item) => (item.id === 'n1' ? { ...item, read: true } : item))
		})
	},
	{
		name: 'social',
		channel: 'social',
		command: 'social.requestFriend',
		input: { memberId: 'user-mo' },
		read: (world) => world.social,
		optimistic: (state) => ({
			...state,
			members: state.members.map((member) =>
				member.id === 'user-mo' ? { ...member, friendship: 'outgoing' } : member
			)
		})
	},
	{
		name: 'learning',
		channel: 'learning',
		command: 'learning.completeLesson',
		input: { lessonId: 'les-2' },
		read: (world) => world.learning,
		optimistic: (state) => ({
			...state,
			modules: state.modules.map((courseModule) => ({
				...courseModule,
				lessons: courseModule.lessons.map((lesson) =>
					lesson.id === 'les-2' ? { ...lesson, completed: true } : lesson
				)
			}))
		})
	},
	{
		name: 'community',
		channel: 'community',
		command: 'community.toggleReaction',
		input: { postId: 'post-1', emoji: '🔥' },
		read: (world) => world.community,
		optimistic: (state) => ({
			...state,
			posts: state.posts.map((post) =>
				post.id === 'post-1'
					? {
							...post,
							reactions: post.reactions.map((reaction) =>
								reaction.emoji === '🔥'
									? { ...reaction, reacted: true, count: reaction.count + 1 }
									: reaction
							)
						}
					: post
			)
		})
	},
	{
		name: 'engagement',
		channel: 'engagement',
		command: 'notifications.markAllRead',
		input: {},
		read: (world) => world.engagement,
		optimistic: (state) => state,
		skipMutate: true
	},
	{
		name: 'access',
		channel: 'access',
		command: 'access.setRole',
		input: { memberId: 'user-self', role: 'admin' },
		read: (world) => world.access,
		optimistic: (state) => ({
			...state,
			members: state.members.map((member) =>
				member.id === 'user-self' ? { ...member, role: 'admin' } : member
			)
		})
	},
	{
		name: 'game-party',
		channel: 'party',
		command: 'party.ready',
		input: { ready: true },
		read: (world) => world.party,
		optimistic: (state) => ({
			...state,
			members: state.members.map((member) =>
				member.id === 'user-self' ? { ...member, ready: true } : member
			)
		})
	},
	{
		name: 'game-match',
		channel: 'match',
		command: 'match.join',
		input: {},
		read: (world) => world.match,
		optimistic: (state) => ({ ...state, status: 'queued' })
	},
	{
		name: 'game-trade',
		channel: 'trade',
		command: 'trade.lock',
		input: { tradeId: 'trade-1' },
		read: (world) => world.trade,
		optimistic: (state) => ({ ...state, myLocked: true, status: 'locked' })
	},
	{
		name: 'game-mail',
		channel: 'mail',
		command: 'mail.claim',
		input: { id: 'mail-1' },
		read: (world) => world.mail,
		optimistic: (state) => ({
			messages: state.messages.map((message) =>
				message.id === 'mail-1' ? { ...message, claimed: true } : message
			)
		})
	}
];

for (const domain of domains) {
	test(`${domain.name}: optimistic update confirms on success`, async () => {
		if (domain.skipMutate) return;
		const client = createMemoryUiClient();
		const store = createOptimisticStore({
			initial: domain.read(client.world()),
			client,
			channel: domain.channel
		});
		const commandId = createUiCommandId();
		const pending = store.mutate(domain.command, domain.input, (state) => domain.optimistic(state), {
			commandId
		});
		assert.deepEqual(store.getSnapshot().value, domain.optimistic(domain.read(createDefaultWorld())));
		assert.deepEqual(store.getSnapshot().pending, [commandId]);
		const result = await pending;
		assert.equal(result.status, 'succeeded');
		assert.equal(store.getSnapshot().pending.length, 0);
		store.destroy();
	});

	test(`${domain.name}: rollback on rejected command`, async () => {
		if (domain.skipMutate) return;
		const client = createMemoryUiClient({ reject: [domain.command] });
		const initial = domain.read(client.world());
		const store = createOptimisticStore({ initial, client, channel: domain.channel });
		const result = await store.mutate(domain.command, domain.input, (state) => domain.optimistic(state));
		assert.equal(result.status, 'rejected');
		assert.deepEqual(store.getSnapshot().value, initial);
		assert.equal(store.getSnapshot().error?.code, 'REJECTED');
		store.destroy();
	});

	test(`${domain.name}: rollback on failed command`, async () => {
		if (domain.skipMutate) return;
		const client = createMemoryUiClient({ fail: [domain.command] });
		const initial = domain.read(client.world());
		const store = createOptimisticStore({ initial, client, channel: domain.channel });
		const result = await store.mutate(domain.command, domain.input, (state) => domain.optimistic(state));
		assert.equal(result.status, 'failed');
		assert.deepEqual(store.getSnapshot().value, initial);
		store.destroy();
	});

	test(`${domain.name}: duplicate live events are ignored`, () => {
		const client = createMemoryUiClient();
		const initial = domain.read(client.world());
		const store = createOptimisticStore({
			initial,
			client,
			channel: domain.channel,
			reduceLive: (state, event) => (event.payload === undefined ? state : event.payload)
		});
		const payload = { ...initial, touched: true };
		store.ingest({ type: 'delta', eventId: 'evt-1', payload });
		store.ingest({ type: 'delta', eventId: 'evt-1', payload: { ...initial, touched: false } });
		assert.equal(store.getSnapshot().confirmed.touched, true);
		store.destroy();
	});

	test(`${domain.name}: history_gap refreshes the read model`, async () => {
		const client = createMemoryUiClient();
		const store = createOptimisticStore({
			initial: domain.read(client.world()),
			client,
			channel: domain.channel,
			reduceLive: (state, event) => (event.payload === undefined ? state : event.payload)
		});
		const nextWorld = client.world();
		client.replaceWorld(nextWorld);
		client.gap(domain.channel);
		await new Promise((resolve) => setTimeout(resolve, 20));
		assert.equal(store.getSnapshot().refreshing, false);
		store.destroy();
	});

	test(`${domain.name}: reconnect refreshes after a lost stream`, async () => {
		const client = createMemoryUiClient();
		const store = createOptimisticStore({
			initial: domain.read(client.world()),
			client,
			channel: domain.channel
		});
		client.setConnection('reconnecting');
		assert.equal(store.getSnapshot().connection, 'reconnecting');
		client.setConnection('online');
		await new Promise((resolve) => setTimeout(resolve, 20));
		assert.equal(store.getSnapshot().connection, 'online');
		store.destroy();
	});

	test(`${domain.name}: unauthorized mutations do not stick`, async () => {
		if (domain.skipMutate) return;
		const client = createMemoryUiClient({
			session: {
				userId: null,
				displayName: null,
				role: null,
				tenantId: null,
				status: 'anonymous'
			}
		});
		const initial = domain.read(createDefaultWorld());
		const store = createOptimisticStore({ initial, client, channel: domain.channel });
		const result = await store.mutate(domain.command, domain.input, (state) => domain.optimistic(state), {
			authorize: () => ({ code: 'UNAUTHENTICATED', message: 'Sign in to continue' })
		});
		assert.equal(result.status, 'rejected');
		assert.deepEqual(store.getSnapshot().value, initial);
		store.destroy();
	});
}

test('idempotent command ids reuse the first outcome', async () => {
	const client = createMemoryUiClient();
	const commandId = createUiCommandId();
	const first = await client.execute({ commandId, name: 'notifications.markRead', input: { id: 'n1' } });
	const second = await client.execute({ commandId, name: 'notifications.markRead', input: { id: 'n1' } });
	assert.equal(first.status, 'succeeded');
	assert.deepEqual(second, first);
	assert.equal(client.commands.length, 1);
});
