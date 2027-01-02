/**
 * Clients that issue commands while anything happens to them, in random order: see
 * `fixtures/offline-commands-walk.mjs` for what is checked.
 *
 * `OFFLINE_SEED=12 node --test tests/offline-commands-model.test.mjs` replays one seed,
 * and `OFFLINE_SEEDS=4000` walks more of them.
 */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { walk } from './fixtures/offline-commands-walk.mjs';

const SEEDS = Number(process.env.OFFLINE_SEEDS ?? 60);
const STEPS = 60;
const one = process.env.OFFLINE_SEED;

const reported = [];
globalThis.reportError = (error) => reported.push(error);

test('whatever happens to them, clients converge, and no command is lost', async () => {
	const seen = {};
	const seeds = one === undefined ? Array.from({ length: SEEDS }, (_, at) => at + 1) : [Number(one)];
	for (const seed of seeds) {
		try {
			await walk(seed, STEPS, reported, seen);
		} catch (error) {
			throw new Error(`OFFLINE_SEED=${seed}: ${error.message}`, { cause: error });
		}
	}
	if (process.env.OFFLINE_SEEDS !== undefined || one !== undefined) console.log(seen);
	if (one === undefined) {
		for (const what of ['issued offline', 'issued again', 'issued before anybody was named', 'issued after the store has ended', 'overtaken', 'given up', 'expired', 'handed over', 'in another organization', 'signed out', 'deployed', 'replaced', 'a month', 'without locks', 'projected later', 'ended without an answer', 'needs its user', 'refused', 'other rights', 'a 503', 'deaf', 'a disk that hangs', 'a write that fails', 'a disk that is slow to open', 'a store for nobody', 'another token', 'another build', 'a store that is opened later', 'a store that opens as a command is on its way', 'code that loads late', 'code that is there from the start', 'a slow credential', 'left as it heard of a failure', 'goes on', 'ran', 'did not run']) {
			assert.ok(seen[what] > 0, `no walk has met: ${what}`);
		}
	}
});
