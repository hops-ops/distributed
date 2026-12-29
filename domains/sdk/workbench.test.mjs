import assert from 'node:assert/strict';
import { test } from 'node:test';
import { startPreview } from './preview/server.mjs';
import { createInboxRuntime } from '../../examples/domain-inbox/web/preview/runtime.mjs';

test('the sample inbox host seeds fixtures and executes commands', async () => {
  const runtime = createInboxRuntime();
  const catalog = await runtime.control({ scenario: 'unread', actor: 'alice' });
  assert.equal(catalog.session.userId, 'alice');
  const inbox = await runtime.read({ channel: 'inbox' });
  assert.equal(inbox.state.messages.length, 2);
  const marked = await runtime.execute({
    commandId: 'cmd-1',
    name: 'inbox.mark_read',
    input: { message_id: 'm-standup' }
  });
  assert.equal(marked.status, 'succeeded');
  const after = await runtime.read({ channel: 'inbox' });
  assert.equal(after.state.messages.find(item => item.message_id === 'm-standup').unread, false);
  runtime.close();
});

test('the workbench serves the sample package shell', async t => {
  const preview = await startPreview({
    root: new URL('../../examples/domain-inbox/web', import.meta.url).pathname,
    port: 0,
    live: true,
    contract: { title: 'inbox', operations: [] }
  });
  t.after(() => preview.close());
  const page = await fetch(preview.url);
  assert.equal(page.status, 200);
  const html = await page.text();
  assert.match(html, /preview\.js/);
  const catalog = await fetch(new URL('/__preview/workbench', preview.url), {
    headers: { host: new URL(preview.url).host }
  });
  assert.equal(catalog.status, 200);
  const body = await catalog.json();
  assert.equal(body.scenario, 'unread');
  assert.ok(body.scenarios.some(item => item.id === 'live-delivery'));
});
