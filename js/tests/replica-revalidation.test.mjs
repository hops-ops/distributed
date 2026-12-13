import assert from 'node:assert/strict';
import test from 'node:test';

import { createDistributedReplica } from '../dist/replica/index.js';
import { TodosArtifact } from './fixtures/adapter-conformance.mjs';
import { flush } from './fixtures/game-harness.mjs';

const relationshipArtifact = Object.freeze({
	...TodosArtifact,
	id: 'query:users-and-todos',
	protocol: Object.freeze({ ...TodosArtifact.protocol, operation: 'query:users-and-todos' }),
	roots: Object.freeze([
		Object.freeze({
			responseKey: 'users',
			field: 'users',
			cardinality: 'many',
			nullable: false,
			dependencies: Object.freeze(['users']),
			selection: Object.freeze({
				typename: 'UserView',
				storage: Object.freeze({
					kind: 'normalized',
					model: 'UserView',
					identityFields: Object.freeze(['id'])
				}),
				members: Object.freeze([
					Object.freeze({
						kind: 'branch',
						semantic: 'relationship',
						responseKey: 'todos',
						field: 'todos',
						cardinality: 'many',
						nullable: false,
						dependencies: Object.freeze(['user_todos']),
						relationship: Object.freeze({
							field: 'todos',
							targetModel: 'TodoView',
							kind: 'has_many',
							keyMapping: Object.freeze({
								kind: 'direct',
								local: Object.freeze(['id']),
								remote: Object.freeze(['owner_id'])
							}),
							maintenance: 'local',
							dependencies: Object.freeze(['users', 'todos'])
						}),
						selection: Object.freeze({
							typename: 'TodoView',
							storage: Object.freeze({
								kind: 'normalized',
								model: 'TodoView',
								identityFields: Object.freeze(['id'])
							}),
							members: Object.freeze([])
						})
					})
				])
			})
		})
	])
});

/**
 * Whether `replica.revalidate(plan)` fetches a watched `artifact` again. The
 * transport refuses every read, so each fetch settles at once.
 */
async function revalidates(plan, artifact) {
	const requests = [];
	const replica = createDistributedReplica({
		transport: {
			fetch(request) {
				requests.push(request);
				return Promise.reject(new Error('offline'));
			},
			subscribe: () => () => {}
		}
	});
	const watch = replica.watch(artifact, {}, { live: false });
	await flush();
	const before = requests.length;
	assert.equal(before, 1, 'the watch fetched once');
	// A refused refetch leaves the operation incomplete, which revalidation reports.
	await replica.revalidate(plan).catch(() => {});
	await flush();
	watch.destroy();
	return requests.length > before;
}

function plan(overrides = {}) {
	return {
		dependencies: [],
		models: [],
		relationships: [],
		...overrides
	};
}

test('revalidation targets watched operations by dependency, model, and exact relationship inventories', async () => {
	assert.equal(
		await revalidates(plan({ dependencies: ['todos'] }), TodosArtifact),
		true
	);
	assert.equal(
		await revalidates(plan({ dependencies: ['unrelated'] }), TodosArtifact),
		false
	);
	assert.equal(
		await revalidates(plan({ models: ['TodoView'] }), TodosArtifact),
		true
	);
	assert.equal(
		await revalidates(plan({ dependencies: ['user_todos'] }), relationshipArtifact),
		true,
		'nested dependencies participate in targeting'
	);
	assert.equal(
		await revalidates(plan({
				relationships: [
					{
						sourceModel: 'UserView',
						field: 'todos',
						targetModel: 'TodoView'
					}
				]
			}), relationshipArtifact),
		true
	);
	assert.equal(
		await revalidates(plan({
				relationships: [
					{
						sourceModel: 'OtherView',
						field: 'todos',
						targetModel: 'TodoView'
					}
				]
			}), relationshipArtifact),
		false,
		'relationship identity is an exact source/field/target triple'
	);
});

test('empty revalidation inventory is conservative and malformed plans fail closed', async () => {
	assert.equal(await revalidates(plan(), TodosArtifact), true);
	const replica = createDistributedReplica({
		transport: { fetch: () => new Promise(() => {}), subscribe: () => () => {} }
	});
	assert.throws(
		() =>
			replica.revalidate({
				dependencies: ['todos'],
				models: [],
				relationships: [{ sourceModel: '', field: 'todos', targetModel: 'TodoView' }]
			}),
		/replica revalidation plan relationships\[0\] is invalid/
	);
});
