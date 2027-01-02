/** Standalone HTML companion for the native full-body joint audit. */
import { existsSync } from 'node:fs';
import { readFile, writeFile } from 'node:fs/promises';
import { basename, dirname, relative, resolve, sep } from 'node:path';
import { matPrograms, validProgramId, safeJsonBasename } from './mat-programs.mjs';
import { fileURLToPath } from 'node:url';

const escape = value => String(value).replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]);
const ratio = n => Number(n).toFixed(3);
const angle = n => Number(n).toFixed(2);
const percent = n => `${(Number(n) * 100).toFixed(2)}%`;
const integer = n => Number(n).toLocaleString('en-US');
const affectedFractions = new Set(['section loss', 'volume loss', 'collapse', 'stretch', 'inversion']);
const angularIssues = new Set(['angular step', 'helper mismatch', 'local rotation', 'swing', 'axial', 'hinge roll', 'reverse bend', 'lateral bend', 'flexion', 'distal tilt', 'distal roll']);

export function metricLabel(name) {
	return name.replace(/ \(m\)$/, ' (mm)');
}

export function metricValue(name, value) {
	if (!Number.isFinite(value)) return '—';
	return name.endsWith(' (m)') ? `${(value * 1000).toFixed(2)} mm` : `${angle(value)}°`;
}

export function findingValue({ reason, severity }) {
	if (!Number.isFinite(severity)) return '—';
	if (reason.endsWith(' (m/s)')) return `${angle(severity)} m/s`;
	if (reason.endsWith(' (m)') || angularIssues.has(reason)) return metricValue(reason, severity);
	return affectedFractions.has(reason) ? percent(severity) : ratio(severity);
}
const columns = [
	['max_step', 'Step °', angle, 'Largest angular change within one 60 Hz frame'],
	['max_angle', 'Angle °', angle, 'Largest local rotation from the identity'],
	['max_speed', 'Speed m/s', angle, 'Fastest world-space joint pivot motion between successive Open Mat samples'],
	['min_section', 'Section ↓', ratio, 'Smallest cross-section ratio'],
	['min_volume', 'Volume ↓', ratio, 'Smallest local volume ratio'],
	['min_area', 'Area ↓', ratio, 'Smallest triangle area ratio'],
	['max_stretch', 'Edge ↑', ratio, 'Largest edge stretch ratio'],
	['collapsed', 'Collapse %', percent, 'Largest collapsed fraction'],
	['stretched', 'Stretch %', percent, 'Largest stretched fraction'],
	['inverted', 'Invert %', percent, 'Largest inverted fraction'],
	['samples', 'Samples', integer, 'Supported mesh samples'],
	['rings', 'Rings', integer, 'Supported cross-section rings'],
	['frames', 'Poses', integer, 'Pose evaluations']
];

function metricList(title, entries) {
	return entries.length ? `<h3>${title}</h3><dl>${entries.map(([name, value]) => `<div><dt>${escape(metricLabel(name))}</dt><dd>${metricValue(name, value)}</dd></div>`).join('')}</dl>` : '';
}

const extremeMetrics = [
	['min_section', 'Min section', 'ratio'], ['min_volume', 'Min volume', 'ratio'],
	['min_area', 'Min triangle area', 'ratio'], ['max_stretch', 'Max edge stretch', 'ratio'],
	['collapsed', 'Max collapsed area', 'fraction'], ['stretched', 'Max stretched area', 'fraction'],
	['inverted', 'Max inverted area', 'fraction'], ['max_step', 'Max angular step', 'degrees'],
	['max_angle', 'Max local rotation', 'degrees'], ['max_speed', 'Max pivot speed', 'speed']
];

