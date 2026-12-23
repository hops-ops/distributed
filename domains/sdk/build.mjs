// Build a trusted domain from its own js/ directory. Runtime sources live in
// the versioned SDK artifact. Other domains must use public package imports.
import { execFileSync } from 'node:child_process';
import { copyFile, mkdir, mkdtemp, readFile, readdir, rm, writeFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';

export const runtimeModules = Object.freeze(['auth', 'bind', 'context', 'ids', 'optimistic-store', 'rune-store', 'types']);

export function checkImports(source, file, pkg, requireFromDomain) {
  const ts = requireFromDomain('typescript');
  for (const { fileName: ref } of ts.preProcessFile(source, true, true).importedFiles) {
    if (ref.startsWith('./') && !ref.split('/').includes('..') && !ref.includes('\\')) continue;
    if (runtimeModules.some(name => ref === '#ui/' + name + '.js')) continue;
    const name = ref.split('/').slice(0, ref.startsWith('@') ? 2 : 1).join('/');
    if (!Object.hasOwn(pkg.dependencies ?? {}, name) && !Object.hasOwn(pkg.peerDependencies ?? {}, name)) {
      throw Error(file + ' imports undeclared ' + ref + '. Use a declared package export.');
    }
    requireFromDomain.resolve(ref);
  }
}

export async function build({ documentsOnly = false } = {}) {
  const pkg = JSON.parse(await readFile('package.json', 'utf8'));
  const requireFromDomain = createRequire(resolve('package.json'));
  const sdk = JSON.parse(await readFile(new URL('package.json', import.meta.url), 'utf8'));
  if (pkg.devDependencies?.[sdk.name] !== sdk.version) {
    throw Error(pkg.name + ' requires a matching ' + sdk.name + ' version');
  }
  if (documentsOnly) {
    if (pkg.exports['./components']) throw Error('Component packages require a client build');
    return emitDocuments(false);
  }
  const stage = await mkdtemp('.domain-build-');
  try {
    const input = join(stage, 'src');
    const source = join(input, 'client');
    await mkdir(source, { recursive: true });
    for (const entry of await readdir('src', { withFileTypes: true })) {
      if (!entry.isFile() || !/\.(ts|svelte)$/.test(entry.name)) throw Error('Unsupported input ' + entry.name);
      const text = await readFile(join('src', entry.name), 'utf8');
      checkImports(text, entry.name, pkg, requireFromDomain);
      await writeFile(join(source, entry.name), text.replace(/(['"])#ui\//g, '$1../runtime/'));
    }
    const runtime = join(input, 'runtime');
    await mkdir(runtime);
    for (const name of runtimeModules) {
      const path = import.meta.resolve('@hops-ops/distributed-domain-sdk/runtime/' + name + '.ts');
      await copyFile(fileURLToPath(path), join(runtime, name + '.ts'));
    }
    const config = resolve('tsconfig.json');
    execFileSync('svelte-package', ['--input', input, '--output', 'dist', '--tsconfig', config], { stdio: 'inherit' });
    await copyFile(fileURLToPath(import.meta.resolve('@hops-ops/distributed-domain-sdk/styles.css')), 'dist/styles.css');
    await emitDocuments(true);
  } finally {
    await rm(stage, { recursive: true, force: true });
  }
}

// A document-only domain has no Svelte runtime in its public entry point.
async function emitDocuments(withViews) {
  const documents = [];
  await rm('dist/graphql', { recursive: true, force: true });
  await mkdir('dist/graphql', { recursive: true });
  const files = await readdir('../graphql', { withFileTypes: true }).catch(error => {
    if (withViews && error.code === 'ENOENT') return [];
    throw error;
  });
  for (const item of files) {
    if (!item.isFile() || !item.name.endsWith('.graphql')) throw Error('Unexpected GraphQL input ' + item.name);
    documents.push(item.name.slice(0, -8));
    await copyFile(join('../graphql', item.name), join('dist/graphql', item.name));
  }
  if (!withViews && !documents.length) throw Error('Missing GraphQL documents');
  const names = JSON.stringify(documents.sort());
  const entry = withViews ? "export * from './client/index.js';\nexport { provideDistributedUi } from './runtime/context.js';\n" : '';
  const types = withViews ? "export type { UiClient, UiSession } from './runtime/types.js';\n" : '';
  await writeFile('dist/index.js', entry + 'export const documents = Object.freeze(' + names + ');\n');
  await writeFile('dist/index.d.ts', entry + types + 'export declare const documents: readonly ' + names + ';\n');
}

// Resolve through the consuming package's public exports, including wildcard documents.
export async function checkPackage() {
  const pkg = JSON.parse(await readFile('package.json', 'utf8'));
  const local = createRequire(resolve('package.json'));
  for (const key of Object.keys(pkg.exports)) {
    if (!key.includes('*')) local.resolve(pkg.name + key.slice(1));
  }
  if (!pkg.exports['./graphql/*.graphql']) return;
  for (const file of await readdir('../graphql')) {
    const installed = local.resolve(pkg.name + '/graphql/' + file);
    if (!(await readFile(installed)).equals(await readFile(join('../graphql', file)))) {
      throw Error('Packaged document differs from ' + file);
    }
  }
}
