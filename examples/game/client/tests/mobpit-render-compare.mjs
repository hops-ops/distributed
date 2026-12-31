/**
 * Run deterministic views without a gateway. Pass a directory containing a
 * second build via MOBPIT_BASE_RENDERER to compare both in the same browser.
 * Optional files include rendered pixels from the retained frame, unaffected
 * by UI panels, CSS scaling or the canvas compositor.
 */
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { mkdir, readFile, stat, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { webGpuArgs } from './helpers/webgpu-launch.mjs';
import { compareFrames } from './helpers/render-pixels.mjs';
import { comparisons, renderQuery, writeComparison } from './helpers/render-report.mjs';
import { comparisonBlock as block, comparisonWindow, maxRecordingBytes, recordingFromJson } from '../src/mobpit/render-recording.ts';
import { scenes } from '../src/mobpit/replay-scenes.ts';

const sequence = process.env.MOBPIT_RENDER_SEQUENCE;
const output = process.env.MOBPIT_RENDER_REPORT;
assert.ok(!sequence || !output, 'Export images and measure timings in separate runs');
const baseline = process.env.MOBPIT_BASE_RENDERER;
const candidate = process.env.MOBPIT_RENDERER;
const builds = baseline ? ['before', 'after'] : ['after'];
// Alternate order to avoid systematically warming the GPU for one build.
const rounds = Number(process.env.MOBPIT_RENDER_ROUNDS ?? 1);
assert.ok(Number.isSafeInteger(rounds) && rounds >= 1 && rounds <= 30);
if (sequence) assert.equal(rounds, 1, 'Export a single sequence at a time');
const paired = !!baseline && (!!sequence || process.env.MOBPIT_RENDER_INTERLEAVE !== '0');
const stepped = paired || !!sequence;
const take = process.env.MOBPIT_RENDER_TAKE;
const last = process.env.MOBPIT_RENDER_END;
const selected = process.argv.slice(2);
assert.ok(!take || !selected.length, 'Use a local recording or named scenes in one run');
assert.ok(take || last === undefined, 'MOBPIT_RENDER_END requires MOBPIT_RENDER_TAKE');
if (take) assert.ok((await stat(take)).size <= maxRecordingBytes, 'Recording exceeds 64 MiB');
const range = take ? comparisonWindow(recordingFromJson(await readFile(take, 'utf8')).frames.length,
	last === undefined ? undefined : Number(last)) : comparisonWindow(240);
const names = take ? ['capture'] : selected.length ? [...new Set(selected)] : Object.keys(scenes);
if (!take) for (const name of names) assert.ok(Object.hasOwn(scenes, name), name);
if (output || sequence) await mkdir(output || sequence, { recursive: true });
const beforeQuery = renderQuery(process.env.MOBPIT_BASE_QUERY ?? process.env.MOBPIT_RENDER_QUERY);
const afterQuery = renderQuery(process.env.MOBPIT_RENDER_QUERY);
if (sequence) for (const query of [beforeQuery, afterQuery]) query.set('profile', 'off');
if (baseline) assert.equal(beforeQuery.get('profile') === 'off', afterQuery.get('profile') === 'off',
	'Both builds must use the same profiling mode');
const digest = bytes => createHash('sha256').update(bytes).digest('hex');
// Hold both halves of the build for every page, including the default
// candidate. Another build can replace the public files during a long run.
const binaries = new Map();
for (const build of builds) {
	const directory = build === 'before' ? baseline : candidate ?? 'public/mobpit-renderer';
	const [js, wasm] = await Promise.all([
		readFile(resolve(directory, 'mobpit_renderer.js'), 'utf8'),
		readFile(resolve(directory, 'mobpit_renderer_bg.wasm'))
	]);
	const label = build === 'before' ? process.env.MOBPIT_BASE_LABEL : process.env.MOBPIT_RENDER_LABEL;
	const info = { label, bytes: wasm.length, sha256: digest(wasm), bindingsSha256: digest(js) };
	binaries.set(build, { info, js, wasm });
}
process.env.GAME_CODEGEN = 'external';
const vite = await createServer({ server: { host: '127.0.0.1', port: 0, strictPort: false, watch: null }, logLevel: 'warn',
	optimizeDeps: { entries: ['mobpit/replay/index.html'] } });
let browser;
const reports = [];

function movingFrame(name) {
	if (take) return range.middle;
	return name === 'combat' ? 105 : name === 'doorway' ? 150 : 135;
}

function filename({ name, build, round }) {
	return name + '-' + build + (rounds > 1 ? '-' + round : '');
}

async function exportFrame(view, suffix = '') {
	const download = view.page.waitForEvent('download');
	await view.page.locator('#save').click();
	await (await download).saveAs(resolve(output, filename(view) + suffix + '.png'));
}

// Export the scored interval with no skipped poses. PNG readback and disk
// writes serialize presentation, so this mode never emits timing samples.
async function exportSequence(views) {
	const name = views[0].name;
	const info = {
		start: range.warmup + 1, end: range.end, inputs: views[0].inputs,
		chromium: browser.version(),
		builds: views.map(({ build, query }) => ({ build, settings: Object.fromEntries(query), ...binaries.get(build).info }))
	};
	for (let end = info.start; end <= info.end; end++) {
		for (const view of views) {
			await view.page.evaluate(end => window.replay.playTo(end), end);
			await waitForFrame(view, end);
		}
		if (views.length === 2) await checkLens(views, end);
		for (const view of views) {
			const image = await view.page.evaluate(end => window.replay.png(end), end);
			const prefix = 'data:image/png;base64,';
			assert.ok(image.startsWith(prefix), 'Could not export frame ' + end);
			const file = filename(view) + '-' + String(end).padStart(4, '0') + '.png';
			await writeFile(resolve(sequence, file), Buffer.from(image.slice(prefix.length), 'base64'));
		}
		if (end % block === 0) console.log(name, end, '/', info.end);
	}
	for (const view of views) await view.page.close();
	await writeFile(resolve(sequence, name + '.json'), JSON.stringify(info, null, 2));
}

async function prepare(name, build, round) {
	const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
	page.setDefaultTimeout(120_000);
	const errors = [];
	page.on('pageerror', error => {
		errors.push(error.message);
		console.error(name, build, error.message);
	});
	page.on('requestfailed', request => console.warn(request.url().slice(0, 140), request.failure()?.errorText));
	page.on('crash', () => console.error(name, build, 'page crashed'));
	page.on('console', msg => { if (msg.type() === 'error' || msg.text().startsWith('[replay]')) console.error(msg.text().slice(0, 900)); });
	// The reference clips have no pending pointer input. Older
	// builds expose the same lens angles in orbit coordinates.
	const { js, wasm } = binaries.get(build);
	const compat = `
	if (!PitRenderer.prototype.restoreCamera) {
		PitRenderer.prototype.restoreCamera = function ([yaw, pitch, distance, , , , lookYaw, lookPitch]) {
			if (this.view() === 'first') {
				this.look((this.aimYaw() - lookYaw) / 0.0025, (this.aimPitch() - lookPitch) / 0.0025);
				return;
			}
			this.setCamera(yaw - Math.PI / 2, Math.PI / 2 - pitch, distance);
		};
	}`;
	let loadedJs = false, loadedWasm = false;
	await page.route(url => url.pathname.endsWith('/mobpit_renderer.js'), route => {
		loadedJs = true;
		return route.fulfill({ body: take ? js : js + compat, contentType: 'application/javascript' });
	});
	await page.route(url => url.pathname.endsWith('/mobpit_renderer_bg.wasm'), route => {
		loadedWasm = true;
		return route.fulfill({ body: wasm, contentType: 'application/wasm' });
	});
	await page.addInitScript(() => {
		const startTime = performance.now();
		const report = () => {
			const seconds = Math.round((performance.now() - startTime) / 1000);
			const status = document.getElementById('status');
			const frame = document.getElementById('position');
			if (status?.hidden && document.getElementById('play').textContent === 'Play') return;
			console.info('[replay]', location.search, seconds + ' s', status?.hidden ? frame?.textContent : status?.textContent);
		};
		setInterval(report, 30_000);
	});
	const query = new URLSearchParams(build === 'before' ? beforeQuery : afterQuery);
	for (const key of ['capture', 'paired', 'scene', 'end', 'paused']) query.delete(key);
	if (take) {
		query.set('capture', '1');
		query.set('end', String(range.end));
	} else query.set('scene', name);
	query.set('benchmark', '1');
	if (stepped) query.set('paired', '1');
	const url = new URL('mobpit/replay/?' + query, vite.resolvedUrls.local[0]);
	await page.goto(url.href, { waitUntil: 'domcontentloaded' });
	if (take) {
		await page.waitForFunction(() => !!window.replay);
		await page.locator('#file').setInputFiles(resolve(take));
	}
	const view = { page, errors, name, build, round, query };
	await waitForFrame(view, stepped ? range.warmup : range.end);
	assert.ok(loadedJs && loadedWasm, 'Both pinned renderer files must be loaded');
	view.timestamps = await page.evaluate(() => window.replay.graphics().timestamps);
	assert.equal(view.timestamps === undefined, query.get('profile') === 'off', 'Requested profiler unavailable');
	// A large take may be private. Only bring back a digest of the
	// normalized, actually played inputs. Never include its local name.
	view.inputs = await page.evaluate(async () => {
		const data = new TextEncoder().encode(window.replay.reference());
		const digest = await crypto.subtle.digest('SHA-256', data);
		return Array.from(new Uint8Array(digest), byte => byte.toString(16).padStart(2, '0')).join('');
	});
	return view;
}

async function waitForFrame({ page, errors }, end) {
	await page.waitForFunction(end => {
		const position = document.getElementById('position');
		const status = document.getElementById('status');
		return Number(position?.dataset.frame) === end || (status && !status.hidden && !status.textContent.startsWith('Preparing'));
	}, end, { timeout: take ? 4_200_000 : 420_000 });
	assert.deepEqual(errors, []);
	const failure = await page.locator('#status').evaluate(el => el.hidden ? '' : el.textContent);
	assert.equal(failure, '');
	await page.waitForFunction(() => !window.replay.graphics().inFlight, undefined, { timeout: 60_000 });
	// Drain before switching pages, including profiles without query support.
	await page.evaluate(() => document.querySelector('canvas').getContext('webgpu')
		.getConfiguration().device.queue.onSubmittedWorkDone());
}

async function checkLens(pair, frame) {
	const [a, b] = await Promise.all(pair.map(({ page }) => page.evaluate(() => window.replay.lens())));
	assert.ok(a.length === b.length && a.every((v, i) => Math.abs(v - b[i]) <= 1e-6),
		pair[0].name + ' lens differs at frame ' + frame + ' (' + a + ' vs ' + b + ')');
}

async function differences(page, name, round) {
	const result = {};
	for (const key of paired && movingFrame(name) ? ['movement', 'hold'] : ['hold']) {
		const suffix = key === 'movement' ? '-moving.png' : '.png';
		const file = build => resolve(output, filename({ name, build, round }) + suffix);
		result[key] = await compareFrames(page, await readFile(file('before')), await readFile(file('after')));
	}
	return result;
}

async function collect({ page, name, build, round, query, inputs }) {
	const stats = await page.evaluate(async ({ block, warmup, local }) => {
		const status = document.getElementById('status');
		if (!status.hidden) throw new Error(status.textContent);
		const canvas = document.querySelector('canvas');
		const device = canvas.getContext('webgpu').getConfiguration().device;
		await device.queue.onSubmittedWorkDone();
		const { vendor, architecture, isFallbackAdapter } = device.adapterInfo;
		const { frames, ...graphics } = window.replay.graphics();
		const scored = (frames ?? []).filter(f => f.id > warmup);
		const draws = window.replay.draws();
		const rows = draws.slice(warmup);
		const sorted = a => a.sort((a,b) => a - b);
		const percentile = (a, p) => a[Math.ceil(a.length * p) - 1];
		const blocks = a => block && a.length === rows.length && a.every(Number.isFinite) ?
			Array.from({ length: rows.length / block }, (_, i) =>
				percentile(sorted(a.slice(i * block, (i + 1) * block)), 0.5)) : undefined;
		const describe = values => {
			const a = sorted(values.filter(Number.isFinite));
			return [0.5, 0.95, 0.99].map(p => Number(percentile(a, p)?.toFixed(2)));
		};
		const gpuMs = scored.map(f => f.passMs);
		const cpuSamples = rows.map(r => r.cpu);
		const queueSamples = rows.flatMap(r => r.queue ?? []);
		return {
			label: document.getElementById('scene').selectedOptions[0].textContent,
			vendor, architecture, isFallbackAdapter, width: canvas.width, height: canvas.height,
			frames: draws.length, warmup, graphics,
			measured: scored.length,
			timed: scored.filter(f => Number.isFinite(f.passMs)).length,
			gpuPassMs: describe(gpuMs),
			gpuMovingMs: local ? undefined : describe(scored.filter(f => f.id <= 210).flatMap(f => f.passMs ?? [])),
			gpuHoldMs: local ? undefined : describe(scored.filter(f => f.id > 210).flatMap(f => f.passMs ?? [])),
			gpuMs,
			sample: frames?.at(-1)?.passes.map(p => [p.name, p.ms, p.coveredMs]),
			intervalMs: describe(rows.slice(1).flatMap((r, i) =>
				block && (i + 1) % block === 0 ? [] : [r.at - rows[i].at])),
			blockMs: blocks(gpuMs),
			cpuMs: describe(cpuSamples), cpuSamples, cpuBlocks: blocks(cpuSamples),
			queueMs: describe(queueSamples), queueSamples, queueBlocks: blocks(queueSamples),
			// The paused panel can precede the final async timestamp map.
			// Read the completed profile for both the trace and its summary.
			passMs: graphics.work.ms === undefined ? 'Unavailable' : graphics.work.ms.toFixed(2) + ' ms',
			passes: graphics.work.passes.slice(0, 9).map(p => [p.name,
				p.ms === undefined ? (p.draws + p.dispatches) + ' calls' : p.ms.toFixed(2) + ' ms'])
		};
	}, { block: paired ? block : 0, warmup: range.warmup, local: !!take });
	assert.ok(stats.frames === range.end && stats.width > 0 && stats.height > 0);
	assert.equal(stats.cpuSamples.length, range.scored);
	if (!stats.graphics.timestamps) assert.equal(stats.queueSamples.length, range.scored, 'missing pacer completions');
	if (stats.graphics.timestamps) {
		// Setup can exceed 256 passes during streaming. Require every
		// scored frame, including the expensive ones, in both builds.
		assert.equal(stats.timed, range.scored,
			name + ' ' + build + ' missing scored GPU samples (' + stats.graphics.dropped + ' dropped total)');
	}
	if (process.env.MOBPIT_WEBGPU_SWIFTSHADER !== '1') assert.ok(!stats.graphics.software, 'hardware WebGPU required');
	const report = { name, build, round, paired, inputs, chromium: browser.version(), binary: binaries.get(build).info, moving: paired ? movingFrame(name) : undefined, settings: Object.fromEntries(query), ...stats };
	assert.ok(!stats.graphics.film[14], 'Optional shader rejected');
	console.log(JSON.stringify({ ...report, sample: undefined, gpuMs: undefined, cpuSamples: undefined, queueSamples: undefined, graphics: undefined,
		peakBytes: stats.graphics.resources?.peakBytes, dropped: stats.graphics.dropped }));
	if (output || baseline) reports.push({ ...report, file: filename(report) });
	if (output) {
		if (process.env.MOBPIT_RENDER_VIEWER === '1') {
			await page.screenshot({ path: resolve(output, filename(report) + '-viewer.png') });
		}
		await exportFrame({ page, name, build, round });
		const pair = reports.filter(r => r.name === name && r.round === round);
		if (pair.length === 2) {
			const after = pair.find(r => r.build === 'after');
			after.difference = await differences(page, name, round);
			console.log('absolute RGB difference', name, round, after.difference);
		}
		for (const { file, ...data } of pair) {
			await writeFile(resolve(output, file + '.json'), JSON.stringify(data, null, 2));
		}
	}
	await page.close();
	return report;
}

try {
	await vite.listen();
	browser = await chromium.launch({
		channel: 'chromium', headless: true, executablePath: process.env.MOBPIT_CHROMIUM,
		args: webGpuArgs(process.env.MOBPIT_WEBGPU_SWIFTSHADER === '1')
	});

	for (const name of names) {
		for (let round = 1; round <= rounds; round++) {
			const order = round % 2 ? builds : [...builds].reverse();
			const pair = [];
			for (const build of order) {
				const view = await prepare(name, build, round);
				if (stepped) pair.push(view);
				else await collect(view);
			}
			if (!stepped) continue;
			if (paired) assert.equal(pair[0].inputs, pair[1].inputs, 'The two renderers must receive identical frame inputs');
			if (sequence) {
				await exportSequence(pair);
				continue;
			}
			assert.equal(pair[0].timestamps, pair[1].timestamps, 'Timestamp support must match across builds');
			await checkLens(pair, range.warmup);
			// Both shots have already rendered every setup frame. Alternate
			// AB and BA blocks, with no idle time in the measured intervals.
			for (let end = range.warmup + block; end <= range.end; end += block) {
				for (const view of pair) {
					await view.page.evaluate(end => window.replay.playTo(end), end);
					await waitForFrame(view, end);
				}
				await checkLens(pair, end);
				// Sample the breach and handoff during the action. Only read
				// pixels between blocks, after both queues have drained.
				if (output && end === movingFrame(name)) {
					for (const view of pair) await exportFrame(view, '-moving');
				}
				pair.reverse();
			}
			const a = await collect(pair[0]);
			const b = await collect(pair[1]);
			for (const key of ['vendor', 'architecture', 'width', 'height', 'frames']) {
				assert.equal(a[key], b[key], key + ' must match across builds');
			}
		}
		// Sequential and terminal-only comparisons must pass the same
		// checks as the pairs embedded in an offline report.
		if (baseline && !sequence) {
			if (output) await writeComparison(output, reports);
			else comparisons(reports);
		}
	}
} finally {
	await browser?.close();
	await vite.close();
}
