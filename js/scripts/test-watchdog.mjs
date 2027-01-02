/**
 * Ends a test file that runs for ten minutes, and says which one it is. A loop of promises
 * keeps every timer of its process from running, so `--test-timeout` cannot, and this one
 * is in a thread of its own. Loaded into each process of `npm test` by `--import`.
 */
import { isMainThread, Worker } from 'node:worker_threads';

const MINUTES = Number(process.env.TEST_FILE_MINUTES ?? 10);
if (isMainThread && process.env.NODE_TEST_CONTEXT !== undefined) {
	new Worker(
		`setTimeout(() => {
			require('node:fs').writeSync(2, ${JSON.stringify(`\n${process.argv[1]} has not ended in ${MINUTES} minutes\n`)});
			process.kill(process.pid, 'SIGKILL');
		}, ${MINUTES * 60_000})`,
		{ eval: true, execArgv: [] }
	).unref();
}
