#!/usr/bin/env node
/** Opt-in, headless rendered review of Open Mat's deterministic input programs. */
import { mkdir, mkdtemp, readFile, readdir, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { webGpuArgs } from '../tests/helpers/webgpu-launch.mjs';
import { techniques, matPrograms, loadPrograms } from './mat-programs.mjs';
import { metricLabel, findingValue } from './mat-audit-summary.mjs';

const root = fileURLToPath(new URL('../', import.meta.url));
const usage = `Usage: node scripts/judge-mat.mjs [options]

Build the Mob Pit renderer before running. The script starts an isolated Vite
server and captures WebGPU frames in headless Chromium. It opens no visible windows.

  --programs <file>   Custom JSON programs instead of built-in drills, each
                       [id, armed, [[p1Mask,p2Mask],...]] (unsigned 16-bit masks)
  --moves <ids>        Comma-separated program IDs (default: all selected programs)
  --ticks <id:tick,...> Capture only specified controller ticks (30 Hz; decimals
                       such as slash:9.5 capture the interpolated pose)
  --failures <file>    Native audit JSON {failures:[{drill,tick,swap,player,joint,reason}]}
                       Capture each reported tick on both rigs. No failures writes an
                       empty report, without starting Chromium.
  --angles <radians>  Comma-separated camera yaws (default: 0,1.05,3.14159265)
  --size <W>x<H>      Canvas size in pixels (default: 1920x1080)
  --out <directory>   Write to an empty directory (default: temporary directory)
  --url <url>         Existing Vite Open Mat page, instead of starting a server
  --software          Use SwiftShader WebGPU for headless CI machines
  --help              Print this help

Examples:
  node scripts/judge-mat.mjs --moves slash,shield-bash
  node scripts/judge-mat.mjs --ticks shoulder:58,slash:10 --angles 0,-1.05,1.05,3.14
  node scripts/judge-mat.mjs --failures /tmp/mat-audit.json
  node scripts/judge-mat.mjs --programs freeplay.json --ticks bare2:155,arms4:131.625

Drills: ${techniques.map(m => m.id).join(', ')}
`;

function number(value, label) {
	if (String(value).trim() === '' || !Number.isFinite(Number(value))) throw new Error(`Invalid ${label}: ${value}`);
	return Number(value);
}

function validateTick(byId, id, value) {
	if (!byId.has(id)) throw new Error(`Unknown program ${id}`);
	const tick = number(value, `${id} tick`);
	if (tick < 0 || tick > byId.get(id).duration) throw new Error(`${id}: tick ${tick} outside the program`);
	return tick;
}

function requestedTicks(byId, input) {
	const ticks = new Map();
	for (const pair of input?.split(',') ?? []) {
		const [id, raw, extra] = pair.split(':');
		if (raw === undefined || extra !== undefined) throw new Error(`Expected id:tick, received ${pair}`);
		if (!ticks.has(id)) ticks.set(id, new Set());
		ticks.get(id).add(validateTick(byId, id, raw));
	}
	return ticks;
}

async function failureList(byId, path) {
	if (!path) return [];
	const data = JSON.parse(await readFile(path, 'utf8'));
	if (!Array.isArray(data.failures)) throw new Error('Expected a JSON object containing a failures array');
	return data.failures.map(f => {
		const tick = validateTick(byId, f.drill, f.tick);
		if (typeof f.swap !== 'boolean' || ![0, 1].includes(f.player) || typeof f.joint !== 'string' || typeof f.reason !== 'string') {
			throw new Error('Each failure needs drill, tick, swap (boolean), player (0 or 1), joint and reason');
		}
		return { ...f, tick };
	});
}

// Capture each action's contact and approach, the start of a freeze, and a
// recovery sample. Capped for unusually event-dense drills only.
function automaticTicks(move, inspection) {
	const ticks = new Set([0]);
	const events = inspection.events.map(e => e.tick);
	for (const tick of events.slice(0, 3)) {
		ticks.add(Math.max(0, tick - 3));
		ticks.add(tick);
	}
	if (events.length > 3) ticks.add(events.at(-1));
	if (inspection.freezes.length) ticks.add(Math.min(move.duration, inspection.freezes[0] + 1));
	const last = events.at(-1);
	ticks.add(last == null ? Math.round(move.duration / 2) : Math.min(move.duration, last + 8));
	return [...ticks].sort((a, b) => a - b);
}

const escape = value => String(value).replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]);
const castName = swap => swap ? 'Lyra · Kael' : 'Kael · Lyra';
const degrees = angle => `${Math.round(angle * 180 / Math.PI)}°`;
const ident = value => String(value).replace(/[^a-z0-9_-]/gi, '-');

