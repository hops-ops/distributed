import assert from 'node:assert/strict';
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
