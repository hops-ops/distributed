import { readFile, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { isDeepStrictEqual } from 'node:util';

// The viewer reads the first value of a query key. JSON would keep the
// last one, silently assigning measurements to a different preset.
export function renderQuery(value) {
	const query = new URLSearchParams(value);
	const keys = new Set();
	for (const key of query.keys()) {
		if (keys.has(key)) throw new Error('Duplicate renderer option ' + key);
		keys.add(key);
	}
	return query;
}

function compare(rounds, series, blocks) {
	const values = i => rounds.flatMap(pair => pair[i][series] ?? []).sort((a, b) => a - b);
	const before = values(0), after = values(1);
	if (!before.length || before.length !== after.length || !before.every(Number.isFinite) ||
		!after.every(Number.isFinite)) return;
	const percentile = p => [before, after].map(a => a[Math.ceil(a.length * p) - 1]);
	const result = { median: percentile(.5), p95: percentile(.95) };
	const deltas = [];
	for (const pair of rounds) {
		const [a, b] = pair.map(r => r[blocks]);
		if (!a?.length || a.length !== b?.length || !a.every(Number.isFinite) || !b.every(Number.isFinite)) return result;
		for (let i = 0; i < a.length; i++) deltas.push(b[i] - a[i]);
	}
	deltas.sort((a, b) => a - b);
	const mid = deltas.length / 2;
	return { ...result, blocks: deltas.length, wins: deltas.filter(d => d < 0).length,
		change: (deltas[Math.ceil(mid) - 1] + deltas[Math.floor(mid)]) / 2 };
}

// Pool the original samples for each scene. Keep all per-round pairs so
// the image, timing trace and JSON always describe one particular run.
export function comparisons(reports) {
	const scenes = new Map();
	const baselines = reports.filter(r => r.build === 'before');
	for (const before of baselines) {
		const { name, round } = before;
		const candidates = reports.filter(r => r.build === 'after' && r.name === name && r.round === round);
		if (!candidates.length) throw new Error('Missing comparison for ' + name);
		if (candidates.length > 1) throw new Error('Duplicate comparison for ' + name);
		const [after] = candidates;
		const rounds = scenes.get(name) ?? [];
		if (rounds.some(([r]) => r.round === round)) throw new Error('Duplicate comparison for ' + name);
		if (before.inputs !== after.inputs || (rounds.length && rounds[0][0].inputs !== before.inputs)) {
			throw new Error('Different frame inputs across comparisons of ' + name);
		}
		const pair = [before, after];
		for (const r of pair) {
			const reference = rounds[0]?.[0] ?? before;
			if (reference.graphics?.timestamps !== r.graphics?.timestamps ||
				['paired', 'vendor', 'architecture', 'isFallbackAdapter', 'chromium', 'width', 'height', 'warmup', 'frames']
					.some(key => reference[key] !== r[key])) {
				throw new Error('Incompatible measurement conditions for ' + name);
			}
		}
		if (rounds.length && pair.some((r, i) => ['sha256', 'bindingsSha256']
			.some(key => r.binary?.[key] !== rounds[0][i].binary?.[key]))) {
			throw new Error('Renderer changed across rounds for ' + name);
		}
		// A valid pair can compare different sampling modes on the same
		// binary. Pool only repeats of those exact settings on each side.
		if (rounds.length && pair.some((r, i) => !isDeepStrictEqual(r.settings, rounds[0][i].settings))) {
			throw new Error('Renderer settings changed across rounds for ' + name);
		}
		rounds.push(pair);
		scenes.set(name, rounds);
	}
	if (reports.length !== 2 * baselines.length) throw new Error('Missing baseline for an unmatched comparison');
	return Array.from(scenes, ([name, rounds]) => ({
		name, rounds,
		gpuMs: compare(rounds, 'gpuMs', 'blockMs'),
		cpuSamples: compare(rounds, 'cpuSamples', 'cpuBlocks'),
		queueSamples: compare(rounds, 'queueSamples', 'queueBlocks')
	}));
}

/** Local report. Inline the metrics so it works from file:// with no server. */
export async function writeComparison(directory, reports) {
	const template = await readFile(new URL('./render-report.html', import.meta.url), 'utf8');
	const data = JSON.stringify(comparisons(reports)).replaceAll('<', '\\u003c');
	await writeFile(join(directory, 'index.html'), template.replace('/* results */', () => data));
}
