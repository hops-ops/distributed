// Story requests are visible in the inspector. Record foreground requests only
// when an example also refreshes in the background.
export async function runPreviewOperation(endpoint, operation, variables = {}, { trace = true, signal } = {}) {
  if (!/^\/__preview\/[\w/-]+$/.test(endpoint)) {
    throw new Error('Expected a same-origin package preview endpoint');
  }
  let status = 0;
  let result;
  const started = performance.now();
  try {
    const response = await fetch(endpoint, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ query: operation.document, variables }),
      signal
    });
    status = response.status;
    result = await response.json();
    if (!response.ok || result.errors?.length) {
      throw new Error(result.errors?.[0]?.message ?? `Request failed (${status})`);
    }
    return result.data;
  } catch (error) {
    result ??= { error: error.message };
    throw error;
  } finally {
    if (trace && !signal?.aborted) {
      window.dispatchEvent(new CustomEvent('distributed:preview-operation', {
        detail: {
          name: operation.name, document: operation.document, endpoint, status, variables, result,
          elapsed: Math.round(performance.now() - started)
        }
      }));
    }
  }
}

export { createWorkbenchClient, controlWorkbench, loadWorkbenchState } from './fixture-client.mjs';

/** Adapt a projected snapshot and the story's live commands to a package view. */
export function previewUiClient(snapshot, execute, actor = 'alice', role = null) {
  return {
    session: () => ({ userId: actor, displayName: actor[0].toUpperCase() + actor.slice(1), status: 'authenticated', role, tenantId: null }),
    connection: () => 'online',
    read: snapshot,
    async execute(request) {
      try {
        if (!execute) throw new Error('This view has no write actions');
        const output = await execute(request);
        return { status: 'succeeded', commandId: request.commandId, output };
      } catch (error) {
        return { status: 'rejected', commandId: request.commandId, code: 'preview', message: error.message };
      }
    }
  };
}
