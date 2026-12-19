import assert from 'node:assert/strict';
import test from 'node:test';
import { mkdtemp, readFile, rm, stat, symlink, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { dispatch } from './cli.mjs';
import { register } from './mobpit.mjs';
import { execute, initialize, parity } from './parity.mjs';

const example = fileURLToPath(new URL('./mobpit.mjs', import.meta.url));

async function unit() {
	const table = register();
	const scenario = 'mobpit';
	const item = table.get(scenario);
	let calls = 0;
	item.driver.run = () => {
		calls++;
		throw new Error('private-sentinel');
	};
	for (const args of [
		{ scenario: 'unknown' }, { scenario, fixture: 'unknown' }, { scenario, action: 'exec' },
		{ scenario, steps: [] }, { scenario, path: '.' }, { scenario, run: 'old' }, {}, [], null
	]) assert.equal((await dispatch(table, 'play', args)).ok, false);
	assert.equal((await dispatch(table, 'constructor', { scenario })).error, 'unknown-operation');
	assert.equal((await dispatch(table, 'inspect', { run: '../path' })).error, 'unknown-run');
	assert.equal(calls, 0);
	assert.deepEqual(await dispatch(table, 'play', { scenario }), { ok: false, error: 'driver-failed' });
	assert.equal(calls, 1);
}

async function contract(t) {
	const dir = await mkdtemp(join(tmpdir(), 'dgt-reports-'));
	t.after(() => rm(dir, { recursive: true, force: true }));
	const env = { DGT_STORE: dir };
	const cli = async (name, args) => (await execute(example, env, [name, JSON.stringify(args)])).messages[0];
	const { run } = await cli('record', { scenario: 'mobpit' });
	assert.match(run, /^[a-f0-9]{32}$/);
	const path = id => join(dir, id + '.json');
	const stored = JSON.parse(await readFile(path(run)));
	assert.equal((await stat(path(run))).mode & 0o077, 0);
	assert.doesNotMatch(JSON.stringify(stored), /fixture-only|transferTicket|reconnectToken/);
	stored.evidence.recording.meta.build = 'incompatible';
	await writeFile(path(run), JSON.stringify(stored));
	assert.equal((await cli('replay', { run })).error, 'incompatible-recording');
	const link = '0'.repeat(32);
	await symlink(path(run), path(link));
	assert.equal((await cli('inspect', { run: link })).error, 'unknown-run');

	const call = { method: 'tools/call', params: { name: 'game.record', arguments: { scenario: 'mobpit' } } };
	const result = await execute(example, env, ['--mcp'], [
		{ id: 0, ...call }, ...initialize, call, // No response or side effects for notifications.
		{ id: 3, method: 'tools/call', params: { name: 'unregistered' } },
		{ id: 4, method: 'tools/call', params: { name: 'game.replay', arguments: { run } } },
		{ id: 5, method: 'ping' }
	]);
	const [before, , , unknown, badVersion, ping] = result.messages;
	assert.equal(before.error.code, -32002);
	assert.equal(unknown.error.code, -32602);
	assert.deepEqual(badVersion.result.structuredContent, { ok: false, error: 'incompatible-recording' });
	assert.deepEqual(ping.result, {});
}

async function journey(t) {
	const mismatch = await parity(t, example, {
		scenario: 'mobpit', fail: 'mobpit-fail', missing: 'mobpit-missing', altered: 'mobpit-altered'
	});
	assert.deepEqual(mismatch, { attempt: 1, room: 'pit.1.0', tick: 2, field: 'x', expected: 5, actual: 6 });
}

test('DGT-005 unit: deny extra arguments and unregistered actions before fixture execution', unit);
test('DGT-005 contract: private reports, compatible builds, stdio framing and protocol errors', contract);
test('DGT-005 journey: Mob Pit exercises all nine operations via CLI and MCP', journey);
