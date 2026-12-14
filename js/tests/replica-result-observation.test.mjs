import assert from 'node:assert/strict';
import test from 'node:test';

import {
	createDistributedReplica
} from '../dist/replica/index.js';
import {
	TOKEN_CACHE_SCOPE,
	commandArtifact,
	commandId,
	commandRuntime,
	eventualResponse,
	projectionObservation
} from './fixtures/replica-commands.mjs';

const Item = Object.freeze({ id: 'Item', identityFields: ['id'] });
const SCHEMA_HASH = `sha256:${'a'.repeat(64)}`;
const Query = Object.freeze({
	id: 'query:items',
	document: 'query Items { items { id value } }',
	protocol: Object.freeze({
		version: 1,
		schemaHash: SCHEMA_HASH,
		surface: Object.freeze({ kind: 'role', name: 'user' }),
		operation: 'query:items',
		trustedPresets: Object.freeze([])
	}),
	variableCodec: Object.freeze({
		version: 2,
		limits: Object.freeze({
			maxDepth: 8,
			maxBoolWidth: 32,
			maxInList: 64
		}),
		variables: Object.freeze({}),
		defaults: Object.freeze({}),
		inputs: Object.freeze({})
	}),
	live: Object.freeze({
		id: 'live:items',
		document: 'subscription ItemsLive { items { id value } }'
	}),
	roots: Object.freeze([
		Object.freeze({
			responseKey: 'items',
			field: 'items',
			cardinality: 'many',
			nullable: false,
			dependencies: Object.freeze(['items']),
			selection: Object.freeze({
				typename: Item.id,
				storage: Object.freeze({
					kind: 'normalized',
					model: Item.id,
					identityFields: Item.identityFields
				}),
				members: Object.freeze([
					Object.freeze({
						kind: 'scalar',
						responseKey: 'id',
						field: 'id',
						codec: 'ID',
						nullable: false
					}),
					Object.freeze({
						kind: 'scalar',
						responseKey: 'value',
						field: 'value',
						codec: 'String',
						nullable: false
					})
				])
			})
		})
	])
});

function frame(revision, value, operation = Query.id, observations = []) {
	return {
		data: { items: [{ id: 'item-1', value }] },
		extensions: {
			distributed: {
				protocolVersion: 1,
				schemaHash: SCHEMA_HASH,
				authorizationGeneration: 'auth-1',
				cacheScope: TOKEN_CACHE_SCOPE,
				operation,
				trustedPresets: [],
				snapshot: {
					scopeToken: 'snapshot:items',
					recordsComplete: true,
					indexesComparable: true,
					records: [
						{
							path: ['items', '0'],
							model: Item.id,
							scopeToken: 'record:item-1',
							incarnation: '1',
							revision: String(revision),
							tombstone: false
						}
					],
					indexes: [
						{
							projection: 'items',
							scopeToken: 'index:items',
							position: String(revision),
							...(operation === Query.live.id
								? {
										resume: {
											projection: 'items',
											position: String(revision),
											token: `cursor:${revision}`
										}
									}
								: {})
						}
					],
					observations
				},
				...(operation === Query.live.id
					? {
							live: {
								mode: 'resumable',
								reset: false,
								cursors: [
									{
										projection: 'items',
										position: String(revision),
										token: `cursor:${revision}`
									}
								]
							}
						}
					: {})
			}
		}
	};
}

function deferred() {
	let resolve;
	const promise = new Promise((done) => {
		resolve = done;
	});
	return { promise, resolve };
}

function tick() {
	return new Promise((resolve) => setImmediate(resolve));
}

async function waitFor(predicate) {
	for (let attempt = 0; attempt < 100; attempt += 1) {
		if (predicate()) return;
		await tick();
	}
	assert.fail('condition was not reached');
}

/*
 * A generated command runtime registers the replica's post-commit result
 * observation. The observation is what settles an accepted command's
 * `projected` promise: a committed frame that observes the command's
 * projection obligation proves it. So a command whose proof rides on a frame
 * shows, publicly, whether the runtime observed that frame's commit.
 */
const SCOPE = Object.freeze({
	schemaHash: SCHEMA_HASH,
	authorizationGeneration: 'auth-1',
	cacheScope: TOKEN_CACHE_SCOPE
});
const ItemCommand = commandArtifact({
	model: Item,
	field: 'value',
	schemaHash: SCHEMA_HASH,
	dependencies: Object.freeze(['items'])
});

function itemRuntime(replica) {
	return commandRuntime(replica, ItemCommand, (request) =>
		eventualResponse(request, SCOPE, { model: Item, field: 'value' })
	);
}

