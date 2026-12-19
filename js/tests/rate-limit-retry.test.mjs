import assert from 'node:assert/strict';
import test from 'node:test';

import { rateLimitRetry } from '../dist/index.js';

test('rateLimitRetry reads GraphQL RATE_LIMITED retry metadata', () => {
	assert.deepEqual(
		rateLimitRetry([
			{
				message: 'rate limit exceeded',
				extensions: {
					code: 'RATE_LIMITED',
					status: 429,
					retryable: true,
					retryAfter: 2,
					remaining: 0,
					limit: 1
				}
			}
		]),
		{ retryAfter: 2, remaining: 0, limit: 1 }
	);
	assert.equal(
		rateLimitRetry([{ message: 'nope', extensions: { code: 'REJECTED' } }]),
		undefined
	);
	assert.equal(
		rateLimitRetry([
			{
				message: 'rate limit exceeded',
				extensions: { code: 'RATE_LIMITED', retryable: true }
			}
		]),
		undefined
	);
});
