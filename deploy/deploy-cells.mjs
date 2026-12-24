import { cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { spawnSync } from 'node:child_process';

const config = JSON.parse(readFileSync('/worker/wrangler.jsonc', 'utf8').split('\n').filter(line => !line.trimStart().startsWith('//')).join('\n'));
config.vars ??= {};
for (const name of ['DISTRIBUTED_INTERNAL_SECRET', 'GAME_TICKET_SECRET', 'CELLD_QUEUE_RELAY_URL']) {
  if (!process.env[name]) throw new Error(`Missing ${name}`);
  config.vars[name] = process.env[name];
}
if (process.env.CELLD_QUEUE_RELAY_MESH === '1') config.vars.CELLD_QUEUE_RELAY_MESH = '1';
config.vars.ZONE_DEV_SETTINGS = '0';
if (!process.env.CELLD_BUCKET) throw new Error('Missing CELLD_BUCKET');

// Deploy from a directory containing only the resolved configuration. Celld
// prioritizes wrangler.jsonc when both config files exist.
const directory = mkdtempSync(join(tmpdir(), 'mobpit-cells-'));
let status = 1;
try {
  cpSync('/worker/build', join(directory, 'build'), { recursive: true });
  writeFileSync(join(directory, 'wrangler.json'), JSON.stringify(config), { mode: 0o600 });
  const result = spawnSync('celld', ['deploy', directory, '--bucket', process.env.CELLD_BUCKET], { stdio: 'inherit' });
  status = result.status ?? 1;
} finally {
  rmSync(directory, { recursive: true, force: true });
}
process.exit(status);
