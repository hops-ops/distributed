// Build a trusted domain from its own js/ directory. Runtime sources live in
// the versioned SDK artifact. Other domains must use public package imports.
import { execFileSync } from 'node:child_process';
import { copyFile, mkdir, mkdtemp, readFile, readdir, rm, writeFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';

export const runtimeModules = Object.freeze(['auth', 'bind', 'context', 'ids', 'optimistic-store', 'rune-store', 'types']);

// Resolve once per build from the consuming package, with the same export
// conditions used by Svelte. Node's ESM resolver does not load the modules.
function resolveExports(specifiers) {
  const names = [...new Set(specifiers)];
  if (!names.length) return new Map();
  const script = `
    import { readFileSync, statSync } from 'node:fs';
    import { fileURLToPath } from 'node:url';
    const paths = JSON.parse(readFileSync(0, 'utf8')).map(name => {
      const path = fileURLToPath(import.meta.resolve(name));
      if (!statSync(path).isFile()) throw Error('Expected an exported file for ' + name);
      return [name, path];
    });
    process.stdout.write(JSON.stringify(paths));
  `;
  return new Map(JSON.parse(execFileSync(process.execPath,
    ['--conditions=svelte', '--input-type=module', '-e', script],
    { input: JSON.stringify(names), encoding: 'utf8', stdio: 'pipe' })));
}

export function checkImports(source, file, pkg, requireFromDomain, pending) {
  const imports = pending ?? new Set();
  const ts = requireFromDomain('typescript');
  for (const { fileName: ref } of ts.preProcessFile(source, true, true).importedFiles) {
    if (ref.startsWith('./') && !ref.split('/').includes('..') && !ref.includes('\\')) continue;
    if (runtimeModules.some(name => ref === '#ui/' + name + '.js')) continue;
    const name = ref.split('/').slice(0, ref.startsWith('@') ? 2 : 1).join('/');
    if (!Object.hasOwn(pkg.dependencies ?? {}, name) && !Object.hasOwn(pkg.peerDependencies ?? {}, name)) {
      throw Error(file + ' imports undeclared ' + ref + '. Use a declared package export.');
    }
    imports.add(ref);
  }
  if (!pending) resolveExports(imports);
}

export async function build({ documentsOnly = false } = {}) {
  const pkg = JSON.parse(await readFile('package.json', 'utf8'));
  const requireFromDomain = createRequire(resolve('package.json'));
  const sdk = JSON.parse(await readFile(new URL('package.json', import.meta.url), 'utf8'));
  const declared = pkg.devDependencies?.[sdk.name];
  if (declared !== sdk.version && !(typeof declared === 'string' && declared.startsWith('file:'))) {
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
    const imports = new Set();
    for (const entry of await readdir('src', { withFileTypes: true })) {
      if (!entry.isFile() || !/\.(ts|svelte)$/.test(entry.name)) throw Error('Unsupported input ' + entry.name);
      const text = await readFile(join('src', entry.name), 'utf8');
      checkImports(text, entry.name, pkg, requireFromDomain, imports);
      await writeFile(join(source, entry.name), text.replace(/(['"`])#ui\//g, '$1../runtime/'));
    }
    resolveExports(imports);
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
  const exports = Object.keys(pkg.exports).filter(key => !key.includes('*'))
    .map(key => pkg.name + key.slice(1));
  const documents = pkg.exports['./graphql/*.graphql'];
  const files = documents ? await readdir('../graphql') : [];
  const operation = file => pkg.name + '/graphql/' + file;
  const resolved = resolveExports([...exports, ...files.map(operation)]);
  if (!documents) return;
  const packaged = await readdir('dist/graphql');
  for (const file of packaged) {
    if (!files.includes(file)) throw Error('Stale packaged document ' + file);
  }
  for (const file of files) {
    const installed = resolved.get(operation(file));
    if (!(await readFile(installed)).equals(await readFile(join('../graphql', file)))) {
      throw Error('Packaged document differs from ' + file);
    }
  }
}
