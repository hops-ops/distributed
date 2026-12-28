import assert from 'node:assert/strict';
import test from 'node:test';
import { avatarIndex, avatarLoader, avatarPreparation } from '../src/mobpit/avatars.ts';

test('replicated player names select the same avatar independent of zone and entity keys', () => {
	assert.equal(avatarIndex('Kael'), 0);
	assert.equal(avatarIndex('Lyra'), 1);
	for (const name of ['Alice', 'Bob', '🌍', '']) assert.ok([0, 1].includes(avatarIndex(name)));
});

test('a remount shares the downloads and never installs on the released renderer', async (t) => {
	const { promise, resolve } = Promise.withResolvers();
	const controller = new AbortController();
	const requests = [];
	t.mock.method(globalThis, 'fetch', async (path, { signal }) => {
		assert.equal(signal, controller.signal);
		requests.push(path);
		await promise;
		return new Response(Uint8Array.of(path.includes('kael') ? 1 : 2));
	});
	const first = { setAvatars: t.mock.fn() };
	let active = first;
	const load = avatarLoader(controller.signal, () => active);
	const mounting = load(first);
	active = { setAvatars: t.mock.fn() };
	const remounting = load(active);
	resolve();
	await Promise.all([mounting, remounting]);
	assert.equal(first.setAvatars.mock.callCount(), 0);
	assert.equal(active.setAvatars.mock.callCount(), 1);
	assert.deepEqual(active.setAvatars.mock.calls[0].arguments, [Uint8Array.of(1), Uint8Array.of(2)]);
	active = { setAvatars: t.mock.fn() };
	await load(active);
	assert.equal(active.setAvatars.mock.callCount(), 1);
	assert.deepEqual(requests, ['/mobpit-renderer/vesper/kael.glb', '/mobpit-renderer/vesper/lyra.glb']);
});

test('download and import failures reject installation and allow a fresh attempt', async (t) => {
	const view = { setAvatars: t.mock.fn(() => { throw new Error('invalid GLB'); }) };
	let status = 404;
	t.mock.method(globalThis, 'fetch', async () => new Response('bad asset', { status }));
	const { signal } = new AbortController();
	const load = avatarLoader(signal, () => view);
	await assert.rejects(load(view), /HTTP 404/);
	assert.equal(view.setAvatars.mock.callCount(), 0);
	status = 200;
	await assert.rejects(load(view), /invalid GLB/);
	assert.equal(view.setAvatars.mock.callCount(), 1);
	view.setAvatars = t.mock.fn();
	assert.equal(await load(view), true, 'retry installs the character on the same renderer');
	assert.equal(view.setAvatars.mock.callCount(), 1);
});

test('page teardown discards late models silently', async (t) => {
	const controller = new AbortController();
	const warn = t.mock.method(console, 'warn', () => {});
	const view = { setAvatars: t.mock.fn() };
	t.mock.method(globalThis, 'fetch', async () => new Response('pending'));
	const mounting = avatarLoader(controller.signal, () => view)(view);
	controller.abort();
	await mounting;
	assert.equal(view.setAvatars.mock.callCount(), 0);
	assert.equal(warn.mock.callCount(), 0);
});

test('the bundle imports once, survives device replacement and closes on teardown', async t => {
	const controller = new AbortController();
	const request = t.mock.method(globalThis, 'fetch', async () => new Response(Uint8Array.of(7)));
	const models = { install: t.mock.fn(), free: t.mock.fn() };
	const ready = Promise.withResolvers();
	const prepare = t.mock.fn(() => ready.promise);
	let current = {};
	const load = avatarLoader(controller.signal, () => current, prepare);
	const first = load(current);
	current = {};
	const fresh = load(current);
	ready.resolve(models);
	assert.equal(await first, false);
	assert.equal(await fresh, true);
	assert.equal(await load(current), true);
	assert.equal(request.mock.callCount(), 1);
	assert.equal(prepare.mock.callCount(), 1);
	assert.equal(models.install.mock.callCount(), 2);
	controller.abort();
	assert.equal(await load(current), false);
	assert.equal(models.free.mock.callCount(), 1);
});

