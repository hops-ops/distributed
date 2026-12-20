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
