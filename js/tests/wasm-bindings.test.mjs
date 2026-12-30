import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { distributedSvelteKit } from '@hops-ops/distributed/sveltekit/vite';

test('static glue and Wasm always share the revision of both files', t => {
	const root = mkdtempSync(join(tmpdir(), 'bindings-'));
	t.after(() => rmSync(root, { recursive: true, force: true }));
	const dir = join(root, 'static', 'game');
	mkdirSync(dir, { recursive: true });
	const read = (script = '/game/view.js') => {
		const plugin = distributedSvelteKit({ games: [{}], wasmBindings: { VIEW: script } });
		return JSON.parse(plugin.config({ root }).define['import.meta.env.VIEW']);
	};
	assert.equal(read(), null);
	assert.throws(() => read('/../view.js'), /Invalid wasmBindings/);
	writeFileSync(join(dir, 'view.js'), 'first');
	assert.throws(() => read(), /view_bg.wasm/);
	writeFileSync(join(dir, 'view_bg.wasm'), 'one');
	const first = read();
	assert.deepEqual(read(), first);
	writeFileSync(join(dir, 'view.js'), 'second');
	const second = read();
	writeFileSync(join(dir, 'view_bg.wasm'), 'two');
	const third = read();
	for (const { script, wasm } of [first, second, third]) {
		assert.match(script, /^\/game\/view\.js\?v=[a-f0-9]{16}$/);
		assert.equal(wasm, script.replace('.js?', '_bg.wasm?'));
	}
	assert.equal(new Set([first.script, second.script, third.script]).size, 3);
});
