<script lang="ts">
  import { createUiCommandId } from '#ui/ids.js';
  import { useDistributedUi } from '#ui/context.js';
  import { requireAuthenticated } from '#ui/auth.js';

  let { recipient = 'bob' }: { recipient?: string } = $props();
  const client = useDistributedUi();
  let to = $state(recipient);
  let subject = $state('');
  let body = $state('');
  let status = $state('');
  let problem = $state('');
  let sending = $state(false);

  async function submit(event: Event) {
    event.preventDefault();
    const denied = requireAuthenticated(client.session());
    if (denied) {
      problem = denied.message;
      return;
    }
    sending = true;
    problem = '';
    status = 'Sending…';
    const commandId = createUiCommandId();
    const result = await client.execute({
      commandId,
      name: 'inbox.send',
      input: {
        message_id: commandId,
        recipient_id: to,
        subject,
        body
      }
    });
    sending = false;
    if (result.status === 'succeeded') {
      status = 'Delivered to ' + to;
      subject = '';
      body = '';
      return;
    }
    status = '';
    problem = result.message;
  }
</script>

<form class="dui-card dui-stack" onsubmit={submit}>
  <h2>Compose</h2>
  <label>To
    <select class="dui-select" bind:value={to}>
      <option value="alice">Alice</option>
      <option value="bob">Bob</option>
      <option value="carol">Carol</option>
    </select>
  </label>
  <label>Subject
    <input class="dui-input" bind:value={subject} maxlength="80" required />
  </label>
  <label>Message
    <textarea class="dui-textarea" bind:value={body} maxlength="2000" rows="4" required></textarea>
  </label>
  <button class="dui-btn dui-btn-primary" disabled={sending}>Send message</button>
  {#if status}<p class="dui-muted" role="status">{status}</p>{/if}
  {#if problem}<p class="dui-error" role="alert">{problem}</p>{/if}
</form>

<style>
  h2 { margin: 0; font-size: 1.05rem; }
  label { display: grid; gap: .3rem; font-size: .82rem; color: var(--dui-muted); }
</style>
