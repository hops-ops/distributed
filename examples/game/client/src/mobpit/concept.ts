/** Decode and generate a concept locally in a dedicated worker. The image is
 * never sent to a service, and a new import can cancel the previous bake. */
export type ConceptAsset = {
	side: number;
	metadata: string;
	packed: Uint8Array;
};

export type ConceptPreview = { width: number; height: number; rgb: Uint8Array };
export type GeneratedConcept = ConceptAsset & { preview: ConceptPreview };
export type RegionMaterial = Omit<GeneratedConcept, 'side'>;

export type ConceptJob =
	| { kind: 'region'; file: File }
	| { kind: 'generate'; file: File; material: string; side: number }
	| { kind: 'rebake'; preview: ConceptPreview; material: string; side: number }
	| { kind: 'export'; concept: ConceptAsset };

type ConceptSuccess =
	| { ok: true; kind: 'region'; result: RegionMaterial }
	| { ok: true; kind: 'generate'; result: GeneratedConcept }
	| { ok: true; kind: 'export'; glb: Uint8Array };

export type ConceptReply = ConceptSuccess | { ok: false; error: string };

export type ConceptMetadata = {
	summary: string;
	material: string;
	materialName: string;
	confidence: number;
	style: {
		height: number;
		storeys: number;
		frontage: number;
		windowBays: number;
		roof: 'gabled' | 'hipped' | 'terraced' | 'dome' | 'spire';
		roofRise: number;
		columns: number;
		wall: [number, number, number];
		roofColor: [number, number, number];
		trim: [number, number, number];
		windowColor: [number, number, number];
	};
	evidence: {
		sourceSize: [number, number];
		bounds: [number, number, number, number];
		facade: [number, number, number, number];
		wallCrop: [number, number, number, number];
		roofline: [number, number][];
		storeyLines: number[];
		windows: [number, number, number, number][];
		columns: [number, number, number, number][];
	};
};

function runJob(job: ConceptJob, signal?: AbortSignal, transfer: Transferable[] = []): Promise<ConceptSuccess> {
	return new Promise((resolve, reject) => {
		if (signal?.aborted) {
			reject(signal.reason ?? new DOMException('Concept task cancelled', 'AbortError'));
			return;
		}
		const worker = new Worker(new URL('./concept-worker.ts', import.meta.url), { type: 'module' });
		const stop = () => {
			signal?.removeEventListener('abort', cancel);
			worker.terminate();
		};
		const cancel = () => {
			stop();
			reject(signal?.reason ?? new DOMException('Concept task cancelled', 'AbortError'));
		};
		signal?.addEventListener('abort', cancel, { once: true });
		worker.onmessage = ({ data }: MessageEvent<ConceptReply>) => {
			stop();
			if (!data.ok) reject(new Error(data.error));
			else resolve(data);
		};
		worker.onerror = event => {
			stop();
			reject(new Error(event.message || 'Concept generator unavailable'));
		};
		worker.onmessageerror = () => {
			stop();
			reject(new Error('Unable to receive generated concept'));
		};
		try {
			worker.postMessage(job, transfer);
		} catch (error) {
			stop();
			reject(error);
		}
	});
}

/** Uses the regular catalog's 192px PBR resolution. "auto" chooses a
 * material from the sampled wall. Every Caldera tag is also accepted. */
export async function generateConcept(file: File, material = 'auto', signal?: AbortSignal): Promise<GeneratedConcept> {
	const reply = await runJob({ kind: 'generate', file, material, side: 192 }, signal);
	return checkedGeneration(reply);
}

export async function generateRegion(file: File, signal?: AbortSignal): Promise<RegionMaterial> {
	const reply = await runJob({ kind: 'region', file }, signal);
	if (reply.kind !== 'region') throw new Error('Unexpected landscape material response');
	return reply.result;
}

/** Reuse the bounded local analysis raster. Transfer a copy so the current
 * preview and successful material are available while a new recipe bakes. */
