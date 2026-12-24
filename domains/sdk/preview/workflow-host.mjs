import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { createInterface } from 'node:readline';

const issuer = 'https://packages.preview.invalid';

export async function startWorkflowHost(name, tools, scenario = 'live') {
  const runner = process.env.DISTRIBUTED_PREVIEW_RUNNER;
  if (!runner) throw new Error('Start this workflow through the package preview directory or set DISTRIBUTED_PREVIEW_RUNNER.');
  const { exportJWK, generateKeyPair, SignJWT } = tools('jose');
  const { privateKey, publicKey } = await generateKeyPair('ES256');
  const jwk = { ...await exportJWK(publicKey), kid: 'preview', alg: 'ES256' };
  const directory = await mkdtemp(join(tmpdir(), 'distributed-preview-'));
  const child = spawn(runner, [name, scenario], {
    env: {
      ...process.env,
      PACKAGE_PREVIEW_JWKS: JSON.stringify({ keys: [jwk] }),
      PACKAGE_PREVIEW_DATABASE: join(directory, 'preview.sqlite')
    },
    stdio: ['ignore', 'pipe', 'inherit']
  });
  const exited = once(child, 'close');
  let cleanup;
  const close = () => cleanup ??= (async () => {
    child.kill();
    try {
      await exited;
    } finally {
      await rm(directory, { recursive: true, force: true });
    }
  })();
  let endpoint;
  let role;
  let observerRole;
  let carolRole;
  let inspection;
  const projections = [];
  const timeout = AbortSignal.timeout(10_000);
  try {
    endpoint = await Promise.race([
      (async () => {
        for await (const line of createInterface({ input: child.stdout, signal: timeout })) {
          if (line.startsWith('CAROL_ROLE ')) carolRole = line.slice(11);
          if (line.startsWith('ROLE ')) role = line.slice(5);
          if (line.startsWith('OBSERVER_ROLE ')) observerRole = line.slice(14);
          if (line.startsWith('ARCHITECTURE ')) inspection = JSON.parse(line.slice(13));
          if (line.startsWith('PROJECTION ')) projections.push(line.slice(11));
          const address = /^PREVIEW (http:\/\/127\.0\.0\.1:\d+)$/.exec(line)?.[1];
          if (address && role) return address;
        }
        throw new Error(`${name} workflow did not start`);
      })(),
      once(timeout, 'abort').then(() => { throw new Error(`${name} workflow timed out`); }),
      exited.then(([code]) => { throw new Error(`${name} workflow exited (${code})`); })
    ]);
  } catch (error) {
    await close();
    throw error;
  }
  return {
    close,
    projections,
    inspection,
    async request(path, body) {
      if (name === 'assets' && path === '/__preview/upload') {
        const response = await fetch(endpoint + '/upload', {
          method: 'POST', headers: { 'content-type': 'application/json' },
          body: JSON.stringify(body), signal: AbortSignal.timeout(5_000)
        });
        return { status: response.status, result: await response.json() };
      }
      const [, mode, actor = 'alice'] = /^\/__preview\/(graphql|playground)(?:\/(alice|bob|carol))?$/.exec(path) ?? [];
      if (!mode) return { status: 404, result: { errors: [{ message: 'Unknown preview route' }] } };
      const actorRole = actor === 'carol' ? carolRole ?? role : role;
      const token = await new SignJWT({
        roles: [mode === 'playground' ? observerRole ?? role : actorRole],
        email: actor + '@example.test',
        email_verified: true
      })
        .setProtectedHeader({ alg: 'ES256', kid: jwk.kid })
        .setIssuer(issuer)
        .setAudience(name)
        .setSubject(actor)
        .setIssuedAt()
        .setExpirationTime('30s')
        .sign(privateKey);
      const response = await fetch(endpoint + (mode === 'playground' ? '/playground/graphql' : '/graphql'), {
        method: 'POST',
        headers: { 'content-type': 'application/json', authorization: 'Bearer ' + token },
        body: JSON.stringify(body),
        signal: AbortSignal.timeout(5_000)
      });
      return { status: response.status, result: await response.json() };
    }
  };
}
