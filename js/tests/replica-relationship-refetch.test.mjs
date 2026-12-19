/**
 * A pending create whose server row has already arrived must not keep the
 * row's relationships stale. Each stale read requests a revalidation; over a
 * live stream that read hands the operation to HTTP and back, which reopens
 * the stream, whose first frame finds the same stale edge again: a
 * refetch/resubscribe loop that lasts until the command's reply retires the
 * layer.
 */
import assert from 'node:assert/strict';
import test from 'node:test';

import { DISTRIBUTED_PROTOCOL_VERSION } from '../dist/index.js';
import { replicaRecordKey } from '../dist/replica/index.js';
import { flush } from './fixtures/game-harness.mjs';
import { NoVariables, scripted } from './fixtures/replica-todos.mjs';

const Message = Object.freeze({
	id: 'Message',
	identityFields: Object.freeze(['id'])
});

const scalar = (field) =>
	Object.freeze({
		kind: 'scalar',
		responseKey: field,
		field,
		codec: 'String',
		nullable: false
	});

const AUTHOR = Object.freeze({
	field: 'author',
	targetModel: 'User',
	kind: 'belongs_to',
	keyMapping: Object.freeze({
		kind: 'direct',
		local: Object.freeze(['author_id']),
		remote: Object.freeze(['user_id'])
	}),
	maintenance: 'local',
	dependencies: Object.freeze(['messages', 'users'])
});

const Messages = Object.freeze({
	id: 'query:messages',
	document: 'query Messages { messages { id author_id body author { user_id } } }',
	protocol: Object.freeze({
		version: 1,
		schemaHash: 'schema-a',
		surface: Object.freeze({ kind: 'role', name: 'user' }),
		operation: 'query:messages',
		trustedPresets: Object.freeze([])
	}),
	variableCodec: NoVariables,
	live: Object.freeze({
		id: 'live:messages',
		document:
			'subscription MessagesLive { messages { id author_id body author { user_id } } }'
	}),
	roots: Object.freeze([
		Object.freeze({
			responseKey: 'messages',
			field: 'messages',
			cardinality: 'many',
			nullable: false,
			dependencies: Object.freeze(['messages']),
			selection: Object.freeze({
				typename: Message.id,
				storage: Object.freeze({
					kind: 'normalized',
					model: Message.id,
					identityFields: Message.identityFields
				}),
				members: Object.freeze([
					scalar('id'),
					scalar('author_id'),
					scalar('body'),
					Object.freeze({
						kind: 'branch',
						semantic: 'relationship',
						responseKey: 'author',
						field: 'author',
						cardinality: 'one',
						nullable: true,
						dependencies: AUTHOR.dependencies,
						coverage: Object.freeze({ kind: 'complete' }),
						relationship: AUTHOR,
						selection: Object.freeze({
							typename: 'User',
							storage: Object.freeze({
								kind: 'normalized',
								model: 'User',
								identityFields: Object.freeze(['user_id'])
							}),
							members: Object.freeze([scalar('user_id')])
						})
					})
				])
			})
		})
	])
});

const POSTED = Object.freeze({
	id: 'message-1',
	author_id: 'alice',
	body: 'hello',
	author: null
});

/** A query (or, with `live`, a stream) frame holding `rows` at `position`. */
function frame(position, rows, live) {
	const resume = {
		projection: 'messages-projector',
		position,
		token: `resume:${position}`
	};
	return {
		data: { messages: rows },
		extensions: {
			distributed: {
				protocolVersion: DISTRIBUTED_PROTOCOL_VERSION,
				schemaHash: 'schema-a',
				authorizationGeneration: 'auth-1',
				cacheScope: 'cache:a',
				operation: live === undefined ? 'query:messages' : 'live:messages',
				snapshot: {
					scopeToken: 'snapshot:query',
					recordsComplete: true,
					indexesComparable: true,
					records: rows.map((row, index) => ({
						path: ['messages', String(index)],
						model: Message.id,
						scopeToken: `record:${row.id}`,
						incarnation: '1',
						revision: position,
						tombstone: false
					})),
					indexes: [
						{
							projection: 'messages-projector',
							scopeToken: 'index:query',
							position,
							resume
						}
					],
					observations: []
				},
				...(live === undefined
					? {}
					: {
							live: {
								mode: 'resumable',
								reset: live.reset ?? false,
								cursors: [resume]
							}
						})
			}
		}
	};
}

/** The optimistic preview of posting `message-1`, still awaiting its reply. */
function post(replica, fields) {
	replica.createOptimisticLayer('cmd-post', (writer) => {
		writer.writeRecord(Message, 'message-1', { fields });
		writer.writeIndex(
			{
				field: 'messages',
				arguments: {},
				dependencies: ['messages'],
				complete: true
			},
			[replicaRecordKey(Message, 'message-1')]
		);
	});
}

/**
 * Open a live watch on an empty room, post a message, and deliver its server
 * row over the stream before the command's reply. Every later query or
 * reopened stream answers with that same row. Returns how many queries and
 * subscriptions the replica started after the row arrived.
 */
async function rowArrivesBeforeReply(fields) {
	const { replica, fetches, subscriptions } = scripted();
	const watch = replica.watch(Messages, {}, { live: true });
	await flush();
	fetches[0].resolve(frame('1', []));
	await flush();
	subscriptions[0].observer.next(frame('2', [], { reset: true }));
	assert.equal(watch.get().live, 'active');

	post(replica, fields);
	const fetchesBefore = fetches.length;
	const subscriptionsBefore = subscriptions.length;
	subscriptions.at(-1).observer.next(frame('3', [POSTED], {}));

	// Serve whatever the replica asks for, for longer than a loop needs to show.
	let served = 0;
	let streamed = subscriptions.length;
	for (let round = 0; round < 50; round += 1) {
		await flush();
		while (served < fetches.length - fetchesBefore) {
			fetches[fetchesBefore + served].resolve(frame('3', [POSTED]));
			served += 1;
		}
		await flush();
		while (streamed < subscriptions.length) {
			const subscription = subscriptions[streamed];
			streamed += 1;
			if (!subscription.closed) {
				subscription.observer.next(frame('3', [POSTED], {}));
			}
		}
	}
	const result = {
		watch,
		fetches: fetches.length - fetchesBefore,
		subscriptions: subscriptions.length - subscriptionsBefore
	};
	return result;
}

test('a pending post whose row arrives before its reply does not refetch', async () => {
	const { watch, fetches, subscriptions } = await rowArrivesBeforeReply({
		id: 'message-1',
		author_id: 'alice',
		body: 'hello'
	});
	try {
		assert.ok(fetches <= 1, `${fetches} refetches`);
		assert.ok(subscriptions <= 1, `${subscriptions} resubscriptions`);
		assert.equal(watch.get().live, 'active');
		assert.deepEqual(watch.get().data.messages, [POSTED]);
		assert.equal(watch.get().stale, false);
	} finally {
		watch.destroy();
	}
});

test('a pending edit that changes the author still marks the edge stale', async () => {
	// The base resolved the edge for `alice`; a layer naming another author
	// cannot be resolved locally, so the edge must stay a revalidation.
	const { watch, fetches } = await rowArrivesBeforeReply({
		id: 'message-1',
		author_id: 'bob',
		body: 'hello'
	});
	try {
		assert.ok(fetches >= 1, 'a changed key revalidates');
	} finally {
		watch.destroy();
	}
});