function imageFigure(path, name) {
	return `<figure><a href="${escape(path)}"><img loading="lazy" decoding="async" src="${escape(path)}" alt="${escape(name)}"></a><figcaption>${escape(name)}</figcaption></figure>`;
}

function card(s) {
	const state = s.status;
	const event = state.event?.kind !== 'None' && state.event?.serial > 0 ? `${state.event.kind} ${state.event.action}` : '';
	const details = [state.action?.join(' / '), state.hitStop ? `impact pause ${state.hitStop}t` : '', event].filter(Boolean).join(' · ');
	const failures = s.failures.length ? `<ul class="flags">${s.failures.map(f => `<li>P${f.player + 1} ${escape(f.joint)} · ${escape(metricLabel(f.reason))}${Number.isFinite(f.severity) ? ` · ${findingValue(f)}` : ''}</li>`).join('')}</ul>` : '';
	return `<article class="capture${s.failures.length ? ' flagged' : ''}">
<h4>${escape(castName(s.swap))} · ${escape(degrees(s.angle))}</h4><p class="state">${escape(details)}</p>${failures}
<div class="overview">${imageFigure(s.images.clean, 'Rendered mesh')}${imageFigure(s.images.skeleton, 'Projected skeleton')}</div>
<details><summary>Joint close-ups · both fighters</summary><div class="anatomy">${imageFigure(s.images.fighters[0], `P1 · ${s.swap ? 'Lyra' : 'Kael'}`)}${imageFigure(s.images.fighters[1], `P2 · ${s.swap ? 'Kael' : 'Lyra'}`)}</div></details>
</article>`;
}

function report(metadata, selected) {
	const sectionId = id => metadata.customPrograms ? `program-${id}` : ident(id);
	const tickId = (id, tick) => metadata.customPrograms ? `sample-${id}--tick-${ident(tick)}` : `${ident(id)}-${ident(tick)}`;
	const sections = selected.map(move => {
		const samples = metadata.samples.filter(s => s.drill === move.id);
		if (!samples.length) return '';
		const ticks = [...new Set(samples.map(s => s.tick))].sort((a, b) => a - b);
		return `<section id="${sectionId(move.id)}"><h2>${escape(move.name)}</h2>${ticks.map(tick => `<h3 id="${tickId(move.id, tick)}">Tick ${escape(tick)} <small>· ${(tick / 30).toFixed(2)} s</small></h3><div class="frames">${samples.filter(s => s.tick === tick).map(card).join('')}</div>`).join('')}</section>`;
	}).join('');
	const flagged = metadata.samples.filter(s => s.failures.length);
	const links = [...new Map(flagged.map(s => [`${s.drill}:${s.tick}`, s])).values()];
	return `<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Open Mat · Joint review</title>
<style>
:root{color-scheme:dark;background:#0c1416;color:#dfe9e5;font:15px/1.5 system-ui,sans-serif}body{margin:0 auto;padding:28px;max-width:1880px}header{border-bottom:1px solid #344545;padding-bottom:20px;margin-bottom:24px}h1,h2,h3,h4,p,figure{margin:0}h1{font-size:36px;letter-spacing:-.04em}h2{font-size:25px;color:#b6edc4;margin:32px 0 8px}h3{font-size:15px;color:#b8cbc5;margin:25px 0 10px}h3 small{font-weight:400;color:#819995}h4{font-size:13px;font-weight:650}.description{max-width:90ch;color:#a0b6b1;margin:12px 0}.stats{font-variant-numeric:tabular-nums;color:#afe9b9;font-weight:600}nav{display:flex;flex-wrap:wrap;gap:8px;margin-top:16px}a{color:#b6edc4;text-decoration:none}nav a{border:1px solid #3c5550;border-radius:5px;padding:5px 8px}a:hover{text-decoration:underline}.frames{display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:12px}.capture{background:#151f21;border:1px solid #344545;border-radius:8px;padding:10px;min-width:0}.flagged{border-color:#e29d86}.state,figcaption{font-size:12px;color:#90aba6;overflow-wrap:anywhere}.state{margin:3px 0 10px;min-height:20px}.overview,.anatomy{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:8px}.anatomy{grid-template-columns:1fr}.overview img,.anatomy img{width:100%;height:auto;display:block;border-radius:4px;background:#0c1416}figcaption{margin:4px 0}.flags{padding-left:20px;color:#ffc3ab;font-size:12px}.findings{margin-top:8px}.findings a{margin-right:10px;color:#ffc3ab}details{margin-top:8px;font-size:12px;color:#b6edc4}summary{cursor:pointer;padding:5px 0}@media(max-width:1250px){.frames{grid-template-columns:repeat(2,minmax(0,1fr))}}@media(max-width:650px){body{padding:14px}.frames{grid-template-columns:1fr}}
</style><body><header><h1>Open Mat · Joint review</h1>
<p class="description">Rendered geometry from both Vesper rigs, evaluated at deterministic controller ticks. Skeleton lines project the renderer’s joints onto the image, including joints occluded by the body. Close-ups follow the projected location of each anatomy region. Open an image for full resolution.</p>
<p class="stats">${metadata.samples.length} rendered views · ${selected.length} ${metadata.customPrograms ? 'input programs' : 'drills'} · ${metadata.failures.length} reported failures</p>
${metadata.reviewFailures ? `<p class="description">${flagged.length ? 'Flagged samples link directly to the reported poses.' : 'No reported failure ticks matched your selection.'}</p>` : ''}
${links.length ? `<div class="findings">${links.map(s => `<a href="#${tickId(s.drill, s.tick)}">${escape(s.drill)} @ ${escape(s.tick)}</a>`).join('')}</div>` : ''}
<nav>${selected.map(m => `<a href="#${sectionId(m.id)}">${escape(m.name)}</a>`).join('')}<a href="manifest.json">Projection data and status JSON</a></nav>
</header>${sections || '<p>No poses to capture. Try a drill with --moves or supply explicit --ticks.</p>'}</body></html>`;
}

