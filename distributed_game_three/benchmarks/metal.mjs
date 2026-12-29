import assert from 'node:assert/strict';

/** Run with page.evaluate after scene warmup. Observe the renderer's own
 * completion promises without issuing extra fences or serializing frames. */
export function observeQueue() {
	const samples = [];
	const done = GPUQueue.prototype.onSubmittedWorkDone;
	GPUQueue.prototype.onSubmittedWorkDone = function () {
		const start = performance.now();
		const completion = done.call(this);
		completion.then(() => samples.push(performance.now() - start), () => {});
		return completion;
	};
	window.finishQueueMeasurement = async queue => {
		GPUQueue.prototype.onSubmittedWorkDone = done;
		await done.call(queue);
		return samples;
	};
}

export function distribution(samples) {
	assert.ok(samples.length > 0, 'empty timing sample');
	samples.sort((a, b) => a - b);
	const percentile = p => Number(samples[Math.floor((samples.length - 1) * p)].toFixed(2));
	return { p50: percentile(0.5), p95: percentile(0.95), p99: percentile(0.99) };
}

/** Compare only like backends. Set a budget on a dedicated benchmark host. */
export function checkMetal(scene, timings, budgetMs) {
	assert.match(scene.architecture ?? '', /^metal/i, 'requires a Metal adapter');
	assert.ok(!scene.software, 'software renderer');
	assert.ok(scene.calls.beginRenderPass > 1 && scene.directTriangles > 0, 'expected a multi-pass scene');
	const interval = distribution(timings.slice(1).map((f, i) => f.at - timings[i].at));
	if (budgetMs !== undefined) {
		assert.ok(interval.p95 <= Number(budgetMs), 'p95 frame interval ' + interval.p95 + ' ms exceeds ' + budgetMs);
	}
}
