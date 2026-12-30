import { profileGpuPasses, type GpuFrameSample } from '@hops-ops/distributed/game';
import { filmName, tierNames, type QualityView } from './render-quality.ts';
import { captureView, type CaptureOptions } from './render-recording.ts';

export type InstrumentedView = QualityView & {
	setPassListener?(listener: (stage: string) => void): void;
	captureCamera(): Float64Array;
	render(ms: number): void;
	surfaceStats(): Float64Array;
	lodCounts(): Uint32Array;
	temporalStats?(): Uint32Array;
	visibilityStats?(): Uint32Array;
	localLightStats?(): Uint32Array;
};

export function passCosts(frames: GpuFrameSample[]) {
	const passes = new Map<string, { sum: number; draws: number; dispatches: number }>();
	let writes = 0, compile = 0;
	let ms = 0, draws = 0, indirect = 0, directTriangles = 0;
	let indirectTriangles = 0, complete = true;
	for (const frame of frames) {
		ms += frame.passMs ?? 0;
		writes += frame.uploadedBytes ?? 0;
		compile += frame.compileCallMs ?? 0;
		for (const pass of frame.passes) {
			const name = pass.name.replace(' / fullscreen effect', '');
			const row = passes.get(name) ?? { sum: 0, draws: 0, dispatches: 0 };
			row.sum += pass.coveredMs ?? pass.ms ?? 0;
			row.draws += pass.draws;
			row.dispatches += pass.dispatches;
			passes.set(name, row);
			draws += pass.draws;
			indirect += pass.indirect;
			directTriangles += pass.directTriangles;
			if (pass.indirect && pass.indirectTriangles === undefined) complete = false;
			indirectTriangles += pass.indirectTriangles ?? 0;
		}
	}
	const n = frames.length || 1;
	const measured = frames.length > 0 && frames.every(f => f.passMs !== undefined);
	return {
		bytesPerFrame: writes / n, creationMsPerFrame: compile / n,
		measured, samples: frames.length, ms: measured ? ms / n : undefined,
		draws: Math.round(draws / n), indirect: Math.round(indirect / n), directTriangles: Math.round(directTriangles / n),
		indirectTriangles: complete ? Math.round(indirectTriangles / n) : undefined,
		triangles: complete && frames.length ? Math.round((directTriangles + indirectTriangles) / n) : undefined,
		passes: [...passes].map(([name, p]) => ({
			name, ms: measured ? p.sum / n : undefined, draws: p.draws / n, dispatches: p.dispatches / n
		})).sort((a, b) => (b.ms ?? b.draws) - (a.ms ?? a.draws))
	};
}

