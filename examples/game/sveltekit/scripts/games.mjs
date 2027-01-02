// Generate the game clients (+ WASM) from the Rust surfaces; `--check` then
// verifies generation is deterministic (a fresh run matches what was just
// written). Generated clients are never committed.
import { parseArgs } from 'node:util';
import { checkDistributedGames, generateDistributedGames } from '@hops-ops/distributed/sveltekit/vite';
import { distributedViteOptions } from '../distributed.config.js';

const { values: { cli, check } } = parseArgs({
	options: { cli: { type: 'string' }, check: { type: 'boolean' } }
});
const options = cli
	? { ...distributedViteOptions, command: cli, commandArgs: [] }
	: distributedViteOptions;

await generateDistributedGames(options);
if (check) {
	await checkDistributedGames(options);
	console.log('game client generation is deterministic');
}
