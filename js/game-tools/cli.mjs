// The executable imports its trusted, static registry and calls main(table).
// The wire boundary accepts names and opaque run handles only.
import { randomBytes } from 'node:crypto';
import { constants } from 'node:fs';
import { lstat, mkdir, open, writeFile } from 'node:fs/promises';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { createInterface } from 'node:readline';
import { DiagnosticError, preflight, requireThat, runScenario } from './runner.mjs';
import { compareRecordings, replayRecording } from './trace.mjs';

const operations = {
	describe: ['List registered scenarios or describe one.', 'scenario'],
	check: ['Validate a registered scenario before play.', 'scenario'],
	play: ['Run the registered controls on a disposable fixture.', 'scenario'],
	record: ['Run a fixture and save its approved local observations.', 'scenario'],
	inspect: ['Read the recorded transfer trace.', 'run'],
	replay: ['Play back compatible recorded observations. No fresh writes.', 'run'],
	diff: ['Find the first divergent field in two compatible recordings.', 'run', 'other'],
	profile: ['Inspect recent samples and missing instruments.', 'run'],
	capture: ['Read the optional checkpoint captured by this fixture.', 'run']
};

const tools = Object.entries(operations).map(([operation, [description, ...keys]]) => ({
	name: 'game.' + operation, description,
	inputSchema: {
		type: 'object', additionalProperties: false, required: operation === 'describe' ? [] : keys,
		properties: Object.fromEntries(keys.map(key => [key, { type: 'string' }]))
	}
}));

const maxReportBytes = 8 * 1024 * 1024;
const safeCodes = new Set([
	'unknown-scenario', 'unknown-operation', 'invalid-arguments', 'unknown-run', 'evidence-unavailable',
	'incompatible-recording', 'storage-unavailable', 'report-too-large', 'timeout', 'unexpected-step',
	'unfinished-steps', 'driver-failed', 'invalid-descriptor', 'unknown-driver', 'unknown-fixture',
	'incompatible-surface', 'invalid-roles', 'invalid-action', 'invalid-timeout', 'invalid-checks'
]);

function isPrivate(info) {
	return (info.mode & 0o077) === 0 && (!process.getuid || info.uid === process.getuid());
}

async function storePath() {
	const path = process.env.DGT_STORE || join(homedir(), '.local', 'state', 'distributed', 'game-tools');
	await mkdir(path, { recursive: true, mode: 0o700 });
	const info = await lstat(path);
	requireThat(info.isDirectory() && isPrivate(info), 'storage-unavailable');
	return path;
}

async function save({ scenario, evidence }) {
	const body = JSON.stringify({ version: 1, scenario, evidence });
	requireThat(Buffer.byteLength(body) <= maxReportBytes, 'report-too-large');
	const run = randomBytes(16).toString('hex');
	try {
		await writeFile(join(await storePath(), run + '.json'), body, { flag: 'wx', mode: 0o600 });
	} catch {
		throw new DiagnosticError('storage-unavailable');
	}
	return run;
}

async function load(table, run) {
	requireThat(/^[0-9a-f]{32}$/.test(run), 'unknown-run');
	let file;
	try {
		file = await open(join(await storePath(), run + '.json'),
			constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK);
		const info = await file.stat();
		requireThat(info.isFile() && info.nlink === 1 && isPrivate(info) && info.size <= maxReportBytes, 'unknown-run');
		const report = JSON.parse(await file.readFile('utf8'));
		requireThat(report.version === 1 && table.has(report.scenario), 'unknown-run');
		return report;
	} catch {
		throw new DiagnosticError('unknown-run');
	} finally {
		await file?.close();
	}
}

function entry(table, id) {
	const value = table.get(id);
	requireThat(value, 'unknown-scenario');
	preflight(value.scenario, value.driver);
	return value;
}

async function playback(table, report) {
	const { scenario, driver } = entry(table, report.scenario);
	requireThat(report.evidence?.recording, 'evidence-unavailable');
	try {
		return replayRecording(report.evidence.recording, await driver.meta(scenario.fixture));
	} catch {
		throw new DiagnosticError('incompatible-recording');
	}
}

