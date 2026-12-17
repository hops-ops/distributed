import assert from 'node:assert/strict';
import test from 'node:test';
import { register } from './mobpit.mjs';
import { runScenario } from './runner.mjs';
import { compareRecordings, replayRecording } from './trace.mjs';

test('Mob Pit runs twice in isolation with only public doorway observations', async () => {
	const entry = register().get('mobpit');
	const first = await runScenario(entry);
	assert.ok(first.ok);
	assert.deepEqual(first, await runScenario(entry));
	assert.deepEqual(first.checks.map(c => c.status), ['passed', 'passed', 'passed', 'skipped']);
	assert.deepEqual(Object.keys(first.evidence).sort(), ['capture', 'samples', 'trace']);
	const { trace, samples, capture } = first.evidence;
	const [crossing] = trace.attempts;
	assert.deepEqual([crossing.sourceTick, crossing.welcomeTick, crossing.firstTick], [420, 1, 2]);
	assert.deepEqual(crossing.forwarded, [{ sourceSeq: 2, destinationSeq: 1 }]);
	assert.equal(crossing.durationMs - crossing.welcomeMs, 40);
	assert.deepEqual(samples.samples.map(s => s.pending), [2, 2, 1]);
	assert.deepEqual(capture, { tick: 2, x: 5, inputCount: 2 });
	assert.doesNotMatch(JSON.stringify(first), /fixture-only|payload|reconnectToken|rt-1/);
});

test('Mob Pit reports a dropped command separately from an unavailable position', async () => {
	const table = register();
	const failed = await runScenario(table.get('mobpit-fail'));
	assert.equal(failed.ok, false);
	assert.equal(failed.checks.find(c => c.id === 'forwarded').status, 'failed');
	assert.equal(failed.evidence.capture.inputCount, 1);
	const missing = await runScenario(table.get('mobpit-missing'));
	assert.equal(missing.ok, false);
	assert.equal(missing.checks.find(c => c.id === 'position').status, 'unavailable');
	assert.equal(missing.evidence.capture.x, null);
});

test('Mob Pit records a single reproducible change in the destination observation', async () => {
	const table = register();
	const capture = async id => {
		const entry = table.get(id);
		const result = await runScenario(entry, { record: true });
		assert.ok(result.ok);
		assert.doesNotMatch(JSON.stringify(result), /fixture-only|payload|reconnectToken|rt-1/);
		return replayRecording(result.evidence.recording, entry.driver.meta(entry.scenario.fixture));
	};
	const original = await capture('mobpit');
	assert.deepEqual(await capture('mobpit'), original);
	const changed = await capture('mobpit-altered');
	assert.deepEqual(compareRecordings(original, changed), {
		equal: false, divergence: { attempt: 1, room: 'pit.1.0', tick: 2, field: 'x', expected: 5, actual: 6 }
	});
	changed.rows[1].fields.x = 5;
	assert.deepEqual(changed, original);
});
