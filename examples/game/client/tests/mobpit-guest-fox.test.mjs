/** Default habitats must not enable the shared Fox guest. */
import assert from 'node:assert/strict';
import test from 'node:test';
import { guestFoxEnabled } from '../src/mobpit/guest-fox.ts';

test('default habitats path spawns no guest fox', () => {
	assert.equal(guestFoxEnabled(true, null), false);
	assert.equal(guestFoxEnabled(true, ''), false);
	assert.equal(guestFoxEnabled(true, '1'), false);
	assert.equal(guestFoxEnabled(false, 'fox'), false);
});

test('guest=fox is the explicit habitats developer switch', () => {
	assert.equal(guestFoxEnabled(true, 'fox'), true);
});
