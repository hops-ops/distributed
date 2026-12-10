/**
 * Failure diagnostics for CI. With GAME_DIAG_DIR set (the game-demos
 * workflow sets it and uploads the directory only when the job fails),
 * the processes the tests start stream their output there, one file each,
 * every line stamped with the time it arrived (to line up with a client
 * dump), and a door walk that times out writes its dump there. Unset
 * (local runs): nothing is written.
 *
 * Streamed rather than written at the failure: a test killed by its own
 * timeout or by the job's never reaches a failure handler.
 */
import { createWriteStream, mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

const DIR = process.env.GAME_DIAG_DIR || undefined;

/** Whether diagnostics are collected (callers pipe output they would otherwise ignore). */
export const DIAG = DIR !== undefined;

const safe = (name) => name.replace(/[^\w.-]+/g, '_');

function file(name) {
	mkdirSync(DIR, { recursive: true });
	return join(DIR, safe(name));
}

/**
 * Copy `child`'s stdout and stderr (whichever are piped) into
 * `<GAME_DIAG_DIR>/<name>-<pid>.log`, alongside whatever else reads them.
 */
export function teeChild(child, name) {
	if (!DIAG) return;
	const out = createWriteStream(file(`${name}-${child.pid}.log`));
	out.on('error', () => undefined);
	for (const [tag, stream] of [['out', child.stdout], ['err', child.stderr]]) {
		if (!stream) continue;
		let rest = '';
		stream.on('data', (chunk) => {
			const lines = (rest + chunk).split('\n');
			rest = lines.pop();
			const at = new Date().toISOString();
			for (const line of lines) out.write(`${at} ${tag} ${line}\n`);
		});
		stream.on('end', () => {
			if (rest !== '') out.write(`${new Date().toISOString()} ${tag} ${rest}\n`);
		});
	}
	// `close`: after both streams ended (`exit` can come first).
	child.on('close', (code, signal) => out.end(`${new Date().toISOString()} exit ${code ?? signal}\n`));
}

/** Write `value` as JSON to `<GAME_DIAG_DIR>/<name>-<pid>-<ms>.json`; returns the path. */
export function writeDiag(name, value) {
	if (!DIAG) return undefined;
	const path = file(`${name}-${process.pid}-${Date.now()}.json`);
	writeFileSync(path, JSON.stringify(value, null, 1));
	return path;
}
