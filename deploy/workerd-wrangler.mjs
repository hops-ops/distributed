// Write a workerd-ready wrangler.json from the cells wrangler.jsonc.
// workerd serve needs no_bundle and a prebuilt main; secrets come from the
// process environment (WorkerdStack spec.env), not from inlined vars.
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname } from 'node:path';

const [source, target] = process.argv.slice(2);
if (!source || !target) {
  console.error('usage: workerd-wrangler.mjs <wrangler.jsonc> <wrangler.json>');
  process.exit(1);
}

const text = readFileSync(source, 'utf8')
  .split('\n')
  .filter((line) => !line.trimStart().startsWith('//'))
  .join('\n');
const config = JSON.parse(text);
config.no_bundle = true;
config.vars ??= {};
if (process.env.ZONE_DEV_SETTINGS) config.vars.ZONE_DEV_SETTINGS = process.env.ZONE_DEV_SETTINGS;
if (process.env.ZONE_MAX_PLAYERS) config.vars.ZONE_MAX_PLAYERS = process.env.ZONE_MAX_PLAYERS;
if (process.env.CELLD_QUEUE_RELAY_MESH) {
  config.vars.CELLD_QUEUE_RELAY_MESH = process.env.CELLD_QUEUE_RELAY_MESH;
}
config.secrets = {
  required: [
    'DISTRIBUTED_INTERNAL_SECRET',
    'GAME_TICKET_SECRET',
    'CELLD_QUEUE_RELAY_URL',
    'ZONE_MAX_PLAYERS',
    'ZONE_WORLD_PUSH',
    'ZONE_FACT_BATCH',
    'ZONE_UPDATE_RATES',
  ],
};
mkdirSync(dirname(target), { recursive: true });
writeFileSync(target, `${JSON.stringify(config, null, 2)}\n`);
