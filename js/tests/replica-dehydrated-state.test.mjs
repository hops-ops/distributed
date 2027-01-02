/**
 * One parser reads the dehydrated-state format: hydration accepts everything
 * `dehydrate()` writes, including after a JSON round trip, and refuses each
 * malformed input below.
 */
import assert from 'node:assert/strict';
import test from 'node:test';

import { createDistributedReplica } from '../dist/replica/index.js';
import { flush } from './fixtures/game-harness.mjs';
import { scripted, Todos, wireFrame } from './fixtures/replica-todos.mjs';
import { sharedLists } from './fixtures/shared-lists.mjs';

const SCOPE = Object.freeze({
	protocolVersion: 1,
	schemaHash: 'schema-a',
	authorizationGeneration: 'auth-1',
	cacheScope: 'cache:a'
});

/** A replica holding one query result and one admitted live frame. */
async function liveReplica() {
	const harness = scripted();
	const watch = harness.replica.watch(Todos, {}, { live: true });
	await flush();
	harness.fetches[0].resolve(wireFrame({ position: '1' }));
	await flush();
	harness.subscriptions[0].observer.next(
		wireFrame({
			operation: 'live:todos',
			position: '2',
			live: { mode: 'resumable', reset: true }
		})
	);
	return { ...harness, watch };
}

test('a state whose live stream was lost hydrates, also after a JSON round trip', async () => {
	const { replica, subscriptions, watch } = await liveReplica();
	subscriptions[0].observer.error(Object.assign(new Error('lost'), { retryable: true }));
	const state = replica.dehydrate();

	assert.equal(createDistributedReplica().hydrate(state, SCOPE), true);

	const second = createDistributedReplica();
	assert.equal(second.hydrate(JSON.parse(JSON.stringify(state)), SCOPE), true);
	assert.deepEqual(second.read(Todos, {}).data, watch.get().data);
	watch.destroy();
});

test('a state hydrates of which another operation, forgotten since, wrote the list last', async () => {
	const page = sharedLists({ titles: { fields: ['title'] }, states: { fields: ['done'] } });
	page.rows = [{ id: '1', revision: 1 }];
	page.show('titles');
	await page.scheduler.advance(1_000);
	page.show('states', false);
	await page.scheduler.advance(1_000);
	page.watches.states.destroy();
	await page.scheduler.advance(600_000);
	const state = page.replica.dehydrate();
	assert.equal(state.payload.operations.length, 1);

	const second = createDistributedReplica();
	assert.equal(second.hydrate(state, { protocolVersion: 1, ...state.scope }), true);
	const list = second.inspectIndex({ field: 'todos', arguments: { list: 'all' } });
	assert.equal(list.records.length, 1);
	page.watches.titles.destroy();
});

const REJECTED = {
	'a numeric revision': (state) => {
		for (const record of state.payload.cache.records) {
			for (const field of Object.values(record.fields)) {
				field.revision = Number(field.revision);
			}
		}
	},
	'an unknown cache record member': (state) => {
		state.payload.cache.records[0].extra = 1;
	},
	'an unknown index metadata member': (state) => {
		state.payload.cache.indexes[0].metadata.extra = 1;
	},
	'a non-boolean index flag': (state) => {
		state.payload.cache.indexes[0].complete = 1;
	},
	'an object that is not plain': (state) => {
		state.payload = Object.assign(Object.create({ inherited: true }), state.payload);
	},
	'a live clock on a tombstoned record outside any model': (state) => {
		state.payload.cache.records.push({
			key: 'object:detached',
			revision: '1',
			incarnation: '1',
			tombstoneRevision: '1',
			fields: {},
			links: {}
		});
		state.payload.recordClocks.push([
			'object:detached',
			{ scopeToken: 'record:detached', incarnation: '1', revision: '1', tombstone: false }
		]);
	},
	'an index that no operation has': (state) => {
		for (const group of state.payload.operations) {
			for (const source of [group.query, group.live]) if (source) source.indexKeys = [];
		}
	},
	'an index past the checkpoint': (state) => {
		state.payload.cache.indexes[0].revision = '999';
	},
	'a modeled record without its incarnation': (state) => {
		const record = state.payload.cache.records[0];
		for (const [key, clock] of state.payload.recordClocks) {
			if (key === record.key) clock.incarnation = record.revision;
		}
		delete record.incarnation;
	}
};

test('hydration refuses malformed states', async (t) => {
	const { replica, watch } = await liveReplica();
	const valid = JSON.parse(JSON.stringify(replica.dehydrate()));
	watch.destroy();
	assert.equal(createDistributedReplica().hydrate(structuredClone(valid), SCOPE), true);
	for (const [name, corrupt] of Object.entries(REJECTED)) {
		await t.test(name, () => {
			const state = structuredClone(valid);
			corrupt(state);
			assert.equal(createDistributedReplica().hydrate(state, SCOPE), false);
		});
	}
});
