import assert from 'node:assert/strict';
import { test } from 'node:test';
import { preparationWorker } from '@hops-ops/distributed/game/preparation';

test('worker progress is independent of replies and cancellation drains the old reply', async () => {
	const sent = [];
	const worker = { postMessage: job => sent.push(job), terminate() {} };
	const reports = [];
	const lane = preparationWorker(worker, (reply, job) => {
		if ('progress' in reply) { reports.push(reply.progress); return; }
		assert.equal(job, reply.id);
		return reply.value;
	});
	const signal = new AbortController();
	const first = lane.run(1, signal.signal);
	signal.abort();
	worker.onmessage({ data: { progress: 1 } });
	await assert.rejects(lane.run(2), /unavailable/);
	worker.onmessage({ data: { id: 1, value: 0 } });
	assert.equal(await first, 0);
	worker.onmessage({ data: { progress: 2 } });
	const next = lane.run(2);
	worker.onmessage({ data: { id: 2, value: 3 } });
	assert.equal(await next, 3);
	assert.deepEqual(sent, [1, 2]);
	assert.deepEqual(reports, [1, 2]);
	lane.dispose();
});

test('transport failures retire the lane exactly once, including before first use', async () => {
	for (const kind of ['load', 'post', 'decode', 'dispose']) {
		let stops = 0;
		const worker = {
			postMessage() { if (kind === 'post') throw Error('post'); },
			terminate() { stops++; }
		};
		const lane = preparationWorker(worker, () => { throw Error('decode'); });
		if (kind === 'load') worker.onerror();
		const result = lane.run(1);
		if (kind === 'decode') worker.onmessage({ data: 1 });
		lane.dispose();
		await assert.rejects(result);
		assert.equal(stops, 1);
		assert.equal(worker.onmessage, null);
	}
});
