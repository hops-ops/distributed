<script lang="ts">
  import { useDomainStore } from '#ui/bind.js';
  import { useDistributedUi } from '#ui/context.js';
  import { requireAuthenticated } from '#ui/auth.js';
  import Compose from './Compose.svelte';
  import MessageCard from './MessageCard.svelte';
  import UnreadBadge from './UnreadBadge.svelte';
  import type { InboxMessage, InboxState } from './types.js';

  let { showCompose = true, filter = 'open' }: { showCompose?: boolean; filter?: 'open' | 'archived' | 'all' } = $props();
  const client = useDistributedUi();
  const { live: inbox } = useDomainStore(() => client, 'inbox', current => {
    const value = current.read?.('inbox') as InboxState | undefined;
    return value ?? { messages: [] };
  });
  let selected = $state<'open' | 'archived' | 'all'>(filter);
  let problem = $state('');

  const visible = $derived(
    inbox.value.messages.filter(message => {
      if (selected === 'all') return true;
      if (selected === 'archived') return message.archived;
      return !message.archived;
    })
  );
  const unread = $derived(inbox.value.messages.filter(message => message.unread && !message.archived).length);

  async function markRead(message: InboxMessage) {
    problem = '';
    const denied = requireAuthenticated(client.session());
    const result = await inbox.store.mutate(
      'inbox.mark_read',
      { message_id: message.message_id },
      state => ({
        messages: state.messages.map(item =>
          item.message_id === message.message_id ? { ...item, unread: false } : item
        )
      }),
      { authorize: () => denied }
    );
    if (result.status !== 'succeeded') problem = result.message;
  }

  async function archive(message: InboxMessage) {
    problem = '';
    const denied = requireAuthenticated(client.session());
    const result = await inbox.store.mutate(
      'inbox.archive',
      { message_id: message.message_id },
      state => ({
        messages: state.messages.map(item =>
          item.message_id === message.message_id ? { ...item, archived: true, unread: false } : item
        )
      }),
      { authorize: () => denied }
    );
    if (result.status !== 'succeeded') problem = result.message;
  }
</script>

<section class="dui inbox">
  <header class="dui-row title">
    <div>
      <h1>Inbox</h1>
      <p class="dui-muted">
        {client.session().displayName ?? 'Signed out'}
        · {inbox.connection}
        {#if inbox.snapshot.refreshing} · refreshing{/if}
      </p>
    </div>
    <UnreadBadge count={unread} />
  </header>

  <div class="dui-row tabs">
    {#each [['open', 'Open'], ['archived', 'Archived'], ['all', 'All']] as [id, label]}
      <button class="dui-btn" aria-pressed={selected === id} onclick={() => selected = id}>{label}</button>
    {/each}
  </div>

  {#if problem || inbox.error}<p class="dui-error" role="alert">{problem || inbox.error.message}</p>{/if}

  <div class="list">
    {#each visible as message (message.message_id)}
      <MessageCard
        {message}
        pending={inbox.pending.length > 0 && message.unread === false && inbox.snapshot.confirmed.messages.find(item => item.message_id === message.message_id)?.unread}
        onOpen={markRead}
        onArchive={archive}
      />
    {:else}
      <p class="dui-card dui-muted">No messages in this view. Send one, or switch scenario.</p>
    {/each}
  </div>

  {#if showCompose}
    <Compose recipient={client.session().userId === 'alice' ? 'bob' : 'alice'} />
  {/if}
</section>

<style>
  .inbox { display: grid; gap: 1rem; padding: .2rem; }
  .title { justify-content: space-between; align-items: start; }
  h1 { margin: 0; font-size: 1.4rem; }
  p { margin: .2rem 0 0; }
  .tabs { flex-wrap: wrap; }
  .list { display: grid; gap: .7rem; }
  button[aria-pressed='true'] { border-color: var(--dui-accent); }
</style>