async function main() {
	const { values } = parseArgs({ options: {
		programs: { type: 'string' }, moves: { type: 'string' }, ticks: { type: 'string' }, failures: { type: 'string' }, angles: { type: 'string' },
		size: { type: 'string', default: '1920x1080' }, out: { type: 'string' }, url: { type: 'string' },
		software: { type: 'boolean' }, help: { type: 'boolean', short: 'h' }
	} });
	if (values.help) { console.log(usage); return; }
	const custom = await loadPrograms(values.programs);
	const programs = custom ?? matPrograms();
	const available = custom ? custom.map(([id, armed, inputs]) => ({ id, name: `${id} · ${armed ? 'Sword & shield' : 'Unarmed'}`, duration: inputs.length, armed })) : techniques;
	const byId = new Map(available.map(program => [program.id, program]));
	const explicit = requestedTicks(byId, values.ticks);
	const failures = await failureList(byId, values.failures);
	for (const failure of failures) {
		if (!explicit.has(failure.drill)) explicit.set(failure.drill, new Set());
		explicit.get(failure.drill).add(failure.tick);
	}
	const exact = Boolean(values.ticks || values.failures);
	const selectedIds = values.moves?.split(',') ?? (exact ? [...explicit.keys()] : available.map(m => m.id));
	for (const id of selectedIds) if (!byId.has(id)) throw new Error(`Unknown program ${id}`);
	const selected = [...new Set(selectedIds)].map(id => byId.get(id)).filter(move => !exact || explicit.has(move.id));
	const angles = (values.angles?.split(',') ?? [0, 1.05, Math.PI]).map(a => number(a, 'camera angle'));
	const [width, height] = values.size.split('x').map(n => number(n, 'canvas size'));
	if (!/^\d+x\d+$/.test(values.size) || width < 640 || height < 480 || width > 4096 || height > 4096) throw new Error('Expected canvas size from 640x480 to 4096x4096');
	const directory = values.out ? resolve(values.out) : await mkdtemp(join(tmpdir(), 'open-mat-review-'));
	// Refuse to mix old and new runs. Every image in a report belongs to the same renderer.
	if (values.out) {
		await mkdir(directory, { recursive: true });
		if ((await readdir(directory)).length) throw new Error(`Output directory is not empty: ${directory}`);
	}
	const metadata = { width, height, angles, reviewFailures: Boolean(values.failures), failures, samples: [] };
	if (custom) metadata.customPrograms = selected.map(({ id, armed, duration }) => ({ id, armed, duration }));
	const saveReport = async () => {
		await writeFile(join(directory, 'manifest.json'), JSON.stringify(metadata, null, 2));
		await writeFile(join(directory, 'index.html'), report(metadata, selected));
	};
	if (!selected.length) {
		await saveReport();
		console.log(`No selected failure ticks. Report: ${join(directory, 'index.html')}`);
		return;
	}
	const framesDir = join(directory, 'frames');
	await mkdir(framesDir);
	let server, browser;
	try {
		if (!values.url) {
			server = await createServer({ root, configFile: false, logLevel: 'warn', optimizeDeps: { noDiscovery: true, include: [] },
				server: { host: '127.0.0.1', port: 0, hmr: false, fs: { allow: [root, resolve(root, '../renderer/vesper/motion/sparring')] } } });
			await server.listen();
		}
		const url = values.url ?? new URL('mobpit/sparring/', server.resolvedUrls.local[0]).href;
		const software = values.software || process.env.MOBPIT_WEBGPU_SWIFTSHADER === '1';
		const args = webGpuArgs(software);
		if (!software && process.platform === 'darwin') args.push('--use-angle=metal');
		browser = await chromium.launch({ headless: true, channel: 'chromium', executablePath: process.env.MOBPIT_CHROMIUM, args });
		const page = await browser.newPage({ viewport: { width, height }, deviceScaleFactor: 1 });
		const errors = [];
		page.on('pageerror', error => errors.push(error.message));
		page.on('console', message => { if (/Invalid CommandBuffer|does not match the size of the other attachments/i.test(message.text())) errors.push(message.text()); });
		await page.route(url, route => route.fulfill({ contentType: 'text/html', body: '<!doctype html><html><body style="margin:0;overflow:hidden"><canvas style="display:block;width:100vw;height:100vh"></canvas></body></html>' }));
		await page.goto(url);
		await page.evaluate(async programs => {
			const { prepare } = await import('/scripts/mat-review-page.mjs');
			window.reviewMat = await prepare(document.querySelector('canvas'), programs);
		}, programs.filter(([id]) => selected.some(program => program.id === id)));
		for (const move of selected) {
			const ticks = exact ? [...explicit.get(move.id)].sort((a, b) => a - b) : automaticTicks(move, await page.evaluate(id => window.reviewMat.inspect(id, false), move.id));
			for (const tick of ticks) {
				for (const swap of [false, true]) for (const [view, angle] of angles.entries()) {
					const whole = Math.floor(tick);
					const capture = await page.evaluate(({ id, swap, whole, alpha, angle }) => window.reviewMat.capture(id, swap, whole, alpha, angle), { id: move.id, swap, whole, alpha: tick - whole, angle });
					if (errors.length) throw new Error(errors.join('\n'));
					// The custom ID alphabet excludes dots, separating IDs from fractional ticks
					// without collisions such as program a-1 at tick 2 and program a at tick 1.2.
					const prefix = custom ? `frames/${move.id}.${tick}.${Number(swap)}.${view}` : `frames/${move.id}-${ident(tick)}-${Number(swap)}-${view}`;
					const images = { clean: `${prefix}-mesh.jpg`, skeleton: `${prefix}-skeleton.jpg`, fighters: [`${prefix}-p1.jpg`, `${prefix}-p2.jpg`] };
					for (const [name, data] of [[images.clean, capture.clean], [images.skeleton, capture.skeleton], ...images.fighters.map((name, i) => [name, capture.crops[i]])]) {
						await writeFile(join(directory, name), Buffer.from(data, 'base64'));
					}
					metadata.samples.push({ drill: move.id, tick, swap, angle, images, failures: failures.filter(f => f.drill === move.id && f.tick === tick && f.swap === swap), status: capture.status, projection: capture.projection });
				}
			}
			console.log(`${move.name}: ${ticks.length} ticks × 2 casts × ${angles.length} angles`);
			await saveReport();
		}
		await page.evaluate(() => window.reviewMat.free());
	} finally {
		await browser?.close();
		await server?.close();
		// Keep partial frames available for debugging a failed run.
		await saveReport();
		console.log(`Report: ${join(directory, 'index.html')}`);
	}
}

main().catch(error => { console.error(error); process.exitCode = 1; });
