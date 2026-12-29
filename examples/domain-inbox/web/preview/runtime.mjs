import { spawn } from 'node:child_process';
import { createRequire } from 'node:module';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '../..');

export const ACTORS = [
  { id: 'alice', name: 'Alice' },
  { id: 'bob', name: 'Bob' },
  { id: 'carol', name: 'Carol' },
  { id: 'anonymous', name: 'Signed out' }
];

export const SCENARIOS = [
  { id: 'unread', name: 'Unread pile' },
  { id: 'empty', name: 'Empty inbox' },
  { id: 'mixed', name: 'Read and archived' },
  { id: 'live-delivery', name: 'Incoming delivery' }
];

const seeds = {
  unread: [
    message('m-standup', 'alice', 'bob', 'Standup notes', 'Ship the workbench against the fixture host.', true, false, '09:12'),
    message('m-review', 'alice', 'carol', 'Review the inbox cards', 'Please check optimistic mark-read.', true, false, '09:40'),
    message('m-bob', 'bob', 'alice', 'Lunch?', 'Are you free after the preview?', true, false, '10:02')
  ],
  empty: [],
  mixed: [
    message('m-read', 'alice', 'bob', 'Already read', 'This one is confirmed.', false, false, 'Yesterday'),
    message('m-archive', 'alice', 'carol', 'Archived thread', 'Kept for the archived filter.', false, true, 'Monday'),
    message('m-open', 'alice', 'bob', 'Still open', 'Unread and waiting.', true, false, 'Today')
  ],
  'live-delivery': [
    message('m-open', 'alice', 'bob', 'Waiting on Bob', 'Bob will send a follow-up while you watch.', false, false, 'Now')
  ]
};

function message(message_id, recipient_id, sender_id, subject, body, unread, archived, sent_at) {
  return { message_id, recipient_id, sender_id, subject, body, unread, archived, sent_at };
}

function sessionFor(actor) {
  if (actor === 'anonymous') {
    return { userId: null, displayName: null, status: 'anonymous', role: null, tenantId: null };
  }
  return {
    userId: actor,
    displayName: actor[0].toUpperCase() + actor.slice(1),
    status: 'authenticated',
    role: 'user',
    tenantId: null
  };
}