async function invoke(table, operation, args) {
	requireThat(Object.hasOwn(operations, operation), 'unknown-operation');
	const [, ...keys] = operations[operation];
	requireThat(args && typeof args === 'object' && !Array.isArray(args)
		&& Object.keys(args).every(k => keys.includes(k) && typeof args[k] === 'string')
		&& (operation === 'describe' || keys.every(k => Object.hasOwn(args, k))), 'invalid-arguments');
	if (operation === 'describe') {
		const ids = args.scenario === undefined ? [...table.keys()] : [args.scenario];
		return { ok: true, scenarios: ids.map(id => entry(table, id).scenario) };
	}
	if (operation === 'check') {
		const { scenario } = entry(table, args.scenario);
		return { ok: true, scenario: scenario.id };
	}
	if (operation === 'play' || operation === 'record') {
		const record = operation === 'record';
		const report = await runScenario(entry(table, args.scenario), { record });
		if (record) {
			report.evidence.recording = await playback(table, report);
			report.run = await save(report);
		}
		return report;
	}
	const { run, other } = args;
	const report = await load(table, run);
	if (operation === 'replay') {
		return { ok: true, run, mode: 'recorded', recording: await playback(table, report) };
	}
	if (operation === 'diff') {
		const a = await playback(table, report);
		const b = await playback(table, await load(table, other));
		try {
			const diff = compareRecordings(a, b);
			return { ok: diff.equal, run, other, ...diff };
		} catch {
			throw new DiagnosticError('incompatible-recording');
		}
	}
	const field = { inspect: 'trace', profile: 'samples', capture: 'capture' }[operation];
	const value = report.evidence?.[field];
	if (value == null) return { ok: false, run, error: 'evidence-unavailable' };
	return { ok: true, run, [field]: value };
}

export async function dispatch(table, operation, args) {
	try {
		return await invoke(table, operation, args);
	} catch (error) {
		const code = error instanceof DiagnosticError && safeCodes.has(error.message) ? error.message : 'driver-failed';
		return { ok: false, error: code };
	}
}

function parse(line) {
	if (typeof line !== 'string' || Buffer.byteLength(line) > 16384) return;
	try { return JSON.parse(line); } catch { return; }
}

const write = message => process.stdout.write(JSON.stringify(message) + '\n');

async function serve(table) {
	const lines = createInterface({ input: process.stdin, crlfDelay: Infinity });
	let initialized = false;
	for await (const line of lines) {
		const request = parse(line);
		const reply = { jsonrpc: '2.0', id: null };
		const reject = (code, message) => write({ ...reply, error: { code, message } });
		if (request === undefined) {
			reject(-32700, 'Parse error');
			continue;
		}
		if (request?.jsonrpc !== '2.0' || typeof request.method !== 'string') {
			reject(-32600, 'Invalid request');
			continue;
		}
		if (!Object.hasOwn(request, 'id')) continue; // MCP notifications need no reply.
		const { id, method, params } = request;
		if (typeof id !== 'string' && !Number.isSafeInteger(id)) {
			reject(-32600, 'Invalid request');
			continue;
		}
		reply.id = id;
		if (method === 'initialize') {
			initialized = true;
			reply.result = {
				protocolVersion: '2025-06-18', capabilities: { tools: {} },
				serverInfo: { name: 'distributed-game', version: '1.0.0' }
			};
		} else if (method === 'ping') reply.result = {};
		else if (!initialized) {
			reject(-32002, 'Initialize first');
			continue;
		} else if (method === 'tools/list') reply.result = { tools };
		else if (method === 'tools/call') {
			const tool = tools.find(item => item.name === params?.name);
			if (!tool) {
				reject(-32602, 'Unknown tool');
				continue;
			}
			const result = await dispatch(table, tool.name.slice(5), params.arguments ?? {});
			reply.result = {
				isError: !result.ok, structuredContent: result,
				content: [{ type: 'text', text: JSON.stringify(result) }]
			};
		} else {
			reject(-32601, 'Method not found');
			continue;
		}
		write(reply);
	}
}

export async function main(table, argv = process.argv.slice(2)) {
	if (argv.length === 1 && argv[0] === '--mcp') return serve(table);
	const [operation, args = '{}'] = argv;
	const result = await dispatch(table, operation, argv.length <= 2 ? parse(args) : undefined);
	write(result);
	if (!result.ok) process.exitCode = 1;
}
