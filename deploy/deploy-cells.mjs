import { readFileSync, writeFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
const config = JSON.parse(readFileSync('/worker/wrangler.jsonc', 'utf8').replace(/(^|\s)\/\/[^\n]*/g, '$1'));
config.vars ??= {};
for (const name of ['DISTRIBUTED_INTERNAL_SECRET', 'GAME_TICKET_SECRET', 'CELLD_QUEUE_RELAY_URL']) {
  if (!process.env[name]) throw new Error(`Missing ${name}`);
  config.vars[name] = process.env[name];
}
if (process.env.CELLD_QUEUE_RELAY_MESH === '1') config.vars.CELLD_QUEUE_RELAY_MESH = '1';
config.vars.ZONE_DEV_SETTINGS = '0';
if (!process.env.CELLD_BUCKET) throw new Error('Missing CELLD_BUCKET');
writeFileSync('/worker/wrangler.json', JSON.stringify(config), { mode: 0o600 });
const result = spawnSync('celld', ['deploy', '/worker', '--bucket', process.env.CELLD_BUCKET], { stdio: 'inherit' });
process.exit(result.status ?? 1);
