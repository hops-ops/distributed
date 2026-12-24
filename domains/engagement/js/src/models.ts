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
