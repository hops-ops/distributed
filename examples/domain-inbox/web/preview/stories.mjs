import Inbox from '../src/Inbox.svelte';
import Compose from '../src/Compose.svelte';
import MessageCard from '../src/MessageCard.svelte';
import UnreadBadge from '../src/UnreadBadge.svelte';
import inboxSource from '../src/Inbox.svelte?source';
import composeSource from '../src/Compose.svelte?source';
import cardSource from '../src/MessageCard.svelte?source';
import badgeSource from '../src/UnreadBadge.svelte?source';

export const title = 'Inbox';

export const stories = [
  {
    id: 'inbox',
    name: 'Inbox',
    description: 'Seeded messages for the current actor, with optimistic mark-read and archive.',
    component: Inbox,
    props: { showCompose: true, filter: 'open' },
    components: [
      { name: 'Inbox.svelte', path: 'web/src/Inbox.svelte', source: inboxSource },
      { name: 'MessageCard.svelte', path: 'web/src/MessageCard.svelte', source: cardSource },
      { name: 'Compose.svelte', path: 'web/src/Compose.svelte', source: composeSource }
    ]
  },
  {
    id: 'compose',
    name: 'Compose',
    description: 'Send a message through the UiClient command path.',
    component: Compose,
    props: { recipient: 'bob' },
    components: [{ name: 'Compose.svelte', path: 'web/src/Compose.svelte', source: composeSource }]
  },
  {
    id: 'card',
    name: 'Message card',
    description: 'A single unread card. Actions still go through the fixture host.',
    component: MessageCard,
    props: {
      message: {
        message_id: 'm-standup',
        recipient_id: 'alice',
        sender_id: 'bob',
        subject: 'Standup notes',
        body: 'Ship the workbench against the fixture host.',
        unread: true,
        archived: false,
        sent_at: '09:12'
      }
    },
    components: [{ name: 'MessageCard.svelte', path: 'web/src/MessageCard.svelte', source: cardSource }]
  },
  {
    id: 'badge',
    name: 'Unread badge',
    description: 'Presentational unread count using the package stylesheet.',
    component: UnreadBadge,
    props: { count: 3 },
    components: [{ name: 'UnreadBadge.svelte', path: 'web/src/UnreadBadge.svelte', source: badgeSource }]
  },
  {
    id: 'archived',
    name: 'Archived inbox',
    description: 'Same Inbox component with the archived filter selected.',
    component: Inbox,
    props: { showCompose: false, filter: 'archived' },
    components: [{ name: 'Inbox.svelte', path: 'web/src/Inbox.svelte', source: inboxSource }]
  }
];
