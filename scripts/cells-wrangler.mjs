// Write a workerd-ready wrangler.json from a cells wrangler.jsonc.
// workerd serve needs no_bundle and a prebuilt main. Runtime secrets listed
// in secrets.required are bound from the process environment / --env-file.
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname } from 'node:path';

const [source, target] = process.argv.slice(2);
if (!source || !target) {
  console.error('usage: cells-wrangler.mjs <wrangler.jsonc> <wrangler.json>');
  process.exit(1);
}

const text = readFileSync(source, 'utf8')
  .split('\n')
  .filter((line) => !line.trimStart().startsWith('//'))
  .join('\n');
const config = JSON.parse(text);
config.no_bundle = true;
// worker-build's shim.mjs re-exports ../index.js; workerd no_bundle cannot
// follow that parent import, so point main at the compiled module.
if (config.main === 'build/worker/shim.mjs') {
  config.main = 'build/index.js';
}
config.vars ??= {};
const required = new Set(config.secrets?.required ?? []);
for (const key of Object.keys(config.vars)) {
  required.add(key);
}
for (const key of [
  'DISTRIBUTED_INTERNAL_SECRET',
  'CELLD_QUEUE_RELAY_URL',
  'CELLD_QUEUE_RELAY_MESH',
  'CELLD_QUEUE_RELAY_LOCAL_TEST',
  'GAME_TICKET_SECRET',
]) {
  if (process.env[key]) required.add(key);
}
for (const key of required) {
  delete config.vars[key];
}
config.secrets = { required: [...required] };
mkdirSync(dirname(target), { recursive: true });
writeFileSync(target, `${JSON.stringify(config, null, 2)}\n`);
