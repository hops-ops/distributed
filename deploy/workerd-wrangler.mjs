// Write a workerd-ready wrangler.json from the cells wrangler.jsonc.
// workerd serve needs no_bundle and a prebuilt main. Runtime values come from
// WorkerdStack spec.env via secrets.required; they must not also appear in vars
// or workerd rejects the duplicate binding.
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname } from 'node:path';

const [source, target] = process.argv.slice(2);
if (!source || !target) {
  console.error('usage: workerd-wrangler.mjs <wrangler.jsonc> <wrangler.json>');
  process.exit(1);
}

const runtimeSecrets = [
  'DISTRIBUTED_INTERNAL_SECRET',
  'GAME_TICKET_SECRET',
  'CELLD_QUEUE_RELAY_URL',
  'ZONE_MAX_PLAYERS',
  'ZONE_WORLD_PUSH',
  'ZONE_FACT_BATCH',
  'ZONE_UPDATE_RATES',
  'ZONE_DEV_SETTINGS',
  'ZONE_TICK_HZ',
  'ZONE_PATCH_HZ',
  'ZONE_PERSIST_MS',
  'ZONE_DORMANT_AFTER_MS',
  'ZONE_HIBERNATE_AFTER_MS',
  'ZONE_FACT_SERVICE',
  'ZONE_CONTENT_ROLLOUT',
  'OUTBOX_DRAIN_INTERVAL_MS',
];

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
if (process.env.CELLD_QUEUE_RELAY_MESH) {
  config.vars.CELLD_QUEUE_RELAY_MESH = process.env.CELLD_QUEUE_RELAY_MESH;
}
for (const key of runtimeSecrets) {
  delete config.vars[key];
}
config.secrets = { required: runtimeSecrets };
mkdirSync(dirname(target), { recursive: true });
writeFileSync(target, `${JSON.stringify(config, null, 2)}\n`);
