// Local registrations are trusted application code. A client selects a name,
// never a module, path, expression, URL or set of driver options.
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

export class DiagnosticError extends Error {}
export function requireThat(condition, code) {
	if (!condition) throw new DiagnosticError(code);
}
const name = x => typeof x === 'string' && /^[a-z][a-z0-9-]{0,62}$/.test(x);
const list = xs => Array.isArray(xs) && xs.length > 0 && xs.length <= 128 && xs.every(name);
const unique = xs => list(xs) && new Set(xs).size === xs.length;
const shape = (obj, keys) => obj && typeof obj === 'object' && !Array.isArray(obj)
	&& Object.keys(obj).every(k => keys.includes(k));

export function preflight(s, driver) {
	requireThat(shape(s, ['version','id','driver','fixture','surface','roles','steps','checks','timeoutMs'])
		&& s.version === 1 && name(s.id), 'invalid-descriptor');
	requireThat(name(s.driver) && driver?.id === s.driver && typeof driver.run === 'function', 'unknown-driver');
	requireThat(name(s.fixture) && driver.fixtures.includes(s.fixture), 'unknown-fixture');
	requireThat(shape(s.surface, ['schemaVersion','protocolVersion','name']) && s.surface.schemaVersion === 3
		&& s.surface.protocolVersion === 1 && name(s.surface.name)
		&& Object.keys(s.surface).every(k => driver.surface[k] === s.surface[k]), 'incompatible-surface');
	requireThat(unique(s.roles) && s.roles.length === driver.roles.length
		&& driver.roles.every(r => s.roles.includes(r)), 'invalid-roles');
	requireThat(list(s.steps) && s.steps.every(step => driver.actions.includes(step)), 'invalid-action');
	requireThat(Number.isSafeInteger(s.timeoutMs) && s.timeoutMs > 0 && s.timeoutMs <= 300000, 'invalid-timeout');
	requireThat(Array.isArray(s.checks) && s.checks.every(c => shape(c, ['id','required'])
		&& typeof c.required === 'boolean' && driver.checks.includes(c.id))
		&& unique(s.checks.map(c => c.id)) && s.checks.some(c => c.required), 'invalid-checks');
	return s;
}

export function registry(entries) {
	const table = new Map();
	for (const { scenario, driver } of entries) {
		const copy = structuredClone(scenario);
		preflight(copy, driver);
		requireThat(!table.has(copy.id), 'duplicate-scenario');
		table.set(copy.id, { scenario: copy, driver });
	}
	return table;
}

// Evaluate only registered observations. Neither exception text nor raw
// action payloads are suitable for a tool result.
export async function runScenario({scenario, driver}, {record = false} = {}) {
	const s = preflight(scenario, driver);
	const root = await mkdtemp(join(tmpdir(), 'game-scenario-'));
	const controller = new AbortController();
	const timer = setTimeout(() => controller.abort(), s.timeoutMs);
	let index = 0;
	const step = action => {
		requireThat(!controller.signal.aborted, 'timeout');
		requireThat(index < s.steps.length && action === s.steps[index], 'unexpected-step');
		index++;
	};
	try {
		// Drivers must observe signal and release their resources in finally.
		const result = await driver.run({root, signal: controller.signal, step, record, fixture: s.fixture});
		requireThat(!controller.signal.aborted, 'timeout');
		requireThat(index === s.steps.length, 'unfinished-steps');
		const checks = s.checks.map(({id, required}) => {
			const value = Object.hasOwn(result.checks ?? {}, id) ? result.checks[id] : undefined;
			if (typeof value === 'boolean')
				return {id, required, status: value ? 'passed' : 'failed', observation: value};
			if (value === 'skipped')
				return {id, required, status: 'skipped', reason: 'skipped-by-driver'};
			return {id, required, status: 'unavailable',
				reason: value == null ? 'missing-observation' : 'invalid-observation'};
		});
		const ok = checks.every(c => c.status === 'passed' || (!c.required && c.status !== 'failed'));
		return {version: 1, scenario: s.id, ok, checks, steps: s.steps.slice(),
			// Driver projection is explicit. No spreading raw results into reports.
			evidence: driver.project ? driver.project(result, record) : {}};
	} catch (e) {
		if (controller.signal.aborted) throw new DiagnosticError('timeout');
		if (e instanceof DiagnosticError) throw e;
		throw new DiagnosticError('driver-failed');
	} finally {
		clearTimeout(timer);
		await rm(root, {recursive:true, force:true});
	}
}