/** An accepted command on its own record, waiting for its projection proof. */
async function acceptedCommand(run, n) {
	const receipt = await run(
		{ id: `pending-${n}`, value: 'preview' },
		{ commandId: commandId(n) }
	);
	const outcome = { settled: undefined };
	receipt.projected.then(
		(projected) => {
			outcome.settled = projected.state;
		},
		(error) => {
			outcome.settled = error.code;
		}
	);
	return {
		receipt,
		outcome,
		observation: projectionObservation(receipt.metadata, Item)
	};
}

function itemValue(replica) {
	return replica.read(Query, {}).data.items?.[0]?.value;
}

test('post-commit observations cover explicit, network, and live writes and ignore stale frames', async () => {
	let liveObserver;
	let fetched;
	const replica = createDistributedReplica({
		transport: {
			fetch: () => Promise.resolve(fetched),
			subscribe: (_request, observer) => {
				liveObserver = observer;
				return () => undefined;
			}
		}
	});
	replica.writeResult(Query, {}, frame(1, 'base'), 'network');
	const { run, runtime } = itemRuntime(replica);

	const explicit = await acceptedCommand(run, 1);
	replica.writeResult(
		Query,
		{},
		frame(2, 'explicit', Query.id, [explicit.observation]),
		'network'
	);
	await tick();
	assert.equal(explicit.outcome.settled, 'atomic');
	assert.equal(itemValue(replica), 'explicit');

	const network = await acceptedCommand(run, 2);
	fetched = frame(3, 'network', Query.id, [network.observation]);
	const watch = replica.watch(Query, {}, { live: true });
	await watch.refresh();
	await waitFor(() => network.outcome.settled !== undefined);
	assert.equal(network.outcome.settled, 'atomic');
	assert.equal(watch.get().data.items[0].value, 'network');

	const live = await acceptedCommand(run, 3);
	liveObserver.next(frame(4, 'live', Query.live.id, [live.observation]));
	assert.equal(watch.get().data.items[0].value, 'live');
	await tick();
	assert.equal(live.outcome.settled, 'atomic');

	const stale = await acceptedCommand(run, 4);
	replica.writeResult(
		Query,
		{},
		frame(2, 'stale', Query.id, [stale.observation]),
		'network'
	);
	await tick();
	assert.equal(stale.outcome.settled, undefined, 'a stale frame proves nothing');
	assert.deepEqual(runtime.pendingCommandIds(), [commandId(4)]);
	assert.equal(watch.get().data.items[0].value, 'live');

	runtime.dispose();
	await tick();
	assert.equal(stale.outcome.settled, 'REPLICA_COMMAND_DISPOSED');
	replica.writeResult(
		Query,
		{},
		frame(5, 'after-dispose', Query.id, [stale.observation]),
		'network'
	);
	assert.equal(watch.get().data.items[0].value, 'after-dispose');
	watch.destroy();
});

test('a throwing observer is isolated: the next observer and the command still see the commit', async () => {
	const reported = [];
	const replica = createDistributedReplica({
		onObserverError: (error) => reported.push(error)
	});
	replica.writeResult(Query, {}, frame(1, 'base'), 'network');
	const { run, runtime } = itemRuntime(replica);
	const pending = await acceptedCommand(run, 1);
	const watch = replica.watch(Query, {}, { live: false });
	const seen = [];
	// A listener that throws on its first delivery is dropped; this one
	// throws on every later delivery.
	let subscribed = false;
	watch.subscribe(() => {
		if (subscribed) throw new Error('observer failed');
	});
	subscribed = true;
	watch.subscribe((snapshot) => seen.push(snapshot.data.items?.[0]?.value));
	seen.length = 0;
	assert.deepEqual(reported, []);

	replica.writeResult(
		Query,
		{},
		frame(2, 'committed', Query.id, [pending.observation]),
		'network'
	);
	assert.deepEqual(seen, ['committed'], 'the second observer received the result');
	await tick();
	assert.equal(pending.outcome.settled, 'atomic', 'the command still settles');
	assert.equal(itemValue(replica), 'committed');
	assert.equal(reported.length, 1);
	assert.match(reported[0].message, /replica observer delivery failed/);
	watch.destroy();
	runtime.dispose();
});

