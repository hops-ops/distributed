import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { join } from 'node:path';
import { test } from 'node:test';
import { pathToFileURL } from 'node:url';
import { compile } from 'svelte/compiler';
import { runtimeModules } from './build.mjs';

const root = import.meta.dirname;
const read = path => readFileSync(path, 'utf8');
function run(cwd, bin, ...args) {
  return execFileSync(bin, args, {
    cwd, encoding: 'utf8', stdio: 'pipe',
    env: { ...process.env, npm_config_offline: 'true' }
  });
}

// Test the two archives in their consumer layout. The only shared dependency
// is the pinned compiler toolchain installed above this temporary directory.
function unpack(cwd, destination) {
  const [archive] = JSON.parse(run(cwd, 'npm', 'pack', '--json', '--pack-destination', destination));
  const path = join(destination, 'node_modules', archive.name);
  mkdirSync(path, { recursive: true });
  run(destination, 'tar', '-xf', archive.filename, '--strip-components=1', '-C', path);
  return archive;
}

test('the packed SDK builds a typed Svelte package with public documents and styles', async t => {
  const dir = mkdtempSync(join(root, '.pack-test-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const sdk = unpack(root, dir);
  assert.equal(sdk.name, '@hops-ops/distributed-domain-sdk');
  const installed = join(dir, 'node_modules', sdk.name);
  assert.equal(JSON.parse(read(join(installed, 'package.json'))).license, 'MIT');
  assert.equal(read(join(installed, 'LICENSE')), read(join(root, '../../js/ui/src/LICENSE')));
  const files = sdk.files.map(file => file.path);
  assert.deepEqual(files.filter(p => p.startsWith('runtime/')).sort(),
    [...runtimeModules.map(name => 'runtime/' + name + '.ts'), 'runtime/styles.css'].sort());
  const previewFiles = [
    'preview/Architecture.svelte', 'preview/HostFrame.svelte', 'preview/Inspector.svelte',
    'preview/LiveWorkflow.svelte', 'preview/Operation.svelte', 'preview/Playground.svelte',
    'preview/Studio.svelte', 'preview/client.mjs', 'preview/fixture-client.mjs',
    'preview/server.mjs', 'preview/workflow-host.mjs'
  ];
  assert.deepEqual(files.filter(file => file.startsWith('preview/')).sort(), previewFiles);
  assert.ok(files.every(path => path.startsWith('runtime/') || previewFiles.includes(path) ||
    ['build.mjs', 'README.md', 'package.json', 'LICENSE'].includes(path)));

  const js = join(dir, 'web');
  mkdirSync(join(js, 'src'), { recursive: true });
  mkdirSync(join(dir, 'graphql'));
  const manifest = {
    name: '@sample/tasks', version: '1.2.3', type: 'module', files: ['dist'],
    exports: {
      '.': { types: './dist/index.d.ts', default: './dist/index.js' },
      './Badge.svelte': './dist/client/Badge.svelte',
      './styles.css': './dist/styles.css',
      './graphql/*.graphql': './dist/graphql/*.graphql'
    },
    scripts: { build: 'node -e "require(\'@hops-ops/distributed-domain-sdk\').build()"' },
    peerDependencies: { svelte: '^5.7.0' },
    devDependencies: { [sdk.name]: sdk.version }
  };
  const put = (path, text) => writeFileSync(join(js, path), text);
  put('package.json', JSON.stringify(manifest));
  put('tsconfig.json', JSON.stringify({ compilerOptions: {
    strict: true, target: 'ES2022', module: 'ESNext', moduleResolution: 'Bundler', skipLibCheck: true
  }}));
  put('src/Badge.svelte', '<script lang="ts">let { label }: { label: string } = $props();</script><span>{label}</span>');
  put('src/index.ts', `export { requireAuthenticated } from '#ui/auth.js';
    export { createOptimisticStore } from '#ui/optimistic-store.js';
    export const loadAuth = () => import(\`#ui/auth.js\`);`);
  const document = 'query Tasks { tasks { id } }';
  put('../graphql/Tasks.graphql', document);
  run(js, 'npm', 'run', 'build');
  const app = unpack(js, dir);
  const resolve = createRequire(join(dir, 'entry.js')).resolve;
  const api = await import(pathToFileURL(resolve(app.name)));
  assert.deepEqual(api.documents, ['Tasks']);
  assert.equal((await api.loadAuth()).requireAuthenticated, api.requireAuthenticated);
  assert.equal(api.requireAuthenticated({ status: 'anonymous' }).code, 'UNAUTHENTICATED');
  const reply = Promise.withResolvers();
  const store = api.createOptimisticStore({
    initial: 1,
    client: { connection: () => 'online', execute: () => reply.promise }
  });
  const pending = store.mutate('task.complete', {}, count => count - 1, { commandId: 'a' });
  assert.equal(store.getSnapshot().value, 0);
  store.replaceConfirmed(3);
  reply.resolve({ status: 'rejected', commandId: 'a', message: 'Forbidden', code: 'FORBIDDEN' });
  await pending;
  assert.equal(store.getSnapshot().value, 3);
  assert.deepEqual(store.getSnapshot().pending, []);
  assert.equal(store.getSnapshot().error.code, 'FORBIDDEN');
  store.destroy();

  const responses = [Promise.withResolvers(), Promise.withResolvers()];
  const refresh = Promise.withResolvers();
  const concurrent = api.createOptimisticStore({
    initial: 0, channel: 'tasks',
    client: {
      connection: () => 'online',
      execute: ({ commandId }) => responses[commandId].promise,
      refresh: () => refresh.promise,
      read: channel => channel === 'tasks' ? 42 : undefined
    }
  });
  const stale = concurrent.refresh();
  const changes = responses.map((_, id) =>
    concurrent.mutate('task.add', {}, n => n + 1, { commandId: String(id) }));
  for (const id of [1, 0]) {
    responses[id].resolve({ status: 'succeeded', commandId: String(id) });
    await changes[id];
    assert.equal(concurrent.getSnapshot().value, 2);
  }
  refresh.resolve();
  await stale;
  assert.equal(concurrent.getSnapshot().confirmed, 2);
  await concurrent.refresh('reconnect');
  assert.equal(concurrent.getSnapshot().confirmed, 42);
  concurrent.destroy();
  assert.equal(read(resolve(app.name + '/graphql/Tasks.graphql')), document);
  assert.match(read(resolve(app.name + '/styles.css')), /--dui-/);
  const filename = resolve(app.name + '/Badge.svelte');
  assert.equal(compile(read(filename), { filename, generate: 'server' }).warnings.length, 0);
  put('../consumer.ts', `import { documents, type UiSession, requireAuthenticated } from '@sample/tasks';
    declare const session: UiSession;
    requireAuthenticated(session);
    const name: 'Tasks' = documents[0];`);
  run(dir, process.execPath, resolve('typescript/bin/tsc'),
    '--noEmit', '--strict', '--module', 'NodeNext', '--skipLibCheck', 'consumer.ts');
  manifest.devDependencies[sdk.name] = '0.0.0-mismatch';
  put('package.json', JSON.stringify(manifest));
  assert.throws(() => run(js, 'npm', 'run', 'build'), /requires a matching/);
});

test('an installed SDK checks document-only exports and removes stale documents', async t => {
  const dir = mkdtempSync(join(root, '.pack-test-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const sdk = unpack(root, dir);
  const js = join(dir, 'web');
  mkdirSync(js);
  mkdirSync(join(dir, 'graphql'));
  const query = join(dir, 'graphql/Tasks.graphql');
  writeFileSync(query, 'query Tasks { tasks { id } }');
  writeFileSync(join(js, 'package.json'), JSON.stringify({
    name: '@sample/documents', type: 'module',
    exports: { '.': { import: './dist/index.js' }, './graphql/*.graphql': { import: './dist/graphql/*.graphql' } },
    devDependencies: { [sdk.name]: sdk.version }
  }));
  const build = "const sdk = require('@hops-ops/distributed-domain-sdk'); sdk.build({ documentsOnly: true }).then(sdk.checkPackage)";
  run(js, process.execPath, '-e', build);
  assert.deepEqual((await import(pathToFileURL(join(js, 'dist/index.js')))).documents, ['Tasks']);
  writeFileSync(query, 'query Tasks { tasks { name } }');
  assert.throws(() => run(js, process.execPath, '-e', "require('@hops-ops/distributed-domain-sdk').checkPackage()"), /differs/);
  rmSync(query);
  assert.throws(() => run(js, process.execPath, '-e', "require('@hops-ops/distributed-domain-sdk').checkPackage()"), /Stale packaged document/);
  assert.throws(() => run(js, process.execPath, '-e', build), /Missing GraphQL/);
  assert.throws(() => read(join(js, 'dist/graphql/Tasks.graphql')), /ENOENT/);
});
