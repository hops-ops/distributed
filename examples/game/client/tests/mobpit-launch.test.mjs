import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import test from 'node:test';
import { launchParameters } from '../src/mobpit/launch.ts';
import { renderStyle } from '../src/mobpit/render-quality.ts';
import { fightChoice } from '../src/mobpit/sparring/destination.ts';

test('bookmarks cannot change the live renderer, world, character or performance settings', () => {
	const old = '?renderer=babylon&world=grid&zone=pit.9.9&name=guest&old=1&creator=1&fps=1&debug=1' +
		'&quality=legacy&temporal=off&denoise=off&weather=clear&camera=close&wildlife=0&profile=gpu&record=1';
	const signed = launchParameters(old, true);
	assert.equal(signed.size, 0);
	assert.equal(renderStyle(signed).quality, 'auto');
	assert.deepEqual([...launchParameters(old, false)], [['zone', 'pit.9.9']]);
});

test('only a standalone guest can select street combat through the renderer URL', () => {
	const street = '?fight=street&camera=overview&weather=clear&name=guest&record=1';
	const guest = launchParameters(street, false);
	assert.deepEqual([...guest], [['fight', 'street']]);
	assert.equal(fightChoice(guest), true);
	const signed = launchParameters(street + '&zone=pit.9.9', true);
	assert.equal(signed.size, 0);
	assert.equal(fightChoice(signed), false);
	assert.equal(launchParameters('?fight=invalid', false).size, 0);
	assert.equal(fightChoice(launchParameters('?fight=spar', false)), true);
});

test('the launcher lists one game and rejects obsolete launch options before building', () => {
	const run = (...args) => spawnSync('bash', ['run.sh', ...args], {
		cwd: new URL('../../', import.meta.url), encoding: 'utf8', env: { PATH: process.env.PATH }
	});
	assert.equal(run('list').stdout, 'mobpit\nleaderboard\n');
	for (const args of [['mobpit', '--fleet', '3'], ['mobpit', '--dev'], ['sveltekit']])
		assert.equal(run(...args).status, 2);
	for (const alias of ['mobpit', 'street', 'sparring']) {
		assert.match(run(alias).stderr, /REDIS_URL is required/);
		assert.equal(run(alias, '--dev').status, 2);
	}
});