export function createInboxRuntime() {
  let scenario = 'unread';
  let actor = 'alice';
  let connection = 'online';
  let mode = 'fixture';
  let revision = 1;
  let messages = seeds.unread.map(item => ({ ...item }));
  let liveTimer;
  let liveDelivered = false;
  const listeners = new Set();
  let liveProcess;

  function inboxFor(userId) {
    return { messages: messages.filter(item => item.recipient_id === userId) };
  }

  function statsFor(userId) {
    const rows = inboxFor(userId).messages;
    return {
      unread: rows.filter(item => item.unread && !item.archived).length,
      archived: rows.filter(item => item.archived).length,
      total: rows.length
    };
  }

  function emit(event) {
    for (const listener of [...listeners]) listener(event);
  }

  function publishSnapshots() {
    revision += 1;
    const userId = actor === 'anonymous' ? '' : actor;
    emit({
      kind: 'snapshot',
      channel: 'inbox',
      eventId: 'inbox-' + revision,
      revision: String(revision),
      state: inboxFor(userId)
    });
    emit({
      kind: 'snapshot',
      channel: 'stats',
      eventId: 'stats-' + revision,
      revision: String(revision),
      state: statsFor(userId)
    });
  }

  function catalog() {
    return {
      title: 'Inbox',
      actor,
      scenario,
      connection,
      mode,
      liveAvailable: true,
      actors: ACTORS,
      scenarios: SCENARIOS,
      session: sessionFor(actor)
    };
  }

  function normalize(row) {
    return {
      ...row,
      unread: Boolean(row.unread),
      archived: Boolean(row.archived)
    };
  }

  async function liveQuery(userId) {
    const query = await fetch('http://127.0.0.1:4010/graphql', {
      method: 'POST',
      headers: {
        'content-type': 'application/json',
        'x-user-id': userId,
        'x-roles': 'user'
      },
      body: JSON.stringify({
        query: '{ inbox_messages { message_id recipient_id sender_id subject body unread archived sent_at } }'
      })
    });
    const data = await query.json();
    return (data.data?.inbox_messages ?? []).map(normalize);
  }

  async function pullLive() {
    const userId = actor === 'anonymous' ? 'alice' : actor;
    messages = await liveQuery(userId);
  }

  async function postLive(userId, name, commandId, input) {
    const response = await fetch('http://127.0.0.1:4010/' + name, {
      method: 'POST',
      headers: {
        'content-type': 'application/json',
        'x-user-id': userId,
        'x-roles': 'user'
      },
      body: JSON.stringify({ commandId, input })
    });
    const result = await response.json().catch(() => ({}));
    return { ok: response.ok, result };
  }

  async function waitForLive(predicate) {
    for (let attempt = 0; attempt < 20; attempt++) {
      await pullLive();
      if (predicate(messages)) return;
      await new Promise(resolveWait => setTimeout(resolveWait, 100));
    }
  }

  function commandId() {
    const bytes = crypto.getRandomValues(new Uint8Array(16));
    let timestamp = Date.now();
    for (let index = 5; index >= 0; index -= 1) {
      bytes[index] = timestamp & 0xff;
      timestamp = Math.floor(timestamp / 256);
    }
    bytes[6] = (bytes[6] & 0x0f) | 0x70;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    const hex = [...bytes].map(value => value.toString(16).padStart(2, '0'));
    return `${hex.slice(0, 4).join('')}-${hex.slice(4, 6).join('')}-${hex.slice(6, 8).join('')}-${hex.slice(8, 10).join('')}-${hex.slice(10).join('')}`;
  }

  async function seedLive() {
    for (const item of seeds[scenario] ?? []) {
      const sent = await postLive(item.sender_id, 'inbox.send', commandId(), {
        message_id: item.message_id,
        recipient_id: item.recipient_id,
        subject: item.subject,
        body: item.body
      });
      if (!sent.ok) {
        throw new Error(sent.result.message ?? sent.result.error ?? 'Live seed send failed');
      }
      if (!item.unread || item.archived) {
        await new Promise(resolveWait => setTimeout(resolveWait, 250));
        if (item.archived) {
          await postLive(item.recipient_id, 'inbox.archive', commandId(), { message_id: item.message_id });
        } else if (!item.unread) {
          await postLive(item.recipient_id, 'inbox.mark_read', commandId(), { message_id: item.message_id });
        }
      }
    }
    await waitForLive(rows => (seeds[scenario] ?? []).every(item =>
      item.recipient_id !== actor || rows.some(row => row.message_id === item.message_id)
    ) || actor === 'anonymous');
  }

  async function stopLive() {
    if (!liveProcess) return;
    const child = liveProcess;
    liveProcess = undefined;
    child.kill();
    await new Promise(resolveWait => setTimeout(resolveWait, 200));
  }

  async function startLive({ resetDb = false } = {}) {
    if (liveProcess && !resetDb) return;
    if (resetDb) await stopLive();
    const db = resolve(root, '../../target/inbox-preview.db');
    if (resetDb) {
      const { rm } = await import('node:fs/promises');
      await rm(db, { force: true });
      await rm(db + '-wal', { force: true });
      await rm(db + '-shm', { force: true });
    }
    const child = spawn('cargo', ['run', '--quiet', '-p', 'distributed_domain_inbox', '--bin', 'inbox-preview'], {
      cwd: resolve(root, '../..'),
      env: {
        ...process.env,
        BIND: '127.0.0.1:4010',
        DATABASE_URL: 'sqlite:' + db + '?mode=rwc'
      },
      stdio: ['ignore', 'pipe', 'pipe']
    });
    liveProcess = child;
    const started = Date.now();
    let ready = false;
    while (Date.now() - started < 120_000) {
      if (child.exitCode != null) throw new Error('Live inbox runtime exited (' + child.exitCode + ')');
      try {
        await liveQuery('alice');
        ready = true;
        break;
      } catch {
        await new Promise(resolveWait => setTimeout(resolveWait, 250));
      }
    }
    if (!ready) throw new Error('Live inbox runtime timed out');
    if (resetDb) await seedLive();
    else await pullLive();
  }

  async function liveCommand(body) {
    const { ok, result } = await postLive(actor, body.name, body.commandId, body.input);
    if (!ok) {
      return {
        status: 'rejected',
        commandId: body.commandId,
        code: result.code ?? 'REJECTED',
        message: result.message ?? result.error ?? result.receipt?.reason ?? 'Live command rejected',
        document: 'mutation ' + body.name
      };
    }
    const expected = body.input?.message_id;
    await waitForLive(rows => {
      if (body.name === 'inbox.send') {
        return actor !== body.input?.recipient_id || rows.some(item => item.message_id === expected);
      }
      const row = rows.find(item => item.message_id === expected);
      if (!row) return false;
      if (body.name === 'inbox.mark_read') return !row.unread;
      if (body.name === 'inbox.archive') return row.archived;
      return true;
    });
    publishSnapshots();
    return { status: 'succeeded', commandId: body.commandId, output: result, document: 'mutation ' + body.name };
  }

  function applyFixture(body) {
    const session = sessionFor(actor);
    if (session.status !== 'authenticated') {
      return { status: 'rejected', commandId: body.commandId, code: 'UNAUTHENTICATED', message: 'Sign in to continue', document: 'mutation ' + body.name };
    }
    if (connection !== 'online') {
      return { status: 'failed', commandId: body.commandId, message: 'The fixture host is ' + connection, document: 'mutation ' + body.name };
    }
    const input = body.input ?? {};
    if (body.name === 'inbox.send') {
      if (!input.subject?.trim() || !input.body?.trim()) {
        return { status: 'rejected', commandId: body.commandId, code: 'INVALID', message: 'Subject and body are required', document: 'mutation inbox.send' };
      }
      if (input.recipient_id === actor) {
        return { status: 'rejected', commandId: body.commandId, code: 'INVALID', message: 'A message needs a different recipient', document: 'mutation inbox.send' };
      }
      messages = [...messages, message(input.message_id, input.recipient_id, actor, input.subject.trim(), input.body.trim(), true, false, 'Just now')];
    } else if (body.name === 'inbox.mark_read' || body.name === 'inbox.archive') {
      const current = messages.find(item => item.message_id === input.message_id);
      if (!current) {
        return { status: 'rejected', commandId: body.commandId, code: 'NOT_FOUND', message: 'Message not found', document: 'mutation ' + body.name };
      }
      if (current.recipient_id !== actor) {
        return { status: 'rejected', commandId: body.commandId, code: 'FORBIDDEN', message: 'Only the recipient can change this message', document: 'mutation ' + body.name };
      }
      messages = messages.map(item => item.message_id !== input.message_id ? item : {
        ...item,
        unread: false,
        archived: body.name === 'inbox.archive' ? true : item.archived
      });
    } else {
      return { status: 'rejected', commandId: body.commandId, code: 'UNKNOWN', message: 'Unknown command ' + body.name, document: 'mutation ' + body.name };
    }
    publishSnapshots();
    return { status: 'succeeded', commandId: body.commandId, document: 'mutation ' + body.name };
  }

  function scheduleLiveDelivery() {
    clearTimeout(liveTimer);
    if (scenario !== 'live-delivery' || liveDelivered) return;
    liveTimer = setTimeout(() => {
      if (scenario !== 'live-delivery' || liveDelivered) return;
      liveDelivered = true;
      if (mode === 'live') {
        void postLive('bob', 'inbox.send', commandId(), {
          message_id: 'm-live-delivery',
          recipient_id: 'alice',
          subject: 'On my way',
          body: 'Live subscription: Bob just sent this.'
        }).then(() => waitForLive(rows => rows.some(row => row.message_id === 'm-live-delivery') || actor !== 'alice'))
          .then(() => publishSnapshots());
        return;
      }
      messages = [...messages, message('m-live-delivery', 'alice', 'bob', 'On my way', 'Live subscription: Bob just sent this.', true, false, 'Just now')];
      publishSnapshots();
    }, 1600);
  }

  return {
    catalog,
    subscribe(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    async control(patch = {}) {
      if (patch.reset) {
        scenario = 'unread';
        actor = 'alice';
        connection = 'online';
        mode = 'fixture';
      }
      if (patch.scenario && seeds[patch.scenario]) scenario = patch.scenario;
      if (patch.actor && ACTORS.some(item => item.id === patch.actor)) actor = patch.actor;
      if (patch.connection) connection = patch.connection;
      if (patch.mode === 'live' || patch.mode === 'fixture') mode = patch.mode;
      if (patch.scenario || patch.reset) {
        messages = (seeds[scenario] ?? []).map(item => ({ ...item }));
        liveDelivered = false;
      }
      if (mode === 'live') {
        const resetDb = Boolean(patch.mode === 'live' || patch.scenario || patch.reset);
        await startLive({ resetDb });
        if (!resetDb) await pullLive();
      } else if (patch.mode === 'fixture' || patch.reset) {
        await stopLive();
      }
      emit({ kind: 'session', session: sessionFor(actor) });
      emit({ kind: 'connection', connection });
      publishSnapshots();
      scheduleLiveDelivery();
      return catalog();
    },
    async execute(body) {
      await new Promise(resolveWait => setTimeout(resolveWait, 280));
      if (mode === 'live') return liveCommand(body);
      return applyFixture(body);
    },
    async read({ channel }) {
      const userId = actor === 'anonymous' ? '' : actor;
      if (mode === 'live') await pullLive();
      const state = channel === 'stats' ? statsFor(userId) : inboxFor(userId);
      return {
        channel,
        state,
        revision: String(revision),
        document: channel === 'stats' ? 'query InboxStats' : 'query MyInbox'
      };
    },
    request(path, body) {
      if (path.endsWith('/playground') || path.endsWith('/graphql')) {
        const userId = actor === 'anonymous' ? 'alice' : actor;
        return {
          status: 200,
          result: { data: { inbox_messages: inboxFor(userId).messages, stats: statsFor(userId) } }
        };
      }
      return { status: 404, result: { errors: [{ message: 'Unknown preview route' }] } };
    },
    async describe() {
      const { readFile } = await import('node:fs/promises');
      return {
        readModels: [{
          model_name: 'InboxMessages',
          table_name: 'inbox_messages',
          source: 'rust/src/lib.rs',
          columns: [
            { column_name: 'message_id', column_type: 'String', primary_key: true },
            { column_name: 'recipient_id', column_type: 'String' },
            { column_name: 'subject', column_type: 'String' },
            { column_name: 'unread', column_type: 'Boolean' }
          ],
          relationships: []
        }],
        projections: [{ name: 'project_inbox', table: 'inbox_messages', model: 'InboxMessages', active: true, source: 'rust/src/lib.rs' }],
        aggregates: [{ name: 'inbox_message', source: 'rust/src/lib.rs', events: [
          { name: 'inbox.sent', version: 1, published: true },
          { name: 'inbox.read', version: 1, published: true },
          { name: 'inbox.archived', version: 1, published: true }
        ] }],
        sourceFiles: {
          'rust/src/lib.rs': await readFile(resolve(root, 'rust/src/lib.rs'), 'utf8')
        },
        readModelSource: 'rust/src/lib.rs',
        flow: [
          'A sender runs inbox.send from the workbench host.',
          'The aggregate records inbox.sent.',
          'project_inbox upserts inbox_messages.',
          'The recipient UI reads MyInbox and follows live snapshots.'
        ]
      };
    },
    close() {
      clearTimeout(liveTimer);
      liveProcess?.kill();
    }
  };
}

export function sdkRoot() {
  return createRequire(resolve(root, 'web/package.json')).resolve('@hops-ops/distributed-domain-sdk/package.json');
}