test('every registered runtime observes a commit and invalid or scope-fenced work is never observed', async () => {
	const response = deferred();
	const reported = [];
	let fetchCalls = 0;
	const replica = createDistributedReplica({
		transport: {
			fetch: () => {
				fetchCalls += 1;
				return fetchCalls === 1
					? response.promise
					: new Promise(() => undefined);
			}
		},
		onObserverError: (error) => reported.push(error)
	});
	replica.writeResult(Query, {}, frame(1, 'base'), 'network');
	const first = itemRuntime(replica);
	const second = itemRuntime(replica);
	const a = await acceptedCommand(first.run, 1);
	const b = await acceptedCommand(second.run, 2);

	replica.writeResult(
		Query,
		{},
		frame(2, 'committed', Query.id, [a.observation, b.observation]),
		'network'
	);
	await tick();
	assert.equal(a.outcome.settled, 'atomic');
	assert.equal(b.outcome.settled, 'atomic');
	assert.equal(itemValue(replica), 'committed');

	const fenced = await acceptedCommand(first.run, 3);
	const watch = replica.watch(Query, {});
	const flight = watch.refresh();
	await tick();
	replica.invalidateAuthorization();
	response.resolve(frame(3, 'late', Query.id, [fenced.observation]));
	await flight;
	await tick();
	assert.equal(
		fenced.outcome.settled,
		'REPLICA_COMMAND_SCOPE_INVALIDATED',
		'late work from the closed generation is fenced'
	);
	assert.equal(itemValue(replica), undefined);
	assert.deepEqual(reported, []);
	watch.destroy();
	first.runtime.dispose();
	second.runtime.dispose();

	const other = createDistributedReplica();
	other.writeResult(Query, {}, frame(1, 'base'), 'network');
	const third = itemRuntime(other);
	const pending = await acceptedCommand(third.run, 4);
	const invalid = frame(2, 'invalid', Query.id, [pending.observation]);
	invalid.data.items = [];
	assert.throws(
		() => other.writeResult(Query, {}, invalid, 'network'),
		(error) => error?.code === 'DISTRIBUTED_PROTOCOL_INVALID'
	);
	await tick();
	assert.equal(pending.outcome.settled, undefined, 'an invalid frame proves nothing');
	assert.deepEqual(third.runtime.pendingCommandIds(), [commandId(4)]);
	third.runtime.dispose();
});

test('receipt-only protocol frames notify only after the authoritative scope commits', async () => {
	const operationHash = `sha256:${'b'.repeat(64)}`;
	const artifact = Object.freeze({
		id: operationHash,
		document: 'query Scope { __typename }',
		protocol: Object.freeze({
			version: 1,
			schemaHash: SCHEMA_HASH,
			surface: Object.freeze({ kind: 'role', name: 'user' }),
			operation: operationHash,
			trustedPresets: Object.freeze([])
		}),
		variableCodec: Object.freeze({
			version: 2,
			limits: Object.freeze({
				maxDepth: 8,
				maxBoolWidth: 32,
				maxInList: 64
			}),
			variables: Object.freeze({}),
			defaults: Object.freeze({}),
			inputs: Object.freeze({})
		}),
		roots: Object.freeze([])
	});
	const receiptOnly = (schemaHash, command) => ({
		extensions: {
			distributed: {
				protocolVersion: 1,
				schemaHash,
				authorizationGeneration: 'auth-1',
				cacheScope: TOKEN_CACHE_SCOPE,
				operation: operationHash,
				trustedPresets: [],
				command
			}
		}
	});
	const replica = createDistributedReplica();
	replica.writeResult(Query, {}, frame(1, 'base'), 'network');
	const { run, runtime } = itemRuntime(replica);
	const pending = await acceptedCommand(run, 1);
	replica.writeResult(
		artifact,
		{},
		receiptOnly(SCHEMA_HASH, {
			...pending.receipt.metadata,
			state: 'projection_failed'
		}),
		'network'
	);
	await tick();
	assert.equal(pending.outcome.settled, 'REPLICA_COMMAND_PROJECTION_FAILED');

	// A forged receipt closes the scope rather than reaching the runtime.
	const forged = await acceptedCommand(run, 2);
	assert.throws(
		() =>
			replica.writeResult(
				artifact,
				{},
				receiptOnly(`sha256:${'c'.repeat(64)}`, {
					...forged.receipt.metadata,
					state: 'projection_failed'
				}),
				'network'
			),
		(error) => error?.code === 'DISTRIBUTED_PROTOCOL_INVALID'
	);
	await waitFor(() => forged.outcome.settled !== undefined);
	assert.equal(forged.outcome.settled, 'REPLICA_COMMAND_SCOPE_INVALIDATED');
	runtime.dispose();
});