export function saveFile(data: Blob, name: string) {
	const url = URL.createObjectURL(data);
	const link = document.createElement('a');
	link.href = url;
	link.download = name;
	link.click();
	setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export function inspectRenderer(view: InstrumentedView, canvas: HTMLCanvasElement, options: CaptureOptions,
	profile: boolean, record: boolean) {
	const gpu = profile ? profileGpuPasses(canvas) : undefined;
	if (gpu) view.setPassListener?.(gpu.stage);
	const recording = record && typeof view.captureCamera === 'function' ? captureView(view, options, canvas) : undefined;
	const panel = document.createElement('details');
	panel.className = 'render-inspector';
	panel.open = true;
	panel.innerHTML = `<summary>Render inspector<small hidden></small></summary><output aria-live="off"></output>
		<div></div><footer><button type="button">Export view</button></footer>`;
	const status = panel.querySelector('small')!;
	status.hidden = !recording;
	const save = panel.querySelector('button')!;
	save.hidden = !recording;
	save.disabled = true;
	save.onclick = () => {
		if (recording) saveFile(new Blob([JSON.stringify(recording.snapshot())], { type: 'application/json' }), 'mobpit.view.json');
	};
	document.body.append(panel);
	const costs = panel.querySelector('div')!;
	const report = panel.querySelector('output')!;
	function stats() {
		const sample = gpu?.snapshot();
		const [textures, textureUploads, geometryUploads, geometryBytes] = view.surfaceStats();
		return {
			...sample, costs: passCosts(sample?.frames ?? []),
			textures, textureUploads, geometryUploads, geometryBytes,
			lods: Array.from(view.lodCounts()), lights: view.localLightStats?.(), visibility: view.visibilityStats?.(),
			temporal: view.temporalStats?.(), film: view.filmStats?.(),
			capture: recording?.stats()
		};
	}
	function refresh() {
		if (recording) {
			const label = recording.stats().reason ? 'STOPPED' : '● REC';
			if (status.textContent !== label) status.textContent = label;
		}
		if (!panel.open) return;
		const { costs: c, capture, textures, lights, visibility, dropped, temporal, film, resources } = stats();
		const text = [];
		if (gpu) {
			text.push((c.ms === undefined ? 'GPU time unavailable' : c.ms.toFixed(2) + ' ms in passes') +
				' · ' + c.samples + ' samples · ' + dropped + ' dropped');
			text.push(c.draws + ' draws/frame · ' + c.indirect + ' indirect · ' + textures + ' textures');
			text.push(c.directTriangles.toLocaleString() + ' direct triangles' +
				(c.indirect ? ' · ' + (c.indirectTriangles?.toLocaleString() ?? 'Unknown') + ' indirect' : ''));
			if (resources) {
				const { bufferBytes, textureBytes, peakBytes, pipelines, slowCalls, longestCallMs } = resources;
				text.push('Est. ' + ((bufferBytes + textureBytes) / 1048576).toFixed(1) + ' MiB tracked · ' +
					(peakBytes / 1048576).toFixed(1) + ' peak');
				text.push((c.bytesPerFrame / 1024).toFixed(0) + ' KiB written/frame · ' + pipelines + ' pipelines');
				text.push(slowCalls + ' creation calls >2 ms · ' + longestCallMs.toFixed(1) + ' ms max');
			}
			if (film?.length) {
				if (film[14]) text.push('Light transport unavailable · using basic film');
				text.push('Geometry · lights · shadows · film\n' + [...Array.from(film.slice(0, 3), v => tierNames[v]), filmName(film)].join(' · '));
				if (film[7]) text.push(film[7] + ' stages · ' + film[5] + '/' + film[4] + ' scratch targets · ' +
					(film[6] / 1048576).toFixed(1) + ' MiB');
				if (film[15] || film[16]) text.push(film[15] + ' blocked probe paths · ' + film[16] + ' traced');
				if (film[11]) text.push(film[9] + ' lit probes · ' + film[10] + ' rebuilt · ' + film[11] + ' updates');
			}
			if (temporal?.[0]) text.push(temporal[8] + ' matched poses · ' + temporal[6] + ' history resets');
			if (lights?.length) text.push(lights[1] + ' lights · ' + lights[3] + ' clusters · ' + lights[5] + ' overflows');
			if (visibility?.length) text.push(visibility[2] + ' visible meshlets · ' + visibility[4] + ' resident pages');
			if (visibility?.[10]) text.push(visibility[11] + '/' + visibility[10] + ' trees · ' + visibility[12] + ' occluded');
			if (visibility?.[14]) text.push(visibility[14] + ' rooms waiting');
			costs.replaceChildren(...c.passes.slice(0, 10).map(p => {
				const row = document.createElement('div');
				const value = document.createElement('span');
				value.textContent = p.ms === undefined ? (p.draws + p.dispatches).toFixed(0) + ' calls' : p.ms.toFixed(2) + ' ms';
				row.append(p.name, value);
				row.style.setProperty('--portion', (100 * (p.ms ?? 0) / (c.ms || 1)).toFixed(2) + '%');
				return row;
			}));
		}
		if (capture) {
			text.push((capture.reason ?? 'Recording') + ' · ' + capture.frames + ' frames · ' + (capture.bytes / 1048576).toFixed(1) + ' MiB');
			save.disabled = !capture.frames;
		}
		report.textContent = text.join('\n');
	}
	panel.ontoggle = () => {
		panel.scrollTop = 0;
		refresh();
	};
	const timer = window.setInterval(refresh, 750);
	return {
		gpu, recording, stats,
		dispose() {
			clearInterval(timer);
			panel.ontoggle = null;
			panel.remove();
			recording?.stop();
			gpu?.dispose();
		}
	};
}
