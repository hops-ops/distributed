import { createInboxRuntime } from './runtime.mjs';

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
