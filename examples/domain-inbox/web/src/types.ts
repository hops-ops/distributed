export type InboxMessage = Readonly<{
  message_id: string;
  recipient_id: string;
  sender_id: string;
  subject: string;
  body: string;
  unread: boolean;
  archived: boolean;
  sent_at: string;
}>;

export type InboxState = Readonly<{
  messages: readonly InboxMessage[];
}>;

export type InboxStats = Readonly<{
  unread: number;
  archived: number;
  total: number;
}>;
