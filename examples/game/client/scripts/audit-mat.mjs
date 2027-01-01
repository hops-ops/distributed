#!/usr/bin/env node
/** Replay the actual Open Mat input programs in the native renderer audit. */
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import { mkdir, mkdtemp, readFile, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { arenaPrograms } from './arena-programs.mjs';
import { matPrograms, loadPrograms } from './mat-programs.mjs';
export { matPrograms } from './mat-programs.mjs';
import { writeAuditSummary, metricLabel, metricValue, findingValue } from './mat-audit-summary.mjs';

async function audit(out, run = spawnSync, print = console.log, custom) {
	const directory = await mkdtemp(join(tmpdir(), 'open-mat-audit-'));
	const programsPath = join(directory, 'programs.json');
	// Give Cargo a unique destination. A successful process with no matching
	// test cannot accidentally reuse a report from a previous audit.
	const freshPath = join(directory, 'report.json');
	const reportPath = out ? resolve(out) : freshPath;
	const programs = custom ?? matPrograms();
	const input = JSON.stringify(programs);
	await writeFile(programsPath, input);
	print(`${programs.length} ${custom ? 'custom input' : 'drill'} programs: ${programsPath}`);
	const result = run('cargo', ['test', '--locked', '--release', '--lib', 'sparring::quality::audit_every_program', '--', '--ignored', '--nocapture'], {
		cwd: fileURLToPath(new URL('../../renderer/', import.meta.url)), stdio: 'inherit',
		env: { ...process.env, MOBPIT_PROGRAMS: programsPath, MOBPIT_REPORT: freshPath }
	});
	if (result.error) throw result.error;
	if (result.signal) throw new Error(`Cargo interrupted by ${result.signal}`);
	const fresh = await readFile(freshPath).catch(error => {
		if (error.code === 'ENOENT') throw new Error(`Native audit did not write a new report (Cargo exit ${result.status}). Check that the filtered test ran.`);
		throw error;
	});
	// Native audit writes JSON before asserting its findings. Publish the
	// report and HTML even when the test intentionally exits unsuccessfully.
	if (custom) {
		// Publish the actual input next to the report for portable replay. A
		// content-based name avoids replacing another audit's program file.
		const alias = reportPath === freshPath ? 'programs.json' : `programs-${createHash('sha256').update(input).digest('hex').slice(0, 16)}.json`;
		const sidecar = join(dirname(reportPath), alias);
		if (sidecar === reportPath) throw new Error('Report filename conflicts with the portable input program filename');
		await mkdir(dirname(reportPath), { recursive: true });
		await writeFile(sidecar, input, { flag: 'wx' }).catch(async error => {
			if (error.code !== 'EEXIST' || await readFile(sidecar, 'utf8') !== input) throw error;
		});
		const report = JSON.parse(fresh);
		report.customProgramFile = alias;
		await writeFile(reportPath, JSON.stringify(report, null, 2));
	} else if (reportPath !== freshPath) {
		await mkdir(dirname(reportPath), { recursive: true });
		await writeFile(reportPath, fresh);
	}
	print(`Native audit report: ${reportPath}\nHTML joint summary: ${await writeAuditSummary(reportPath)}`);
	return result.status ?? 1;
}

/** Small reporting regression checks that never invoke Cargo or a renderer. */
async function selfTest() {
	assert.equal(metricLabel('sole depth (m)'), 'sole depth (mm)');
	assert.equal(metricValue('sole depth (m)', 0.00125), '1.25 mm');
	assert.equal(metricValue('left_elbow flexion', 45), '45.00°');
	assert.equal(findingValue({ reason: 'opponent penetration (m)', severity: 0.0325 }), '32.50 mm');
	assert.equal(findingValue({ reason: 'pivot speed (m/s)', severity: 23.5 }), '23.50 m/s');
	assert.equal(findingValue({ reason: 'stretch', severity: 0.083 }), '8.30%');
	assert.equal(findingValue({ reason: 'angular step', severity: 42 }), '42.00°');
	assert.equal(findingValue({ reason: 'helper mismatch', severity: 12.25 }), '12.25°');
	const out = join(await mkdtemp(join(tmpdir(), 'open-mat-report-check-')), 'report.json');
	const silent = () => {};
	await writeFile(join(dirname(out), 'Open-Mat.html'), 'viewer fixture');
	await writeFile(out, 'previous report');
	await assert.rejects(audit(out, () => ({ status: 0 }), silent), /did not write a new report/);
	assert.equal(await readFile(out, 'utf8'), 'previous report');
	const fixture = {
		programs: { slash: matPrograms().find(([id]) => id === 'slash')[2].length }, sampleRate: 60,
		players: ['kael', 'lyra'].map(rig => ({ rig, poses: 1, metrics: { 'opponent penetration (m)': 0.0325 },
			joints: Object.fromEntries(Array.from({ length: 88 }, (_, i) => [`joint_${i}`, { frames: 1, samples: Number(i < 78), rings: 0 }])) })),
		failures: [{ drill: 'slash', tick: 1, player: 0, swap: false, joint: 'joint_0', reason: 'opponent penetration (m)', severity: 0.0325, count: 1 }]
	};
	fixture.players[0].joints.joint_0.worst = {
		min_area: { drill: 'slash', tick: 0.5, player: 1, swap: true, value: 0.0002, rest: 0.000012 },
		max_stretch: { drill: 'slash', tick: 1, player: 0, swap: false, value: 3, rest: 0.002 }
	};
	fixture.sources = fixture.players;
	const status = await audit(out, (_, __, options) => {
		writeFileSync(options.env.MOBPIT_REPORT, JSON.stringify(fixture));
		return { status: 101 };
	}, silent);
	assert.equal(status, 101);
	assert.deepEqual(JSON.parse(await readFile(out, 'utf8')), fixture);
	const html = await readFile(out.replace(/\.json$/, '.html'), 'utf8');
	assert.match(html, /32\.50 mm/);
	assert.doesNotMatch(html, /opponent penetration \(m\)/);
	assert.match(html, /2 conditioned source poses/);
	assert.match(html, /node scripts\/judge-mat\.mjs --ticks slash:0\.5/);
	assert.match(html, /12\.000 mm²/);
	assert.match(html, /0\.002400 mm²/);
	assert.match(html, /6\.000 mm/);
	assert.match(html, /const hasViewer = true;/);

	// Even a custom program named after a built-in drill, with the same
	// duration, must replay its own inputs and never link to the wrong pose.
	const custom = [['slash', false, Array.from({ length: fixture.programs.slash }, () => [1, 128])]];
	const customPath = join(dirname(out), 'private input $(ignored).json');
	await writeFile(customPath, JSON.stringify(custom));
	assert.deepEqual(await loadPrograms(customPath), custom);
	const customOut = join(dirname(out), 'custom-report.json');
	const customStatus = await audit(customOut, (_, __, options) => {
		assert.deepEqual(JSON.parse(readFileSync(options.env.MOBPIT_PROGRAMS, 'utf8')), custom);
		writeFileSync(options.env.MOBPIT_REPORT, JSON.stringify(fixture));
		return { status: 101 };
	}, silent, await loadPrograms(customPath));
	assert.equal(customStatus, 101);
	const customReport = JSON.parse(await readFile(customOut, 'utf8'));
	const alias = customReport.customProgramFile;
	assert.match(alias, /^programs-[a-f0-9]{16}\.json$/);
	assert.deepEqual(JSON.parse(await readFile(join(dirname(customOut), alias), 'utf8')), custom);
	const customHtml = await readFile(customOut.replace(/\.json$/, '.html'), 'utf8');
	assert.ok(customHtml.includes(`node scripts/judge-mat.mjs --programs ${alias} --ticks slash:0.5`));
	assert.ok(customHtml.includes(`--programs ${alias} --failures custom-report.json`));
	assert.match(customHtml, /const hasViewer = false;/);
	assert.match(customHtml, /Input programs JSON/);
	assert.doesNotMatch(customHtml, /private input|\$\(ignored\)/);
	assert.ok(!customHtml.includes(dirname(customPath)));

	// A raw custom native report without wrapper metadata may still be
	// summarized. Invalid aliases and IDs never appear in shell commands.
	const raw = structuredClone(fixture);
	const badId = 'bad;$(unsafe)';
	raw.programs = { bare2: 200, [badId]: 200 };
	raw.players[0].joints.joint_0.worst.min_area.drill = 'bare2';
	raw.players[0].joints.joint_0.worst.max_stretch.drill = badId;
	const rawPath = join(dirname(out), 'raw.json');
	await writeFile(rawPath, JSON.stringify(raw));
	let rawHtml = await readFile(await writeAuditSummary(rawPath), 'utf8');
	assert.match(rawHtml, /const hasViewer = false;/);
	assert.match(rawHtml, /--programs programs\.json --ticks bare2:0\.5/);
	assert.doesNotMatch(rawHtml, /--ticks bad;/);
	raw.customProgramFile = '/private/path/unsafe.json';
	await writeFile(rawPath, JSON.stringify(raw));
	rawHtml = await readFile(await writeAuditSummary(rawPath), 'utf8');
	assert.doesNotMatch(rawHtml, /\/private\/path/);
	assert.match(rawHtml, /--programs programs\.json --ticks bare2:0\.5/);

	const invalidPath = join(dirname(out), 'invalid.json');
	for (const invalid of [[], [['../secret', false, []]], [['id', false, []]], [['id', false, [[1, 2]]], ['ID', true, [[2, 1]]]], [['id', false, [[-1, 0]]]], [['id', false, [[0, 65536]]]], [['id', 1, [[1, 2]]]], [['id', false, [[1, 2, 3]]]]]) {
		await writeFile(invalidPath, JSON.stringify(invalid));
		await assert.rejects(loadPrograms(invalidPath));
	}
	for (const script of ['audit-mat.mjs', 'judge-mat.mjs']) {
		const result = spawnSync(process.execPath, [fileURLToPath(new URL(script, import.meta.url)), '--programs', invalidPath], { encoding: 'utf8' });
		assert.equal(result.status, 1);
		assert.match(result.stderr, /unsigned 16-bit masks/);
	}
	console.log('Reporting checks passed: metric units, new-report enforcement, audit failure preservation, custom input replay, and CLI validation.');
}

async function main() {
	const { values } = parseArgs({ options: { arena: { type: 'boolean' }, programs: { type: 'string' }, out: { type: 'string' }, 'self-test': { type: 'boolean' }, help: { type: 'boolean', short: 'h' } } });
	if (values.help) {
		console.log('Usage: node scripts/audit-mat.mjs [--arena | --programs input.json] [--out report.json] [--self-test]\n\nRuns the full-body native Open Mat audit. By default, audits the built-in drills. Use --arena for the in-game wrestling controls or --programs with [id, armed, [[p1Mask,p2Mask],...]] input programs; a portable replay file is saved beside the JSON and HTML summary. The generated JSON can be passed to scripts/judge-mat.mjs --failures. Use --self-test to check reporting without running Cargo.');
		return;
	}
	if (values['self-test']) await selfTest();
	else {
		if (values.programs && values.out && resolve(values.programs) === resolve(values.out)) throw new Error('The report and input program file must have different paths');
		if (values.arena && values.programs) throw new Error('Choose --arena or --programs');
		const custom = values.arena ? arenaPrograms() : await loadPrograms(values.programs);
		process.exitCode = await audit(values.out, spawnSync, console.log, custom);
	}
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
	await main().catch(error => { console.error(error); process.exitCode = 1; });
}
