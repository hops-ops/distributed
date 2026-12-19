import assert from 'node:assert/strict';
import { test } from 'node:test';
import { PreparationCancelledError, PreparationPool } from '../dist/game/preparation.js';

function fixture(options = {}) {
	const jobs = [];
	let created = 0;
	const disposed = [];
	const pool = new PreparationPool({ size: 2, createWorker() {
		const lane = created++;
		return {
			run(job, signal) {
				return new Promise((resolve, reject) => jobs.push({ lane, job, signal, resolve, reject }));
			},
			dispose() { disposed.push(lane); }
		};
	}, ...options });
	return { pool, jobs, disposed, get created() { return created; } };
}
const job = (key, priority = 0) => ({ key, job: key, priority: () => priority });
const tick = () => Promise.resolve();

test('bounded speculation leaves an idle lane, foreground wins and promotion preserves work', async () => {
	const { pool, jobs } = fixture({ maxPrepared: 3 });
	pool.prepare('first', [job('a', 0), job('b', 1), job('c', 2), job('overflow')]);
	assert.deepEqual(jobs.map(j => j.job), ['a']);
	assert.equal(pool.stats.retained, 3);
	pool.prepare('first', [job('different')]);
	assert.equal(pool.stats.targets, 1);
	const foreground = pool.run('foreground', { priority: () => 10 });
	const b = pool.run('b', { key: 'b', priority: () => 20 });
	const bDuplicate = pool.run('b', { key: 'b', priority: () => 5 });
	const other = pool.run('other', { priority: () => 7 });
	assert.deepEqual(jobs.map(j => j.job), ['a', 'foreground']);
	jobs[1].resolve('foreground done');
	assert.equal(await foreground, 'foreground done');
	assert.deepEqual(jobs.map(j => j.job), ['a', 'foreground', 'b']);
	assert.equal(pool.stats.promotions, 1);
	jobs[2].resolve('prepared');
	assert.equal(await b, 'prepared');
	assert.equal(await bDuplicate, 'prepared');
	assert.equal(jobs[3].job, 'other');
	jobs[0].resolve('warm');
	await tick();
	assert.equal(pool.takePrepared('a'), 'warm');
	assert.equal(pool.takePrepared('a'), undefined);
	assert.equal(pool.stats.memoryHits, 1);
	assert.equal(pool.stats.claims, 2);
	jobs[3].resolve('other done');
	assert.equal(await other, 'other done');
	assert.equal(jobs[4].job, 'c');
	pool.dispose();
});

test('stale speculation is discarded while claimed work survives target replacement', async () => {
	const { pool, jobs } = fixture();
	pool.prepare('old', [job('a'), job('b')]);
	const claimed = pool.run('b', { key: 'b' });
	pool.prepare('new', [job('a'), job('c')]);
	assert.equal(pool.stats.cancelled, 1);
	assert.equal(jobs[0].signal.aborted, true);
	assert.equal(jobs[1].signal.aborted, false);
	jobs[0].resolve('stale');
	await tick();
	assert.equal(pool.takePrepared('a'), undefined);
	jobs[1].resolve('claimed');
	assert.equal(await claimed, 'claimed');
	assert.equal(jobs[2].job, 'a');
	jobs[2].resolve('fresh');
	await tick();
	assert.equal(pool.takePrepared('a'), 'fresh');
	pool.dispose();
});

test('deduplicated waiters cancel independently and disposal rejects outstanding work', async () => {
	const { pool, jobs, disposed } = fixture({ size: 1 });
	let cancelled = false;
	const first = pool.run('same', { key: 'same', cancelled: () => cancelled });
	const live = pool.run('same', { key: 'same' });
	const firstRejected = assert.rejects(first, PreparationCancelledError);
	cancelled = true;
	const queued = pool.run('queued');
	const queuedRejected = assert.rejects(queued, PreparationCancelledError);
	assert.equal(jobs[0].signal.aborted, false);
	jobs[0].resolve('result');
	await firstRejected;
	assert.equal(await live, 'result');
	pool.dispose();
	await queuedRejected;
	assert.equal(jobs[1].signal.aborted, true);
	assert.equal(disposed.length, 1);
	await assert.rejects(pool.run('closed'), PreparationCancelledError);
});

test('failure retires one worker and optional retry preserves live jobs', async () => {
	const { pool, jobs, disposed } = fixture({ size: 1, retryFailedJobs: true });
	const result = pool.run('retry', { key: 'key' });
	jobs[0].reject(Error('worker lost'));
	await tick();
	assert.equal(pool.unavailable, true);
	assert.equal(pool.backlog, 1);
	assert.deepEqual(disposed, [0]);
	const duplicate = pool.run('retry', { key: 'key' });
	pool.retry();
	assert.equal(pool.unavailable, false);
	assert.equal(jobs[1].lane, 1);
	jobs[1].resolve('recovered');
	assert.deepEqual(await Promise.all([result, duplicate]), ['recovered', 'recovered']);
	pool.dispose();
});

test('default failures reject foreground jobs and an aborted job can keep its lane', async () => {
	const { pool, jobs } = fixture({ size: 1, reserveWorkers: 0 });
	pool.prepare('old', [job('old')]);
	const result = pool.run('foreground');
	pool.clearPreparation();
	jobs[0].reject(jobs[0].signal.reason);
	await tick();
	assert.equal(pool.unavailable, false);
	assert.equal(jobs[1].job, 'foreground');
	const rejected = assert.rejects(result, /failure/);
	jobs[1].reject(Error('failure'));
	await rejected;
	await assert.rejects(pool.run('no workers'), /No preparation workers available/);
	pool.dispose();
});

test('a burst behind busy workers defers queued cancellation and priority checks until dispatch', async () => {
	const { pool, jobs } = fixture({ size: 1 });
	const busy = pool.run('first');
	let checks = 0;
	const requests = Array.from({ length: 200 }, (_, i) =>
		pool.run(i, { priority: () => -i, cancelled: () => { checks++; return false; } })
	);
	const results = Promise.allSettled(requests);
	assert.equal(checks, requests.length, 'only the submitting caller was checked while the lane was busy');
	jobs[0].resolve('done');
	await busy;
	assert.equal(jobs[1].job, 199);
	pool.dispose();
	assert.ok((await results).every(result => result.reason instanceof PreparationCancelledError));
});
