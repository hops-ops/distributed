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
