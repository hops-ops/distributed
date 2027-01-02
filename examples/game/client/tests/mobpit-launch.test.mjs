import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import test from 'node:test';
import { launchParameters } from '../src/mobpit/launch.ts';
import { renderStyle } from '../src/mobpit/render-quality.ts';

test('bookmarks cannot change the live renderer, world, character or performance settings', () => {
	const old = '?renderer=babylon&world=grid&zone=pit.9.9&name=guest&old=1&creator=1&fps=1&debug=1' +
		'&quality=legacy&temporal=off&denoise=off&weather=clear&camera=close&wildlife=0&profile=gpu&record=1';
	const signed = launchParameters(old, true);
	assert.equal(signed.size, 0);
	assert.equal(renderStyle(signed).quality, 'auto');
	assert.deepEqual([...launchParameters(old, false)], [['zone', 'pit.9.9']]);
});

test('the launcher lists one game and rejects obsolete launch options before building', () => {
	const run = (...args) => spawnSync('bash', ['run.sh', ...args], {
		cwd: new URL('../../', import.meta.url), encoding: 'utf8', env: { PATH: process.env.PATH }
	});
	assert.equal(run('list').stdout, 'mobpit\nleaderboard\n');
	for (const args of [['mobpit', '--fleet', '3'], ['mobpit', '--dev'], ['sveltekit']])
		assert.equal(run(...args).status, 2);
	assert.match(run('mobpit').stderr, /REDIS_URL is required/);
});
