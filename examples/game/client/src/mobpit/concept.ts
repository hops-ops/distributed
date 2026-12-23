/** Decode and generate a concept locally in a dedicated worker. The image is
 * never sent to a service, and a new import can cancel the previous bake. */
export type GeneratedConcept = {
	side: number;
	metadata: string;
	packed: Uint8Array;
};

export type ConceptJob =
	| { kind: 'generate'; file: File; material: string; side: number }
	| { kind: 'export'; concept: GeneratedConcept };

type ConceptSuccess =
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
	if (reply.kind !== 'generate') throw new Error('Unexpected concept response');
	const { side, packed, metadata } = reply.result;
	if (packed.byteLength !== 12 * side ** 2 || typeof metadata !== 'string') {
		throw new Error('Incomplete concept material');
	}
	return reply.result;
}

/** Generate a self-contained building file on demand. The copy transfers
 * to the worker so the active material remains available across remounts. */
export async function exportConcept(concept: GeneratedConcept, signal?: AbortSignal): Promise<Uint8Array> {
	const packed = concept.packed.slice();
	const reply = await runJob({ kind: 'export', concept: { ...concept, packed } }, signal, [packed.buffer]);
	if (reply.kind !== 'export' || reply.glb.byteLength < 20) throw new Error('Incomplete building export');
	const glb = reply.glb;
	const header = new DataView(glb.buffer, glb.byteOffset, glb.byteLength);
	if (header.getUint32(0, true) !== 0x46546c67 || header.getUint32(4, true) !== 2 ||
		header.getUint32(8, true) !== glb.byteLength) throw new Error('Invalid building export');
	return glb;
}
