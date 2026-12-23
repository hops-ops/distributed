import { conceptRoofs, exportConcept, generateConcept, refineConcept, type ConceptAsset, type ConceptMetadata, type FacadeChoices, type GeneratedConcept } from './concept.ts';
import { drawFacade } from './concept-preview.ts';

const confidenceThreshold = 0.6;
const range = (min: number, max: number) => Array.from({ length: max - min + 1 }, (_, i) => min + i);
type Reference = { result: GeneratedConcept; data: ConceptMetadata; name: string };

/** A draft reference and the active model have independent lifetimes. An
 * invalid import or cancelled worker can never displace a working model. */
export function conceptControls(panel: HTMLElement, finish: HTMLSelectElement, signal: AbortSignal, apply: (asset: ConceptAsset, hadActive: boolean) => void, restore: (reapply: boolean) => void) {
	const source = panel.querySelector<HTMLInputElement>('[name=concept]')!;
	const report = panel.querySelector<HTMLOutputElement>('.concept-report')!;
	const clear = panel.querySelector<HTMLButtonElement>('.concept-remove')!;
	const exportBuilding = panel.querySelector<HTMLButtonElement>('.concept-export')!;
	const cancel = panel.querySelector<HTMLButtonElement>('.concept-cancel')!;
	const editor = panel.querySelector<HTMLElement>('.concept-editor')!;
	const canvas = editor.querySelector<HTMLCanvasElement>('canvas')!;
	const fileName = editor.querySelector<HTMLElement>('.concept-filename')!;
	const confidence = editor.querySelector<HTMLElement>('.concept-confidence')!;
	const guides = editor.querySelector<HTMLInputElement>('[name=concept-guides]')!;
	const state = editor.querySelector<HTMLElement>('.concept-state')!;
	const update = editor.querySelector<HTMLButtonElement>('.concept-apply')!;
	const reset = editor.querySelector<HTMLButtonElement>('.concept-inferred')!;
	const roof = editor.querySelector<HTMLSelectElement>('[name=concept-roof]')!;
	const storeys = editor.querySelector<HTMLSelectElement>('[name=concept-storeys]')!;
	const bays = editor.querySelector<HTMLSelectElement>('[name=concept-bays]')!;
	const columns = editor.querySelector<HTMLSelectElement>('[name=concept-columns]')!;
	const controls = [roof, storeys, bays, columns];
	const names = ['Gable', 'Hipped', 'Terrace', 'Dome', 'Spire'];
	conceptRoofs.forEach((id, i) => roof.add(new Option(names[i], id)));
	for (const [select, values] of [[storeys, range(1, 4)], [bays, range(1, 6)], [columns, range(0, 6)]] as const) {
		for (const value of values) select.add(new Option(String(value), String(value)));
	}
	let reference: Reference | undefined;
	let active: ConceptAsset | undefined;
	let activeReference: Reference | undefined;
	let job: AbortController | undefined;
	let exporting: AbortController | undefined;

	function values(): FacadeChoices {
		return { roof: roof.value as FacadeChoices['roof'], storeys: Number(storeys.value), windowBays: Number(bays.value), columns: Number(columns.value) };
	}
	function setValues(style: FacadeChoices) {
		roof.value = style.roof;
		storeys.value = String(style.storeys);
		bays.value = String(style.windowBays);
		columns.value = String(style.columns);
	}
	function draw() {
		if (reference) drawFacade(canvas, reference.result.preview, reference.data, guides.checked);
	}
	function sync() {
		cancel.hidden = !job;
		clear.hidden = !reference && !active && !job;
		exportBuilding.hidden = !active;
		exportBuilding.disabled = !!job || !!exporting;
		editor.hidden = !reference;
		if (!reference) return;
		const draft = refineConcept(reference.result, values());
		const pending = activeReference !== reference || active?.metadata !== draft.metadata;
		controls.forEach(control => control.disabled = !!job);
		update.disabled = !!job || !pending;
		reset.disabled = !!job || draft.metadata === reference.result.metadata;
		update.textContent = activeReference === reference ? 'Update building' : 'Apply building';
		state.textContent = job ? 'Reading a new reference…' : pending
			? (active ? 'Unapplied changes · previous building remains active' : 'Review the draft, then apply the building')
			: 'Building active';
		state.dataset.pending = String(pending);
		exportBuilding.textContent = pending ? 'Export active building (.glb)' : 'Export building (.glb)';
	}
	function show(next: Reference) {
		reference = next;
		setValues(next.data.style);
		fileName.textContent = next.name;
		const percent = Math.round(next.data.confidence * 100);
		const low = next.data.confidence < confidenceThreshold;
		confidence.textContent = `${percent}% evidence${low ? ' · Low confidence' : ''}`;
		confidence.classList.toggle('low', low);
		canvas.setAttribute('aria-label', `Reference with inferred ${next.data.style.roof} roof, ${next.data.style.storeys} storeys and ${next.data.style.windowBays} window bays`);
		draw();
	}
	function stopExport() {
		exporting?.abort();
		exporting = undefined;
	}
	function stopJob() {
		job?.abort();
		job = undefined;
	}
	function failed(error: unknown, fallback: string) {
		report.value = (error instanceof Error ? error.message : fallback) + (active ? ' Previous building kept.' : '');
	}
	function commit(next: Reference, asset: ConceptAsset) {
		stopExport();
		apply(asset, !!active);
		active = asset;
		activeReference = next;
		report.value = (JSON.parse(asset.metadata) as ConceptMetadata).summary;
	}
	function updateActive() {
		if (!reference || job) return;
		try { commit(reference, refineConcept(reference.result, values())); }
		catch (error) { failed(error, 'Building update failed.'); }
		sync();
	}
	update.onclick = updateActive;
	reset.onclick = () => {
		if (!reference || job) return;
		setValues(reference.data.style);
		if (activeReference === reference) updateActive();
		else sync();
	};
	controls.forEach(control => control.addEventListener('change', sync, { signal }));
	guides.addEventListener('change', draw, { signal });
	cancel.onclick = () => {
		stopJob();
		report.value = 'Import cancelled.' + (active ? ' Previous building kept.' : '');
		sync();
	};
	exportBuilding.onclick = async () => {
		const asset = active;
		if (!asset || exporting || job) return;
		const running = new AbortController();
		exporting = running;
		report.value = 'Preparing building GLB…';
		sync();
		try {
			const bytes = await exportConcept(asset, running.signal);
			if (running.signal.aborted || exporting !== running || active !== asset) return;
			const data = JSON.parse(asset.metadata) as ConceptMetadata;
			const url = URL.createObjectURL(new Blob([bytes.slice().buffer], { type: 'model/gltf-binary' }));
			const link = document.createElement('a');
			link.href = url;
			link.download = 'mobpit-' + data.style.roof + '-building.glb';
			document.body.append(link);
			link.click();
			link.remove();
			setTimeout(() => URL.revokeObjectURL(url), 1000);
			report.value = data.summary + ' Building exported.';
		} catch (error) {
			if (!running.signal.aborted) failed(error, 'Building export failed.');
		} finally {
			if (exporting === running) { exporting = undefined; sync(); }
		}
	};
	function remove(reapply = true) {
		stopJob();
		stopExport();
		try {
			if (active) restore(reapply);
		} catch (error) {
			failed(error, 'Unable to restore regional buildings.');
			sync();
			return;
		}
		active = activeReference = reference = undefined;
		source.value = '';
		report.value = '';
		canvas.width = canvas.height = 1;
		sync();
	}
	clear.onclick = () => remove();
	// Cancel/restore before the catalog's ordinary input handler runs.
	finish.addEventListener('input', () => {
		if (reference || active || job) remove(false);
	}, { capture: true, signal });
	source.addEventListener('change', async () => {
		const file = source.files?.[0];
		if (!file) return;
		source.value = '';
		stopJob();
		stopExport();
		const running = new AbortController();
		job = running;
		report.value = 'Reading the facade and baking materials…';
		sync();
		try {
			const result = await generateConcept(file, finish.value, running.signal);
			if (running.signal.aborted || job !== running) return;
			const data = JSON.parse(result.metadata) as ConceptMetadata;
			const next = { result, data, name: file.name };
			if (data.confidence >= confidenceThreshold) commit(next, result);
			else report.value = data.summary + ' Review the inferred facade before applying.';
			show(next);
		} catch (error) {
			if (!running.signal.aborted) failed(error, 'This image could not be processed.');
		} finally {
			if (job === running) { job = undefined; sync(); }
		}
	}, { signal });
	signal.addEventListener('abort', () => { stopJob(); stopExport(); }, { once: true });
	return { active: () => active, remove };
}
