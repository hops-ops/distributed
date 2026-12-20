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