export async function rebakeConcept(preview: ConceptPreview, material: string, signal?: AbortSignal): Promise<GeneratedConcept> {
	const rgb = preview.rgb.slice();
	const reply = await runJob({ kind: 'rebake', preview: { ...preview, rgb }, material, side: 192 }, signal, [rgb.buffer]);
	return checkedGeneration(reply);
}

function checkedGeneration(reply: ConceptSuccess): GeneratedConcept {
	if (reply.kind !== 'generate') throw new Error('Unexpected concept response');
	const { side, packed, metadata, preview } = reply.result;
	if (packed.byteLength !== 12 * side ** 2 || typeof metadata !== 'string') {
		throw new Error('Incomplete concept material');
	}
	if (!preview || preview.width < 1 || preview.height < 1 || preview.width > 512 || preview.height > 512 ||
		preview.rgb.byteLength !== preview.width * preview.height * 3) throw new Error('Incomplete facade preview');
	return reply.result;
}

/** Generate a self-contained building file on demand. The copy transfers
 * to the worker so the active material remains available across remounts. */
export async function exportConcept(concept: ConceptAsset, signal?: AbortSignal): Promise<Uint8Array> {
	const packed = concept.packed.slice();
	const reply = await runJob({ kind: 'export', concept: { metadata: concept.metadata, side: concept.side, packed } }, signal, [packed.buffer]);
	if (reply.kind !== 'export' || reply.glb.byteLength < 20) throw new Error('Incomplete building export');
	const glb = reply.glb;
	const header = new DataView(glb.buffer, glb.byteOffset, glb.byteLength);
	if (header.getUint32(0, true) !== 0x46546c67 || header.getUint32(4, true) !== 2 ||
		header.getUint32(8, true) !== glb.byteLength) throw new Error('Invalid building export');
	return glb;
}

export const conceptRoofs = ['gabled', 'hipped', 'terraced', 'dome', 'spire'] as const;
export const defaultRoofRise: Record<ConceptMetadata['style']['roof'], number> = {
	gabled: 0.32, hipped: 0.25, terraced: 0.1, dome: 0.36, spire: 0.8
};
export type FacadeChoices = Pick<ConceptMetadata['style'], 'roof' | 'storeys' | 'windowBays' | 'columns' | 'roofRise'>;

/** Use the original evidence, colors and material bake on each refinement. */
export function refineConcept(base: ConceptAsset, choice: FacadeChoices): ConceptAsset {
	const data = JSON.parse(base.metadata) as ConceptMetadata;
	const native = data.style;
	const same = (Object.keys(choice) as (keyof FacadeChoices)[]).every(key => choice[key] === native[key]);
	if (same) return base;
	if (!conceptRoofs.includes(choice.roof) || !Number.isInteger(choice.storeys) || choice.storeys < 1 || choice.storeys > 4 ||
		!Number.isInteger(choice.windowBays) || choice.windowBays < 1 || choice.windowBays > 6 ||
		!Number.isInteger(choice.columns) || choice.columns < 0 || choice.columns > 6 ||
		!Number.isFinite(choice.roofRise) || choice.roofRise < 0.03 - 1e-7 || choice.roofRise > 1.50) throw new Error('Facade choices are outside their supported bounds.');
	data.style = { ...native, ...choice,
		height: choice.storeys === native.storeys ? native.height : choice.storeys * 2.52
	};
	const roof = choice.roof === 'dome' ? 'domed' : choice.roof === 'spire' ? 'spired' : choice.roof;
	data.summary = `${choice.storeys}-storey ${roof} facade with ${choice.windowBays} window ${choice.windowBays === 1 ? 'bay' : 'bays'}` +
		(choice.columns ? ` and ${choice.columns} ${choice.columns === 1 ? 'column' : 'columns'}` : '') +
		`, using ${data.materialName}. Manually refined.`;
	return { metadata: JSON.stringify(data), side: base.side, packed: base.packed };
}
