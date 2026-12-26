import assert from 'node:assert/strict';
import test from 'node:test';
import { avatarIndex, avatarLoader } from '../src/mobpit/avatars.ts';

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

test('download and import failures keep procedural players and do not reject the mount', async (t) => {
	const warn = t.mock.method(console, 'warn', () => {});
	const view = { setAvatars: t.mock.fn(() => { throw new Error('invalid GLB'); }) };
	let status = 404;
	t.mock.method(globalThis, 'fetch', async () => new Response('bad asset', { status }));
	const { signal } = new AbortController();
	const load = avatarLoader(signal, () => view);
	assert.equal(await load(view), false);
	assert.equal(view.setAvatars.mock.callCount(), 0);
	assert.match(warn.mock.calls[0].arguments[1].message, /HTTP 404/);
	status = 200;
	assert.equal(await load(view), false);
	assert.equal(view.setAvatars.mock.callCount(), 1);
	assert.match(warn.mock.calls[1].arguments[1].message, /invalid GLB/);
	view.setAvatars = t.mock.fn();
	assert.equal(await load(view), true, 'opening the editor can retry a transient failure');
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