test('download progress measures Vesper bytes only when the response length is usable', async t => {
	const view = {};
	for (const [headers, expected] of [
		[{ 'Content-Length': '4' }, [0.25, 1]],
		[{ 'Content-Length': '4', 'Content-Encoding': 'gzip' }, [1]],
		[{}, [1]]
	]) {
		const response = new Response(new ReadableStream({
			start(controller) {
				controller.enqueue(Uint8Array.of(1));
				controller.enqueue(Uint8Array.of(2, 3, 4));
				controller.close();
			}
		}), { headers });
		const request = t.mock.method(globalThis, 'fetch', async () => response);
		const progress = [];
		const load = avatarLoader(new AbortController().signal, () => view, async bytes => {
			assert.deepEqual(bytes, Uint8Array.of(1, 2, 3, 4));
			return { install() {}, free() {} };
		}, fraction => progress.push(fraction));
		assert.equal(await load(view), true);
		assert.deepEqual(progress, expected);
		request.mock.restore();
	}
});

test('an unsupported bundle falls back to both portable GLBs', async t => {
	t.mock.method(console, 'warn', () => {});
	const request = t.mock.method(globalThis, 'fetch', async () => new Response(Uint8Array.of(3)));
	const view = { setAvatars: t.mock.fn() };
	const load = avatarLoader(new AbortController().signal, () => view, async () => {
		throw Error('failed to decode');
	});
	assert.equal(await load(view), true);
	assert.equal(request.mock.callCount(), 3);
	assert.equal(view.setAvatars.mock.callCount(), 1);
});

test('avatar expansion overlaps mount, releases its worker and retains a local fallback', async t => {
	const original = Object.getOwnPropertyDescriptor(globalThis, 'Worker');
	t.after(() => {
		if (original) Object.defineProperty(globalThis, 'Worker', original);
		else delete globalThis.Worker;
	});
	const compressed = Uint8Array.of(9);
	const expanded = Uint8Array.of(1, 2);
	const requests = t.mock.method(globalThis, 'fetch', async () => new Response(compressed));
	const module = {};
	const jobs = [];
	globalThis.Worker = class {
		postMessage(request) {
			assert.equal(request.module, module);
			assert.deepEqual(request.bytes, compressed);
			jobs.push(this);
		}
		terminate = t.mock.fn();
	};
	for (const mode of ['success', 'blocked', 'abort']) {
		const controller = new AbortController();
		const view = {};
		const models = { install: t.mock.fn(), free: t.mock.fn() };
		const prepareAvatars = t.mock.fn(async () => models);
		const prepareExpandedAvatars = t.mock.fn(async () => models);
		const prepare = avatarPreparation({ rendererModule: () => module, prepareAvatars, prepareExpandedAvatars },
			'https://demo.invalid/renderer.js', controller.signal);
		const load = avatarLoader(controller.signal, () => view, prepare);
		await new Promise(setImmediate);
		const worker = jobs.shift();
		assert.ok(worker, 'work starts while the GPU is mounting');
		if (mode === 'abort') controller.abort();
		else worker.onmessage({ data: mode === 'blocked' ? { error: 'unavailable' } : { value: expanded } });
		assert.equal(await load(view), mode !== 'abort');
		await new Promise(setImmediate);
		assert.equal(worker.terminate.mock.callCount(), 1);
		assert.deepEqual(prepareAvatars.mock.calls.map(call => call.arguments[0]), mode === 'blocked' ? [compressed] : []);
		assert.deepEqual(prepareExpandedAvatars.mock.calls.map(call => call.arguments[0]), mode === 'success' ? [expanded] : []);
		controller.abort();
	}
	assert.equal(requests.mock.callCount(), 3);
});
