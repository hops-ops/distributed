import assert from 'node:assert/strict';
import test from 'node:test';
import { CommerceStore } from '@hops-ops/distributed-domain-commerce';

function model(plan = 'pro') {
	return {
		plans: [
			{ plan_id: 'pro', name: 'Pro', price_id: 'price_pro', active: true },
			{ plan_id: 'team', name: 'Team', price_id: 'price_team', active: true }
		],
		subscription: {
			subscription_id: 'sub_1',
			plan,
			status: 'active',
			cancel_at_period_end: false,
			current_period_end_ms: 50
		},
		entitlements: [plan]
	};
}

test('optimistic plan switch updates local state before the command resolves', async () => {
	let resolveCommand;
	const transport = {
		selectPlan: () =>
			new Promise((resolve) => {
				resolveCommand = resolve;
			}),
		openPortal: async () => 'https://billing.example',
		refresh: async () => model('team')
	};
	const store = new CommerceStore(transport, model('pro'));
	const pending = store.selectPlan('team');
	assert.equal(store.state.selectedPlanId, 'team');
	assert.equal(store.state.subscription.plan, 'team');
	assert.equal(store.state.pending, true);
	assert.equal(store.hasEntitlement('team'), false);
	assert.equal(store.hasEntitlement('pro'), true);
	await assert.rejects(store.selectPlan('pro'), /pending/);
	resolveCommand();
	await pending;
	assert.equal(store.state.pending, false);
	assert.equal(store.hasEntitlement('team'), true);
	assert.equal(store.state.subscription.plan, 'team');
});

test('command rejection rolls back the optimistic plan switch', async () => {
	const store = new CommerceStore(
		{
			selectPlan: async () => {
				throw new Error('rejected');
			},
			openPortal: async () => 'https://billing.example',
			refresh: async () => model('pro')
		},
		model('pro')
	);
	await store.selectPlan('team');
	assert.equal(store.state.subscription.plan, 'pro');
	assert.equal(store.state.selectedPlanId, 'pro');
	assert.equal(store.state.error, 'rejected');
	assert.deepEqual(store.state.entitlements, ['pro']);
});

test('reconnect with history_gap refreshes read models', async () => {
	let refreshes = 0;
	const store = new CommerceStore(
		{
			selectPlan: async () => {},
			openPortal: async () => 'https://billing.example',
			refresh: async () => {
				refreshes += 1;
				return model('team');
			}
		},
		model('pro')
	);
	await store.onReconnect({ history_gap: false });
	assert.equal(refreshes, 0);
	await store.onReconnect({ history_gap: true });
	assert.equal(refreshes, 1);
	assert.equal(store.state.subscription.plan, 'team');
});

test('a late rejection cannot roll back a newer server snapshot', async () => {
	let reject;
	const store = new CommerceStore({
		selectPlan: () => new Promise((_, fail) => { reject = fail; })
	}, model());
	const pending = store.selectPlan('team');
	store.replace({ ...model(), subscription: null, entitlements: [] });
	reject(new Error('stale'));
	await pending;
	assert.equal(store.state.selectedPlanId, null);
	assert.equal(store.state.error, null);
	assert.deepEqual(store.state.entitlements, []);
});