// Tiny rest triangles can be far smaller than 1 mm². Preserve their scale
// and report the posed size by multiplying the measured ratio by rest size.
function physical(value, unit) {
	if (!Number.isFinite(value)) return '—';
	const scaled = value * (unit === 'mm²' ? 1e6 : 1000);
	return `${scaled !== 0 && Math.abs(scaled) < 0.01 ? scaled.toPrecision(4) : scaled.toFixed(3)} ${unit}`;
}

function extremes(values, playable, programs, programFile) {
	return extremeMetrics.flatMap(([key, label, kind]) => {
		const at = values.worst?.[key];
		if (!at || !Number.isFinite(at.value) || !Number.isFinite(at.tick)) return [];
		const measure = kind === 'speed' ? `${angle(at.value)} m/s` : kind === 'degrees' ? `${angle(at.value)}°` : kind === 'fraction' ? percent(at.value) : `${at.value.toPrecision(5)}×`;
		const unit = key === 'min_area' ? 'mm²' : key === 'max_stretch' ? 'mm' : null;
		return [{ label, measure, rest: unit ? physical(at.rest, unit) : '—', posed: unit && Number.isFinite(at.rest) ? physical(at.rest * at.value, unit) : '—',
			drill: at.drill, tick: at.tick, player: at.player, swap: at.swap,
			command: playable && validProgramId(at.drill) && Object.hasOwn(programs, at.drill) && at.tick >= 0 && at.tick <= programs[at.drill]
				? `node scripts/judge-mat.mjs${programFile ? ` --programs ${programFile}` : ''} --ticks ${at.drill}:${at.tick}` : '' }];
	});
}

function jointTable(rig, findings, index, label, programs, programFile) {
	if (Object.keys(rig.joints).length !== 88) throw new Error(`${rig.rig} ${label} audit must contain 88 joints`);
	const flags = new Set(findings.filter(f => (f.player ^ Number(f.swap)) === index).map(f => f.joint));
	const weighted = Object.values(rig.joints).filter(j => j.samples > 0).length;
	const ringed = Object.values(rig.joints).filter(j => j.rings > 0).length;
	const rings = Object.values(rig.joints).reduce((n, j) => n + (j.rings ?? 0), 0);
	const rows = Object.entries(rig.joints).map(([joint, values]) => {
		const data = extremes(values, label === 'Open Mat', programs, programFile);
		const supported = values.samples > 0 ? 'weighted' : 'terminal';
		const inspect = data.length ? `<button type="button" class="extreme-button" data-rig="${escape(rig.rig)}" data-joint="${escape(joint)}" data-label="${escape(label)}" data-extremes="${escape(JSON.stringify(data))}" aria-label="Inspect extremes for ${escape(joint)}">Inspect</button>` : '';
		return `<tr data-joint="${escape(joint)}" data-support="${supported}"${flags.has(joint) ? ' class="finding"' : ''}>
<th scope="row" data-value="${escape(joint)}">${escape(joint)}${supported === 'terminal' ? '<small class="terminal">Terminal</small>' : ''}${inspect}</th>${columns.map(([key, , format]) => {
			const value = values[key];
			return `<td data-value="${value == null ? '' : escape(value)}">${value == null ? '—' : format(value)}</td>`;
		}).join('')}</tr>`;
	}).join('');
	const controls = Object.entries(rig.metrics ?? {});
	return `<section><h2>${escape(rig.rig)} <small>${escape(label)} · ${integer(rig.poses)} poses · 88 joints</small></h2><p class="rig-coverage">${weighted} weighted · ${88 - weighted} terminal · ${ringed} joints with ${integer(rings)} available cross-section rings</p>
<div class="scroll"><table class="joints"><thead><tr><th><button>Joint</button></th>${columns.map(([, title, , help]) => `<th><button title="${escape(help)}">${escape(title)}</button></th>`).join('')}</tr></thead><tbody>${rows}</tbody></table></div>
${controls.length ? `<details><summary>Anatomical control and distance maxima</summary>${metricList('Distance proxies', controls.filter(([name]) => name.endsWith(' (m)')))}${metricList('Joint rotations', controls.filter(([name]) => !name.endsWith(' (m)')))}</details>` : ''}</section>`;
}

