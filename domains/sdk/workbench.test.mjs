import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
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

test('the workbench serves a fixture host shell', async t => {
  const root = mkdtempSync(join(tmpdir(), 'distributed-workbench-'));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  mkdirSync(join(root, 'preview'));
  writeFileSync(join(root, 'package.json'), JSON.stringify({ name: 'workbench-fixture', type: 'module' }));
  symlinkSync(join(import.meta.dirname, 'node_modules'), join(root, 'node_modules'));
  writeFileSync(join(root, 'preview/Badge.svelte'), '<span>Ready</span>');
  writeFileSync(join(root, 'preview/stories.mjs'), `
    import Badge from './Badge.svelte';
    export const title = 'Fixture';
    export const stories = [{ id: 'badge', name: 'Badge', component: Badge }];
  `);
  writeFileSync(join(root, 'preview/host.mjs'), `
    import { createInboxRuntime } from ${JSON.stringify(new URL('../../examples/domain-inbox/web/preview/runtime.mjs', import.meta.url).href)};
    export async function startHost() {
      const runtime = createInboxRuntime();
      await runtime.control({ scenario: 'unread', actor: 'alice' });
      return {
        workbench: runtime,
        request: (path, body) => runtime.request(path, body),
        describe: () => runtime.describe(),
        close: () => runtime.close()
      };
    }
  `);

  const preview = await startPreview({
    root,
    port: 0,
    live: true,
    contract: { title: 'inbox', operations: [] }
  });
  t.after(() => preview.close());
  const page = await fetch(preview.url);
  assert.equal(page.status, 200);
  const html = await page.text();
  assert.match(html, /preview\.js/);
  const bundle = await fetch(new URL('/preview.js', preview.url));
  assert.equal(bundle.status, 200);
  assert.match(await bundle.text(), /Domain workbench|Fixture/);
  const catalog = await fetch(new URL('/__preview/workbench', preview.url), {
    headers: { host: new URL(preview.url).host }
  });
  assert.equal(catalog.status, 200);
  const body = await catalog.json();
  assert.equal(body.scenario, 'unread');
  assert.ok(body.scenarios.some(item => item.id === 'live-delivery'));
});
