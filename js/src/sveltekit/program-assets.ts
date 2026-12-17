import { isPlainRecord } from '../lib/is-plain-record.js';

export type ClientProgram = Readonly<{
	version: 1;
	application: string;
	programId: string;
	contractId: string;
	assets: readonly Readonly<{ path: string; sha256: string }>[];
}>;

// Keep these bounds and the canonical tuple in sync with the CLI seal.
export const MAX_PROGRAM_BYTES = 4 * 1024 * 1024;
const MAX_ASSET_BYTES = 64 * 1024 * 1024;
const MAX_TOTAL_BYTES = 256 * 1024 * 1024;
const HASH = /^[0-9a-f]{64}$/;

async function sha256(bytes: BufferSource): Promise<string> {
	const digest = await crypto.subtle.digest('SHA-256', bytes);
	return Array.from(new Uint8Array(digest), (b) => b.toString(16).padStart(2, '0')).join('');
}

/** Count decoded bytes before buffering, including compressed or chunked responses. */
function readBytes(response: Response, limit: number, budget?: { remaining: number }) {
	if (response.status !== 200 || response.redirected || !response.body) {
		throw new Error('Expected a complete client program response');
	}
	const bounded = response.body.pipeThrough(new TransformStream<Uint8Array, Uint8Array>({
		transform(chunk, controller) {
			limit -= chunk.byteLength;
			if (budget) budget.remaining -= chunk.byteLength;
			if (limit < 0 || (budget && budget.remaining < 0)) {
				throw new RangeError('Client program exceeds its byte limit');
			}
			controller.enqueue(chunk);
		}
	}));
	return new Response(bounded).arrayBuffer();
}

export async function readProgramJson(response: Response): Promise<unknown> {
	const bytes = await readBytes(response, MAX_PROGRAM_BYTES);
	return JSON.parse(new TextDecoder('utf-8', { fatal: true }).decode(bytes));
}

export async function parseClientProgram(value: unknown): Promise<ClientProgram> {
	if (!isPlainRecord(value) || value.version !== 1) {
		throw new TypeError('Unsupported client program');
	}
	const { application, programId, contractId, assets: entries } = value;
	if (
		typeof application !== 'string' || !/^[A-Za-z0-9._-]{1,128}$/.test(application) ||
		typeof programId !== 'string' || !HASH.test(programId) ||
		typeof contractId !== 'string' || !HASH.test(contractId) ||
		!Array.isArray(entries) || entries.length === 0 || entries.length > 8192
	) {
		throw new TypeError('Invalid client program');
	}
	const assets = [];
	let previous = '';
	for (const entry of entries) {
		if (!isPlainRecord(entry)) throw new TypeError('Invalid client asset');
		const { path, sha256 } = entry;
		if (
			typeof path !== 'string' || path.length > 2048 || path <= previous ||
			!path.startsWith('/') || path.slice(1).split('/').some((part) =>
				part === '.' || part === '..' || !/^[A-Za-z0-9._~@+-]+$/.test(part)
			) ||
			typeof sha256 !== 'string' || !HASH.test(sha256)
		) {
			throw new TypeError('Invalid or unordered client asset');
		}
		assets.push(Object.freeze({ path, sha256 }));
		previous = path;
	}
	const tuple = [1, application, contractId, assets.map(({ path, sha256 }) => [path, sha256])];
	if (await sha256(new TextEncoder().encode(JSON.stringify(tuple))) !== programId) {
		throw new Error('Client program digest mismatch');
	}
	return Object.freeze({ version: 1, application, programId, contractId, assets: Object.freeze(assets) });
}

/**
 * Verify the whole target, including HTTP cache hits. A stable URL can still
 * hold the previous release's bytes, so refresh just that asset on mismatch.
 */
export async function stageClientProgram(program: ClientProgram, signal: AbortSignal): Promise<void> {
	const controller = new AbortController();
	const stop = AbortSignal.any([signal, controller.signal, AbortSignal.timeout(120_000)]);
	const budget = { remaining: MAX_TOTAL_BYTES };
	const queue = program.assets.values();
	async function download() {
		for (const asset of queue) {
			stop.throwIfAborted();
			for (const cache of ['default', 'reload'] as const) {
				const response = await fetch(asset.path, {
					mode: 'same-origin',
					credentials: 'omit',
					redirect: 'error',
					cache,
					signal: stop
				});
				const bytes = await readBytes(response, MAX_ASSET_BYTES, budget);
				if (await sha256(bytes) === asset.sha256) break;
				if (cache === 'reload') throw new Error('Client asset digest mismatch');
			}
		}
	}
	try {
		await Promise.all(Array.from({ length: Math.min(4, program.assets.length) }, download));
		stop.throwIfAborted();
	} finally {
		controller.abort();
	}
}
