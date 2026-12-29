/** Browser UiClient that talks to the workbench fixture host. */

const WORKBENCH = '/__preview/workbench';

function listeners() {
  const set = new Set();
  return {
    add(listener) {
      set.add(listener);
      return () => set.delete(listener);
    },
    emit(value) {
      for (const listener of [...set]) listener(value);
    }
  };
}

async function post(path, body) {
  const response = await fetch(path, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify(body)
  });
  const result = await response.json().catch(() => ({ error: `HTTP ${response.status}` }));
  if (!response.ok && result?.status == null) {
    throw new Error(result.errors?.[0]?.message ?? result.error ?? `Request failed (${response.status})`);
  }
  return { status: response.status, result };
}

function record(detail) {
  window.dispatchEvent(new CustomEvent('distributed:preview-operation', { detail }));
}

/**
 * Create a UiClient bound to the current workbench session.
 * The host owns command execution, seeded reads and live events.
 */
export function createWorkbenchClient({
  actor = 'alice',
  onSession,
  onConnection
} = {}) {
  let session = {
    userId: actor,
    displayName: actor[0].toUpperCase() + actor.slice(1),
    status: 'authenticated',
    role: 'user',
    tenantId: null
  };
  let connection = 'online';
  const sessionListeners = listeners();
  const connectionListeners = listeners();
  const live = new Map();
  const snapshots = new Map();
  let source;

  function applySession(next) {
    session = next;
    sessionListeners.emit(session);
    onSession?.(session);
  }

  function applyConnection(next) {
    if (connection === next) return;
    connection = next;
    connectionListeners.emit(connection);
    onConnection?.(connection);
    for (const channel of live.keys()) {
      emitLive(channel, { type: 'connection', connection });
      if (connection === 'online') emitLive(channel, { type: 'reconnect', reason: 'connection restored' });
    }
  }

  function emitLive(channel, event) {
    for (const listener of live.get(channel) ?? []) listener(event);
  }

  function connect() {
    source?.close();
    source = new EventSource(WORKBENCH + '/live');
    source.onmessage = event => {
      const payload = JSON.parse(event.data);
      if (payload.kind === 'session') applySession(payload.session);
      if (payload.kind === 'connection') applyConnection(payload.connection);
      if (payload.kind === 'snapshot' && payload.channel) {
        snapshots.set(payload.channel, payload.state);
        emitLive(payload.channel, {
          type: 'snapshot',
          eventId: payload.eventId,
          revision: payload.revision,
          payload: payload.state
        });
        record({
          name: 'live ' + payload.channel,
          document: 'subscription ' + payload.channel,
          endpoint: WORKBENCH + '/live',
          status: 200,
          variables: { actor: session.userId },
          result: { data: payload.state },
          elapsed: 0,
          kind: 'live'
        });
      }
    };
  }

  connect();
  void fetch(WORKBENCH).then(response => response.json()).then(state => {
    if (state.session) applySession(state.session);
    if (state.connection) applyConnection(state.connection);
  }).catch(() => {});

  return {
    session: () => session,
    subscribeSession: listener => sessionListeners.add(listener),
    connection: () => connection,
    subscribeConnection: listener => connectionListeners.add(listener),
    read(channel) {
      return snapshots.get(channel);
    },
    async refresh(channel) {
      const started = performance.now();
      const { status, result } = await post(WORKBENCH + '/read', { channel, actor: session.userId });
      snapshots.set(channel, result.state);
      record({
        name: 'query ' + channel,
        document: result.document ?? ('query ' + channel),
        endpoint: WORKBENCH + '/read',
        status,
        variables: { channel, actor: session.userId },
        result: { data: result.state },
        elapsed: Math.round(performance.now() - started),
        kind: 'query'
      });
      emitLive(channel, { type: 'snapshot', payload: result.state, revision: result.revision });
      return result.state;
    },
    subscribeLive(channel, listener) {
      const set = live.get(channel) ?? new Set();
      set.add(listener);
      live.set(channel, set);
      if (snapshots.has(channel)) {
        listener({ type: 'snapshot', payload: snapshots.get(channel) });
      } else {
        void this.refresh(channel);
      }
      return () => {
        set.delete(listener);
        if (!set.size) live.delete(channel);
      };
    },
    async execute(request) {
      const started = performance.now();
      try {
        const { status, result } = await post(WORKBENCH + '/command', {
          ...request,
          actor: session.userId
        });
        record({
          name: request.name,
          document: result.document ?? ('mutation ' + request.name),
          endpoint: WORKBENCH + '/command',
          status,
          variables: { commandId: request.commandId, input: request.input, actor: session.userId },
          result,
          elapsed: Math.round(performance.now() - started),
          kind: 'command'
        });
        if (result.status) return result;
        return {
          status: 'failed',
          commandId: request.commandId,
          message: result.errors?.[0]?.message ?? 'Command failed'
        };
      } catch (error) {
        record({
          name: request.name,
          document: 'mutation ' + request.name,
          endpoint: WORKBENCH + '/command',
          status: 0,
          variables: { commandId: request.commandId, input: request.input },
          result: { error: error.message },
          elapsed: Math.round(performance.now() - started),
          kind: 'command'
        });
        return { status: 'failed', commandId: request.commandId, message: error.message };
      }
    },
    close() {
      source?.close();
    }
  };
}

export async function loadWorkbenchState() {
  const response = await fetch(WORKBENCH);
  if (!response.ok) throw new Error('Workbench host is unavailable');
  return response.json();
}

export async function controlWorkbench(body) {
  const { result } = await post(WORKBENCH + '/control', body);
  return result;
}
