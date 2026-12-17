// Paired proof used by the Distributed example and by downstream game tests.
// Exercise actual process entry points so framing errors cannot be hidden by
// importing dispatch() directly.
import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

export const operations = ['describe', 'check', 'play', 'inspect', 'record', 'replay', 'diff', 'profile', 'capture'];
export const initialize = [
	{ id: 1, method: 'initialize', params: {
		protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'parity', version: '1' }
	} },
	{ method: 'notifications/initialized' },
	{ id: 2, method: 'tools/list' }
];

export function execute(entry, env, args, requests = []) {
	return new Promise((resolve, reject) => {
		const child = execFile(process.execPath, [entry, ...args], {
			env: { ...process.env, ...env }, maxBuffer: 20 * 1024 * 1024, timeout: 330000
		}, (error, stdout) => {
			// An unexpected exit must not print driver stderr or a raw transcript.
			if (error && error.code !== 1) return reject(new Error('Unexpected process exit'));
			try {
				const messages = stdout.trim().split('\n').map(line => JSON.parse(line));
				resolve({ code: error?.code ?? 0, messages });
			} catch {
				reject(new Error('Invalid JSON on stdout'));
			}
		});
		child.stdin.end(requests.map(request => JSON.stringify({ jsonrpc: '2.0', ...request }) + '\n').join(''));
	});
}

export async function parity(t, entry, { scenario, fail, missing, altered }, { env = {} } = {}) {
	const store = await mkdtemp(join(tmpdir(), 'dgt-parity-'));
	t.after(() => rm(store, { recursive: true, force: true }));
	const settings = { ...env, DGT_STORE: store };
	const exercised = new Set();
	async function pair(operation, args) {
		const cli = await execute(entry, settings, [operation, JSON.stringify(args)]);
		assert.equal(cli.messages.length, 1);
		const [result] = cli.messages;
		assert.equal(cli.code, result.ok ? 0 : 1);
		const mcp = await execute(entry, settings, ['--mcp'], [
			...initialize, { id: 3, method: 'tools/call', params: { name: 'game.' + operation, arguments: args } }
		]);
		assert.equal(mcp.code, 0);
		assert.deepEqual(mcp.messages.map(r => [r.jsonrpc, r.id]), [['2.0', 1], ['2.0', 2], ['2.0', 3]]);
		const [hello, list, call] = mcp.messages;
		assert.equal(hello.result.protocolVersion, '2025-06-18');
		assert.deepEqual(list.result.tools.map(tool => tool.name).sort(), operations.map(op => 'game.' + op).sort());
		const response = call.result;
		assert.equal(response.isError, !result.ok);
		assert.deepEqual(JSON.parse(response.content[0].text), response.structuredContent);
		const other = response.structuredContent;
		if (operation === 'record' && result.run) {
			assert.notEqual(result.run, other.run);
			assert.deepEqual({ ...result, run: other.run }, other);
		} else assert.deepEqual(result, other);
		exercised.add(operation);
		return [result, other];
	}

	const [catalog] = await pair('describe', {});
	assert.ok(catalog.scenarios.some(s => s.id === scenario));
	assert.ok((await pair('check', { scenario }))[0].ok);
	for (const [id, status] of [[scenario, 'passed'], [fail, 'failed'], [missing, 'unavailable']]) {
		const [report] = await pair('play', { scenario: id });
		assert.equal(report.ok, status === 'passed');
		assert.ok(report.checks.some(check => check.required && check.status === status));
	}
	for (const args of [{ scenario: 'unregistered-scenario' }, { scenario, fixture: 'unregistered' },
		{ scenario, action: 'unregistered' }]) {
		const [denied] = await pair('play', args);
		assert.equal(denied.ok, false);
		assert.ok(['invalid-arguments', 'unknown-scenario'].includes(denied.error));
	}
	const [a, b] = await pair('record', { scenario });
	assert.ok(a.ok);
	const [changed] = await pair('record', { scenario: altered });
	assert.ok(changed.run);
	const { run } = a;
	for (const [operation, key] of [['inspect', 'trace'], ['profile', 'samples'], ['capture', 'capture']]) {
		const [report] = await pair(operation, { run });
		if (a.evidence[key] == null) assert.equal(report.error, 'evidence-unavailable');
		else assert.deepEqual(report[key], a.evidence[key]);
	}
	const [playback] = await pair('replay', { run: b.run });
	assert.equal(playback.mode, 'recorded');
	assert.deepEqual(playback.recording, b.evidence.recording);
	assert.ok((await pair('diff', { run, other: b.run }))[0].equal);
	const [diff] = await pair('diff', { run, other: changed.run });
	assert.equal(diff.equal, false);
	assert.ok(diff.divergence);
	assert.deepEqual(exercised, new Set(operations));
	return diff.divergence;
}
