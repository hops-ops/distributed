import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { setTimeout as sleep } from 'node:timers/promises';
import test from 'node:test';

const hash = input => createHash('sha256').update(input).digest('hex');
function release(sequence, contractId = hash('compatible')) {
	const path = '/game-' + sequence + '.js';
	const assets = [{ path, sha256: hash(path) }];
	const programId = hash(JSON.stringify([1, 'game', contractId, [[path, hash(path)]]]));
	return { version: 1, application: 'game', contractId, programId, assets, sequence };
}

async function until(condition) {
	for (let i = 0; i < 200 && !condition(); i++) await sleep(5);
	assert.ok(condition());
}

async function browser(t, loaded, target, storage = new Map()) {
	let downloads = 0;
	let reloads = 0;
	const failures = [];
	const events = new EventTarget();
	const location = { href: 'https://test.local/match/7', reload: () => reloads++ };
	const globals = {
		window: Object.assign(events, { location }),
		document: { head: { querySelector: () => ({ getAttribute: () => encodeURIComponent(JSON.stringify(loaded)) }) } },
		sessionStorage: {
			getItem: k => storage.get(k) ?? null,
			removeItem: k => storage.delete(k),
			setItem: (k, v) => storage.set(k, v)
		},
		EventSource: undefined,
		fetch: async path => {
			if (path.startsWith('/__distributed/program')) return Response.json(target());
			downloads++;
			return new Response(path);
		}
	};
	// Stop pending pointer checks before taking their browser globals away.
	const previous = new Map();
	let gate;
	t.after(() => {
		gate?.destroy();
		for (const [key, descriptor] of previous) {
			if (descriptor) Object.defineProperty(globalThis, key, descriptor);
			else delete globalThis[key];
		}
	});
	for (const [key, value] of Object.entries(globals)) {
		previous.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
		Object.defineProperty(globalThis, key, { configurable: true, value });
	}
	events.addEventListener('distributed:update-failed', e => failures.push(e.detail));
	const api = await import('../dist/sveltekit/lifecycle.js?tab=' + crypto.randomUUID());
	gate = api.distributedReloadLifecycle();
	return { api, gate, failures, storage, downloads: () => downloads, reloads: () => reloads };
}

test('game deferral gates a changed contract before downloads and recovers after storage failure', async t => {
	const next = release(2, hash('changed'));
	const tab = await browser(t, release(1), () => next);
	let safe = false;
	let polled = false;
	tab.api.registerDistributedReloadState({ key: 'match', ready: () => { polled = true; return safe; } });
	await until(() => polled);
	assert.throws(tab.gate.assertDispatchOpen);
	assert.equal(tab.downloads(), 0);
	safe = true;
	const write = sessionStorage.setItem;
	sessionStorage.setItem = () => { throw new Error('no storage'); };
	tab.gate.retryUpdate();
	await until(() => tab.failures.length);
	assert.equal(tab.reloads(), 0);
	assert.throws(tab.gate.assertDispatchOpen);
	sessionStorage.setItem = write;
	tab.gate.retryUpdate();
	await until(() => tab.reloads() === 1);
});

test('a rollback withdraws a deferred update before the next match decision', async t => {
	const loaded = release(1);
	let active = release(2);
	const tab = await browser(t, loaded, () => active);
	let approved = false;
	let prompts = 0;
	let withdrawn = 0;
	window.addEventListener('distributed:update-superseded', () => {
		approved = false;
		withdrawn++;
	});
	tab.api.registerDistributedReloadState({ key: 'match', ready() {
		if (!approved) prompts++;
		return approved;
	} });
	await until(() => prompts === 1);
	active = { ...loaded, sequence: 3 };
	approved = true;
	tab.gate.retryUpdate();
	await until(() => withdrawn === 1);
	active = release(4);
	window.dispatchEvent(new Event('online'));
	await until(() => prompts === 2);
	assert.equal(tab.downloads(), 0);
	assert.equal(tab.reloads(), 0);
});

test('a superseded download cannot navigate and a server refusal closes the gate', async t => {
	const current = release(1);
	const rollback = { ...current, sequence: 3 };
	let checks = 0;
	const tab = await browser(t, current, () => (++checks > 2 ? rollback : release(2)));
	await until(() => checks >= 4);
	assert.equal(tab.reloads(), 0);
	tab.gate.assertDispatchOpen();
	tab.gate.updateRequired();
	assert.throws(tab.gate.assertDispatchOpen);
});

test('stale HTML cannot loop or overwrite a draft, and a new principal cannot restore it', async t => {
	const initial = release(1);
	const next = release(2);
	const storage = new Map();
	let restored = false;
	async function load(t, stamp, principal) {
		const tab = await browser(t, stamp, () => next, storage);
		tab.api.registerDistributedReloadState({
			key: 'chat', scopeKey: () => principal,
			state: [{ key: 'draft', fingerprint: 'v1', capture: () => 'draft', restore: () => { restored = true; } }]
		});
		return tab;
	}
	await t.test('capture', async t => {
		const tab = await load(t, initial, 'alice');
		await until(() => tab.reloads() === 1);
	});
	await t.test('stale', async t => {
		const tab = await load(t, initial, 'alice');
		await until(() => tab.failures.length);
		assert.equal(tab.reloads(), 0);
		assert.equal(restored, false);
	});
	await t.test('account changed', async t => {
		await load(t, next, 'bob');
		await until(() => storage.size === 1);
		assert.equal(restored, false);
	});
});
