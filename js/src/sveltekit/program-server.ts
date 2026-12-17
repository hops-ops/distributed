import { createHash } from 'node:crypto';
import { createReadStream } from 'node:fs';
import { readFile, readdir } from 'node:fs/promises';
import { join } from 'node:path';
import { MAX_PROGRAM_BYTES, parseClientProgram, type ClientProgram } from './program-assets.js';
import { PROGRAM_PATH, programStamp, type ProgramStamp } from './program-updates.js';

type Release = Readonly<{ stamp: ProgramStamp; program: ClientProgram }>;

async function digest(path: string) {
	const hash = createHash('sha256');
	for await (const chunk of createReadStream(path)) hash.update(chunk);
	return hash.digest('hex');
}

/** Verify the packaged SSR tree before a candidate is eligible to serve HTML. */
async function serverDigest(root: string) {
	const files: [string, string][] = [];
	async function walk(prefix: string) {
		for (const item of await readdir(join(root, prefix), { withFileTypes: true })) {
			const path = prefix + '/' + item.name;
			if (path === '/client' || path === '/distributed-program.json') continue;
			if (item.isDirectory()) await walk(path);
			else if (!item.isFile()) throw new Error('Invalid server build entry');
			else if (!/\.(map|br|gz)$/.test(path)) files.push([path, await digest(join(root, path))]);
		}
	}
	await walk('');
	files.sort(([a], [b]) => Buffer.compare(Buffer.from(a), Buffer.from(b)));
	return createHash('sha256').update(JSON.stringify(files)).digest('hex');
}

/**
 * Open a sealed adapter-node build or Vite dist. The document stamp stays
 * bound to this build even when a separate deployment host advances its pointer.
 */
export async function openProgramHost(root: string, sequence: number) {
	const bytes = await readFile(join(root, 'distributed-program.json'));
	if (bytes.length > MAX_PROGRAM_BYTES) throw new Error('Oversize client program');
	const descriptor = JSON.parse(bytes.toString());
	const program = await parseClientProgram(descriptor);
	const stamp = programStamp({ ...program, sequence });
	const adapter = descriptor.serverId !== undefined;
	if (adapter && descriptor.serverId !== await serverDigest(root)) {
		throw new Error('Distributed server build mismatch');
	}
	for (const asset of program.assets) {
		if (await digest(join(root, adapter ? 'client' : '', asset.path)) !== asset.sha256) {
			throw new Error('Distributed client build mismatch: ' + asset.path);
		}
	}
	const release = Object.freeze({ program, stamp });
	let active = release;
	const listeners = new Set<ReadableStreamDefaultController<Uint8Array>>();
	const hint = new TextEncoder().encode('data: update\n\n');
	const heartbeat = new TextEncoder().encode(': keepalive\n\n');

	return {
		release,
		meta: '<meta name="distributed-program" content="' + encodeURIComponent(JSON.stringify(stamp)) + '">',
		/** Call only after the new assets, HTML and API are routable. */
		activate(next: Release) {
			if (next.stamp.application !== stamp.application || next.stamp.sequence <= active.stamp.sequence ||
				next.program.programId !== next.stamp.programId || next.program.contractId !== next.stamp.contractId) {
				throw new Error('Invalid Distributed activation');
			}
			active = next;
			for (const client of listeners) {
				if (client.desiredSize) client.enqueue(hint);
			}
		},
		respond(request: Request): Response | undefined {
			const path = new URL(request.url).pathname;
			if (path !== PROGRAM_PATH && path !== PROGRAM_PATH + '/assets' && path !== PROGRAM_PATH + '/events') {
				return undefined;
			}
			const headers = new Headers({ 'cache-control': 'no-store' });
			if (request.method !== 'GET') return new Response(null, { status: 405, headers });
			if (path !== PROGRAM_PATH + '/events') {
				return Response.json(path === PROGRAM_PATH ? active.stamp : active.program, { headers });
			}
			if (listeners.size >= 256) return new Response(null, { status: 204, headers });
			headers.set('content-type', 'text/event-stream');
			headers.set('cache-control', 'no-store, no-transform');
			headers.set('x-accel-buffering', 'no');
			let close: () => void;
			const stream = new ReadableStream<Uint8Array>({
				start(client) {
					listeners.add(client);
					client.enqueue(hint);
					// Bound idle stream lifetime even on adapters without disconnect signals.
					const timer = setTimeout(() => {
						close();
						client.close();
					}, 120_000);
					timer.unref();
					// The gateway closes idle reads after 60 s. SSE comments keep the
					// stream alive without making browsers fetch the release pointer.
					const keepAlive = setInterval(() => {
						if (client.desiredSize) client.enqueue(heartbeat);
					}, 30_000);
					keepAlive.unref();
					close = () => {
						clearInterval(keepAlive);
						clearTimeout(timer);
						listeners.delete(client);
					};
				},
				cancel() { close(); }
			});
			return new Response(stream, { headers });
		}
	};
}
