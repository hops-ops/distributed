import test from 'node:test';
import assert from 'node:assert/strict';
import { prepareTerrain } from '../src/mobpit/terrain-preparation.ts';

test('the next worker job follows a turn without losing other strips or crossing a seed change', async t => {
	const saved = globalThis.Worker;
	const controller = new AbortController();
	t.after(() => {
		controller.abort();
		if (saved) globalThis.Worker = saved;
		else delete globalThis.Worker;
	});
	const jobs = [];
	let worker;
	globalThis.Worker = class {
		constructor() { worker = this; }
		postMessage(job) { if ('seed' in job) jobs.push(job); }
		terminate() {}
	};
	const terrain = prepareTerrain({}, controller.signal);
	const target = { stageTerrain: () => true };
	terrain.supply(target, 31, 12, -2);
	const turn = async (vx, vy) => {
		terrain.forecast({ rx: 12, ry: -2, x: 0, y: 0, vx, vy }, 40);
		worker.onmessage({ data: new Float32Array([0]) });
		await new Promise(resolve => setImmediate(resolve));
		return jobs.at(-1);
	};
	assert.deepEqual(await turn(0, 10), { seed: 31, x: 12, y: 1 });
	assert.deepEqual(await turn(-10, 0), { seed: 31, x: 9, y: -2 });
	assert.deepEqual(await turn(0, -10), { seed: 31, x: 12, y: -5 });
	assert.equal(terrain.stats().ready, 3);
	assert.equal(terrain.stats().predicted, 20);
	terrain.supply(target, 32, 12, -2);
	worker.onmessage({ data: new Float32Array([0]) });
	await new Promise(resolve => setImmediate(resolve));
	assert.equal(jobs.at(-1).seed, 32);
	assert.equal(terrain.stats().ready, 0);
	assert.equal(terrain.stats().staged, 0);
});
