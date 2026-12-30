<script lang="ts">
  import type { InboxMessage } from './types.js';

  let {
    message,
    pending = false,
    onOpen,
    onArchive
  }: {
    message: InboxMessage;
    pending?: boolean;
    onOpen?: (message: InboxMessage) => void;
    onArchive?: (message: InboxMessage) => void;
  } = $props();
</script>

<article class="dui-card message" class:unread={message.unread} class:pending>
  <header class="dui-row">
    <strong>{message.subject}</strong>
    {#if message.unread}<span class="pill">Unread</span>{/if}
    {#if pending}<span class="pill wait">Saving</span>{/if}
  </header>
  <p class="dui-muted">From {message.sender_id} · {message.sent_at}</p>
  <p>{message.body}</p>
  <div class="dui-row">
    {#if message.unread}
      <button class="dui-btn dui-btn-primary" onclick={() => onOpen?.(message)}>Mark read</button>
    {/if}
    {#if !message.archived}
      <button class="dui-btn" onclick={() => onArchive?.(message)}>Archive</button>
    {/if}
  </div>
</article>

<style>
  .message { display: grid; gap: .45rem; }
  .message.unread { border-color: var(--dui-accent); }
  .message.pending { opacity: .82; }
  header { justify-content: space-between; }
  p { margin: 0; }
  .pill {
    font-size: .7rem;
    font-weight: 700;
    letter-spacing: .04em;
    text-transform: uppercase;
    color: var(--dui-accent);
  }
  .wait { color: var(--dui-accent-2); }
</style>
