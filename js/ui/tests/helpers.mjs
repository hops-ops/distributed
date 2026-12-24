import { readdir } from 'node:fs/promises';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

import { createMemoryUiClient, createDefaultWorld } from '../dist/runtime/memory-client.js';

export const dist = join(dirname(fileURLToPath(import.meta.url)), '..', 'dist');

export async function listServerComponents() {
	const files = [];
	async function walk(directory) {
		for (const entry of await readdir(directory, { withFileTypes: true })) {
			const path = join(directory, entry.name);
			if (entry.isDirectory()) await walk(path);
			else if (entry.name.endsWith('.svelte.server.js')) files.push(path);
		}
	}
	await walk(dist);
	return files;
}

export function demoProps(client = createMemoryUiClient()) {
	const world = createDefaultWorld();
	return {
		client,
		world,
		PresenceDot: { status: 'online', label: 'Ada is online' },
		OnlineRoster: { client, state: world.presence },
		NotificationBell: { client, state: world.notifications },
		NotificationFeed: { client, state: world.notifications },
		FriendRequestButton: { client, memberId: 'user-mo', state: world.social },
		BlockMuteToggle: { client, memberId: 'user-mo', state: world.social },
		FriendsList: { client, state: world.social },
		MemberCard: { client, member: world.social.members[0], state: world.social },
		CourseProgressBar: { course: world.learning },
		LessonCompleteButton: { client, lessonId: 'les-2', course: world.learning },
		CourseOutline: { client, course: world.learning },
		CertificateBadge: { course: world.learning, holder: 'Ada' },
		CommunityFeed: { client, state: world.community },
		PostComposer: { client, state: world.community },
		CommentThread: { client, post: world.community.posts[0], state: world.community },
		ReactionBar: { client, post: world.community.posts[0], state: world.community },
		PointsBadge: { points: world.engagement.points, level: world.engagement.level },
		StreakCounter: { days: world.engagement.streakDays, activeToday: true },
		LeaderboardTable: { client, state: world.engagement },
		OrgSwitcher: { client, state: world.access },
		InviteMemberForm: { client, state: world.access },
		MemberRoleSelect: { client, memberId: 'user-self', state: world.access },
		FeatureGate: { enabled: true },
		PartyRoster: { client, state: world.party },
		PartyInviteBanner: { client, state: world.party },
		MatchQueueButton: { client, state: world.match },
		LobbyReadyCheck: { client, state: { ...world.match, status: 'proposed', proposal: { id: 'p1', expiresAt: '', accepted: [], declined: [] } } },
		TradeWindow: { client, state: world.trade },
		InventoryGrid: { client, state: world.inventory },
		WalletBalance: { client, state: world.wallet },
		PlayerMailInbox: { client, state: world.mail }
	};
}

export async function loadServer(namePath) {
	return (await import(pathToFileURL(namePath).href)).default;
}