function findingTable(list, title, names) {
	return `<details${title === 'Open Mat' ? ' open' : ''}><summary>${escape(title)} · ${integer(list.length)} findings</summary>${list.length ? `<div class="scroll"><table><thead><tr>${['Drill / clip', 'Tick', 'Rig', 'Joint', 'Reason', 'Observed value', 'Count'].map(name => `<th>${name}</th>`).join('')}</tr></thead><tbody>${list.map(f => `<tr><td>${escape(f.drill)}</td><td>${Number(f.tick.toFixed(3))}</td><td>${escape(names[f.player ^ Number(f.swap)] ?? 'Unknown')}${title === 'Open Mat' ? ` · P${f.player + 1}` : ''}</td><td>${escape(f.joint)}</td><td>${escape(metricLabel(f.reason))}</td><td>${findingValue(f)}</td><td>${integer(f.count)}</td></tr>`).join('')}</tbody></table></div>` : '<p>No findings reported.</p>'}</details>`;
}

export async function writeAuditSummary(path, destination = path.endsWith('.json') ? path.slice(0, -5) + '.html' : path + '.html') {
	const report = JSON.parse(await readFile(path, 'utf8'));
	if (report.players?.length !== 2 || report.sources?.length !== 2 || !Array.isArray(report.failures)) throw new Error('Invalid native audit report');
	// Older native reports may omit the custom-input marker. Only offer
	// built-in pose links for programs with known IDs and current durations.
	const builtIn = new Map(matPrograms().map(([id, , inputs]) => [id, inputs.length]));
	const custom = Object.hasOwn(report, 'customProgramFile') || Object.entries(report.programs).some(([id, duration]) => builtIn.get(id) !== duration);
	const programFile = custom ? (safeJsonBasename(report.customProgramFile) ? report.customProgramFile : 'programs.json') : '';
	const reportFile = safeJsonBasename(basename(path)) ? basename(path) : 'report.json';
	const sameDirectory = dirname(resolve(destination)) === dirname(resolve(path));
	const inputLink = programFile && sameDirectory && existsSync(resolve(dirname(path), programFile));
	const hasViewer = !custom && existsSync(resolve(dirname(destination), 'Open-Mat.html'));
	const names = report.players.map(r => r.rig);
	const poseCount = report.players.reduce((n, r) => n + r.poses, 0);
	const sourceCount = report.sources.reduce((n, r) => n + r.poses, 0);
	const jsonLink = relative(dirname(resolve(destination)), resolve(path)).split(sep).map(encodeURIComponent).join('/');
	const html = `<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Open Mat · Joint audit</title><style>
:root{color-scheme:dark;background:#0c1416;color:#dfe9e5;font:14px/1.45 system-ui,sans-serif}body{margin:0 auto;max-width:1600px;padding:24px}h1,h2,p{margin:0}h1{font-size:34px;letter-spacing:-.04em}h2{margin:30px 0 8px;color:#b6edc4;font-size:21px;text-transform:capitalize}h2 small{font-size:13px;color:#97aba5;font-weight:400;text-transform:none}p{color:#a8bbb4;margin:12px 0}.stats{font-size:16px;font-weight:650;color:#b6edc4}.stats strong{color:${report.failures.length ? '#ffc3ab' : '#b6edc4'}}a{color:#b6edc4}label{display:flex;gap:12px;align-items:center;margin:24px 0 8px}input{background:#172629;color:#e4eee9;border:1px solid #4b645c;border-radius:6px;padding:9px;min-width:180px;font:inherit}details{margin-top:8px;border:1px solid #364644;padding:10px;border-radius:6px}summary{cursor:pointer;color:#b6edc4;font-weight:600}.scroll{max-height:650px;overflow:auto;border:1px solid #30403f;border-radius:5px;margin-top:8px}table{width:100%;border-collapse:collapse;font-variant-numeric:tabular-nums;white-space:nowrap}th,td{padding:7px 9px;border-bottom:1px solid #273637;text-align:right}thead{position:sticky;top:0;background:#213133;z-index:1}table th:first-child,table td:first-child{text-align:left}table tbody th{font-weight:500}tbody tr:nth-child(even){background:#142022}tbody tr.finding{background:#50332e;color:#ffd2bb}thead button{font:inherit;color:inherit;background:none;border:0;padding:0;cursor:pointer;white-space:nowrap}h3{font-size:14px;color:#d6e3dd;margin:16px 0 6px}dl{display:grid;grid-template-columns:repeat(auto-fit,minmax(275px,1fr));gap:7px;margin:0 0 12px}dl div{display:flex;justify-content:space-between;align-items:start;gap:12px;padding:5px 9px;background:#162123;border-radius:4px}dd{margin:0;color:#b6edc4;white-space:nowrap;font-variant-numeric:tabular-nums}code{overflow-wrap:anywhere}.filters{display:flex;align-items:center;flex-wrap:wrap;gap:16px}.filters label{margin:20px 0 4px}.filters select{font:inherit;background:#172629;color:#e4eee9;border:1px solid #4b645c;border-radius:5px;padding:9px}.rig-coverage{font:12px/1.4 ui-monospace,monospace;color:#b6c9c2;margin:4px 0}.extreme-button,.command-button,#copy-command{border:1px solid #48615a;background:#1d2d2c;color:#b6edc4;border-radius:4px;padding:3px 7px;font:600 11px system-ui;cursor:pointer}.extreme-button{margin-left:7px}.terminal{color:#a8bbb4;font-size:11px;margin-left:6px}.extreme-button:hover,.command-button:hover,#copy-command:hover{background:#29433b}.command-button[aria-pressed=true]{background:#b6edc4;color:#11221a}.extreme-dialog{box-sizing:border-box;color:inherit;background:#142023;width:min(1120px,calc(100% - 28px));max-height:90dvh;border:1px solid #4b645c;border-radius:9px;padding:20px}.extreme-dialog::backdrop{background:#050a0bd9}.extreme-dialog h2{margin:0 0 8px;text-transform:none}.extreme-dialog header{display:flex;justify-content:space-between;align-items:start;gap:10px}.extreme-dialog header button{background:none;border:0;color:inherit;font:inherit;cursor:pointer;padding:5px}.extreme-dialog .scroll{max-height:48dvh}.extreme-dialog td:nth-child(5){text-align:left}.extreme-dialog .command-line{display:flex;gap:8px;align-items:center;margin-top:8px}.extreme-dialog input{box-sizing:border-box;width:100%;min-width:0;font:12px ui-monospace,monospace}.extreme-dialog small{color:#9bb5af}.extreme-dialog p{margin:6px 0 12px}@media(max-width:600px){
.extreme-dialog{padding:12px;width:calc(100% - 16px)}.extreme-dialog h2{min-width:0;overflow-wrap:anywhere}.extreme-dialog header form{flex:none}.extreme-dialog .command-line{flex-direction:column;align-items:stretch}
.extreme-dialog table,.extreme-dialog tbody{display:block;white-space:normal}.extreme-dialog thead{position:absolute;clip-path:inset(50%);width:1px;height:1px;overflow:hidden}
.extreme-dialog tbody tr{display:grid;grid-template-columns:minmax(0,1fr) minmax(0,1fr);gap:7px 12px;padding:10px;border-bottom:1px solid #364644}
.extreme-dialog td{display:flex;flex-direction:column;gap:1px;padding:0;border:0;text-align:left;min-width:0;overflow-wrap:anywhere}.extreme-dialog td:nth-child(1),.extreme-dialog td:nth-child(2){font-weight:650}.extreme-dialog td:nth-child(2){text-align:right;color:#b6edc4}
.extreme-dialog td:nth-child(n+3):not(:last-child)::before{content:attr(data-label);font-size:11px;font-weight:600;color:#9bb5af}
.extreme-dialog td:nth-child(3),.extreme-dialog td:nth-child(4){order:2}.extreme-dialog td:nth-child(5),.extreme-dialog td:nth-child(6){order:1}.extreme-dialog td:nth-child(7){order:1;grid-column:1/-1}
.extreme-dialog td:last-child{order:3;display:flex;flex-direction:row;grid-column:1/-1;align-items:center;gap:10px;justify-content:flex-end}.extreme-dialog td:last-child a,.extreme-dialog td:last-child button{font-size:13px;padding:6px 9px;border-radius:4px}.extreme-dialog td:last-child a{background:#29433b;font-weight:650}
}
</style><body><header><h1>Open Mat · Full-body joint audit</h1><p class="stats">${integer(Object.keys(report.programs).length)} ${custom ? 'custom input programs' : 'drills'} · ${integer(poseCount)} Open Mat poses · ${integer(sourceCount)} conditioned source poses · ${report.sampleRate} Hz · <strong>${integer(report.failures.length)} Open Mat findings</strong></p>
<p>All 88 transforms per rig are measured for angular motion. There are 78 joint neighborhoods with weighted skin samples and 10 terminal fingertip transforms without weighted skin neighborhoods. A dash means a mesh measurement is unavailable. Lower section, volume and area ratios indicate contraction from the rest pose. Maximum edge stretch and affected fractions report the worst measured sample. The skin evaluator uses the neutral Vesper skin. Clothing, hair and facial morph deformation lie outside its coverage.</p>
<details><summary>Quality thresholds and distance proxies</summary>
<p>Minimum section ratio 0.35 and volume ratio 0.25. Collapse and stretch findings require more than 8% of weighted area affected, and inversion more than 12%. A collapsed triangle has area ratio below 0.12 and a stretched edge exceeds 2.5× rest length. At each sample the evaluator checks for a change above 40° over the preceding 1/60 second, including intermediate poses. The evaluator recovers elbow and knee roll from the final skeleton after twist distribution. Open Mat also checks the speed of each joint pivot in world space between successive samples. The 20 m/s threshold flags sudden jumps in playback. Source clips omit this measure because they lack shared placement on the mat. Fingers, eyes and twist helpers are checked on the final skeleton.</p>
<p>The evaluator flags penetration beyond 10 mm between inner limb or trunk capsules, or between those limb capsules and a blade or shield. Separate joint and body core tests allow 12 mm and the blade-to-core test allows 35 mm. The blade against either shield, opposing shield panels and soles against the floor use a 1 mm tolerance. Standing and stepping actions require at least one shoe within 12 mm of the floor. A stationary guard requires both shoes within that distance. For standing balance, the estimated body center may depart from the line between the shoes by 120 mm scaled to rig stature. These shapes approximate body and equipment surfaces. Skin or cloth can still intersect, and intentional contacts need visual review.</p>
</details>
<p>Open Mat findings describe the playable action programs. Conditioned source clips evaluate corrected source poses separately. Unprocessed GLB findings describe the authored input clips before conditioning and provide a comparison of input quality. Each finding identifies the worst reported sample for that defect. Use <code>node scripts/judge-mat.mjs${custom ? ` --programs ${escape(programFile)}` : ''} --failures ${custom ? escape(reportFile) : 'report.json'}</code> to review the corresponding playable poses. ${!custom || sameDirectory ? `<a href="${escape(jsonLink)}">Native report JSON</a>` : ''}</p>
${custom ? `<p>This report uses custom input programs. Save the exact input JSON as <code>${escape(programFile)}</code>${inputLink ? ` (<a href="${encodeURIComponent(programFile)}" download>Input programs JSON</a>)` : ''} and the native report as <code>${escape(reportFile)}</code> in <code>examples/game/client</code>, or replace those filenames with their locations when running the command. The built-in Open Mat viewer does not load custom inputs.</p>` : ''}</header>
${findingTable(report.failures, 'Open Mat', names)}${findingTable(report.sourceFindings ?? [], 'Conditioned source clips', names)}${findingTable(report.unprocessedGlb ?? [], 'Unprocessed GLB clips', names)}
<div class="filters"><label>Find joint <input id="joint-filter" type="search" placeholder="e.g. right_elbow" aria-label="Filter joint names"></label><label>Neighborhood <select id="support-filter"><option value="">All joints</option><option value="weighted">Weighted</option><option value="terminal">Terminal</option></select></label></div>
<p>Click a column to sort. Highlighted rows have reported findings. Angle magnitudes and individual triangle or edge extremes are descriptive. Select Inspect beside a joint to see the exact extreme samples, measured rest geometry where available, and the corresponding playable tick. Grouped findings above use the evaluator thresholds.</p>
${report.players.map((rig, i) => jointTable(rig, report.failures, i, 'Open Mat', report.programs, programFile)).join('')}
<details><summary>Conditioned source clip metrics · ${integer(sourceCount)} poses across both rigs</summary>${report.sources.map((rig, i) => jointTable(rig, report.sourceFindings ?? [], i, 'Source clips', report.programs)).join('')}</details>
<dialog id="joint-extremes" class="extreme-dialog" aria-labelledby="extreme-heading"><header><h2 id="extreme-heading"></h2><form method="dialog"><button aria-label="Close extreme details">Close ×</button></form></header>
<p id="extreme-summary"></p><div class="scroll"><table><thead><tr><th>Metric</th><th>Extreme</th><th>Rest geometry</th><th>Posed geometry</th><th>Drill / clip</th><th>Controller tick</th><th>Cast / player</th><th>Replay</th></tr></thead><tbody id="extreme-rows"></tbody></table></div>
<div id="replay-box" hidden><p>Run from examples/game/client.${custom ? ` Use the exact input file saved as ${escape(programFile)}, or replace that filename with its location.` : ''} The command captures both casts. Select the named cast and player in the generated visual report.</p><div class="command-line"><input id="replay-command" readonly aria-label="Command for selected extreme"><button type="button" id="copy-command">Copy command</button></div><small id="replay-note" aria-live="polite"></small></div>
<p id="source-note" hidden>Source-clip extrema use the source's sampled controller-time coordinate. Open Mat replay commands apply to the playable programs only.</p></dialog>
<script>
const hasViewer = ${hasViewer};
const dialog = document.getElementById('joint-extremes');
const replayBox = document.getElementById('replay-box'), command = document.getElementById('replay-command'), replayNote = document.getElementById('replay-note');
function showExtreme(button){
 const samples=JSON.parse(button.dataset.extremes),rig=button.dataset.rig;
 document.getElementById('extreme-heading').textContent=rig+' · '+button.dataset.joint;
 document.getElementById('extreme-summary').textContent=button.dataset.label+' · Each row identifies that metric’s minimum or maximum. Rest and posed geometry are provided for the recorded triangle or edge when available.';
 const body=document.getElementById('extreme-rows');body.replaceChildren();replayBox.hidden=true;
 const replayButtons=[];
 for(const sample of samples){
  const row=document.createElement('tr');
  const cast=(button.dataset.label==='Open Mat'?(sample.swap?'Swapped (Lyra P1)':'Original (Kael P1)'):(sample.swap?'Swapped':'Original'))+' · P'+(sample.player+1);
  for(const [name,text] of [['Metric',sample.label],['Extreme',sample.measure],['Rest geometry',sample.rest],['Posed geometry',sample.posed],['Drill / clip',sample.drill],['Controller tick',sample.tick],['Cast / player',cast]]){const td=document.createElement('td');td.dataset.label=name;td.textContent=text;row.append(td);}
  const cell=document.createElement('td');
  if(sample.command){
   if(hasViewer){
    const link=document.createElement('a');
    const target=new URL('Open-Mat.html',location.href);
    target.search=new URLSearchParams({move:sample.drill,tick:sample.tick,swap:Number(sample.swap),player:sample.player+1,joint:button.dataset.joint});
    link.href=target.href;link.target='joint-viewer';link.textContent='View pose';
    cell.append(link,' · ');
   }
   const select=document.createElement('button');select.type='button';select.className='command-button';select.textContent='Command';select.setAttribute('aria-pressed','false');
   select.onclick=()=>{for(const el of replayButtons)el.setAttribute('aria-pressed',String(el===select));command.value=sample.command;replayNote.textContent=sample.drill+' @ '+sample.tick+' · '+cast;replayBox.hidden=false;};
   replayButtons.push(select);cell.append(select);
  }else cell.textContent='—';row.append(cell);body.append(row);
 }
 document.getElementById('source-note').hidden=replayButtons.length>0;
 dialog.showModal();if(replayButtons.length)replayButtons[0].click();
}
for(const button of document.querySelectorAll('.extreme-button'))button.onclick=()=>showExtreme(button);
document.getElementById('copy-command').onclick=async()=>{command.focus();command.select();try{await navigator.clipboard.writeText(command.value);replayNote.textContent='Command copied.';}catch{replayNote.textContent='Command selected. Press Ctrl+C or Command+C to copy.';}};
const tables = Array.from(document.querySelectorAll('.joints'));
const jointFilter=document.getElementById('joint-filter'),supportFilter=document.getElementById('support-filter');
function filterJoints(){
 const query=jointFilter.value.trim().toLowerCase().replaceAll(' ', '_'),support=supportFilter.value;
 for(const table of tables)for(const row of table.tBodies[0].rows)row.hidden=!row.dataset.joint.toLowerCase().includes(query)||(support!==''&&row.dataset.support!==support);
}
// A rendered pose can link to the corresponding rig and pivot. Only
// accept names present in this report. The hash never becomes a selector.
function openJoint(){
 const [rig,joint]=location.hash.slice(1).split('/');
 const button=Array.from(document.querySelectorAll('.extreme-button')).find(b=>
  b.dataset.label==='Open Mat'&&b.dataset.joint===joint&&b.dataset.rig===rig);
 if(!button)return;
 jointFilter.value=joint;supportFilter.value='';filterJoints();
 button.focus();showExtreme(button);
}
window.addEventListener('hashchange',openJoint);openJoint();
jointFilter.addEventListener('input',filterJoints);supportFilter.addEventListener('change',filterJoints);
for (const table of tables) for (const [index, button] of Array.from(table.querySelectorAll('thead button')).entries()) {
 button.addEventListener('click', () => {
  const previous = button.parentElement.getAttribute('aria-sort');
  const descending = previous === 'ascending' || (previous === null && index !== 0);
  for (const th of table.tHead.rows[0].cells) th.removeAttribute('aria-sort');
  button.parentElement.setAttribute('aria-sort', descending ? 'descending' : 'ascending');
  const rows = Array.from(table.tBodies[0].rows);
  rows.sort((a,b) => {
   const x = a.cells[index].dataset.value, y = b.cells[index].dataset.value;
   if (!x || !y) return x ? -1 : y ? 1 : 0;
   return (descending ? -1 : 1) * (index === 0 ? x.localeCompare(y) : Number(x) - Number(y));
  });
  table.tBodies[0].append(...rows);
 });
}
</script></body></html>`;
	await writeFile(destination, html);
	return destination;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
	if (!process.argv[2]) throw new Error('Usage: node scripts/mat-audit-summary.mjs report.json [report.html]');
	console.log(await writeAuditSummary(resolve(process.argv[2]), process.argv[3]));
}
