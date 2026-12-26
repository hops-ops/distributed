import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { createRequire } from 'node:module';
import { test } from 'node:test';
import { checkImports } from './build.mjs';

function forbid_sibling_imports() {
  const requireFromTest = createRequire(import.meta.url);
  for (const ref of ['#ui/private.js', '#domains/players/PresenceDot.svelte', '../groups.js', '@studio/undeclared', './a/../../raw']) {
    const source = 'import Button from "' + ref + '"';
    assert.throws(() => checkImports(source, 'Group.svelte', {}, requireFromTest), /undeclared/);
  }
  checkImports("import { notify } from './alerts.js'", 'App.svelte', {}, requireFromTest);
}

test(forbid_sibling_imports);

test('resolves import-only and Svelte-only dependencies without executing them', t => {
  const dir = mkdtempSync(join(import.meta.dirname, '.pack-test-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const dependency = join(dir, 'node_modules', 'widgets');
  mkdirSync(dependency, { recursive: true });
  writeFileSync(join(dependency, 'package.json'), JSON.stringify({
    name: 'widgets', type: 'module',
    exports: { '.': { import: './entry.js' }, './Badge': { svelte: './Badge.svelte' } }
  }));
  writeFileSync(join(dependency, 'entry.js'), 'throw new Error("must not execute");');
  writeFileSync(join(dependency, 'Badge.svelte'), '<span>Badge</span>');
  const previous = process.cwd();
  process.chdir(dir);
  try {
    const source = "import 'widgets'; import Badge from 'widgets/Badge';";
    const check = text => checkImports(text, 'index.ts', { dependencies: { widgets: '1' } }, createRequire(import.meta.url));
    check(source);
    assert.throws(() => check("import 'widgets/private'"), /ERR_PACKAGE_PATH_NOT_EXPORTED/);
  } finally {
    process.chdir(previous);
  }
});
