import assert from 'node:assert/strict';
import test from 'node:test';
import { render } from 'svelte/server';
import { compileSvelte, importCompiled } from './helpers.mjs';

async function loadComponent(file, name) {
	const code = compileSvelte(file, 'server');
	return importCompiled(code, name);
}

test('PlanSelector renders plans during SSR', async () => {
	const { default: PlanSelector } = await loadComponent(
		'dist/PlanSelector.svelte',
		'PlanSelector.ssr.mjs'
	);
	const { body } = render(PlanSelector, {
		props: {
			plans: [{ plan_id: 'pro', name: 'Pro', price_id: 'price_pro', active: true }],
			selectedId: 'pro',
			onSelect: () => {}
		}
	});
	assert.match(body, /Pro/);
	assert.match(body, /commerce-plan-selector/);
});

test('SubscriptionStatusCard renders the current plan during SSR', async () => {
	const { default: SubscriptionStatusCard } = await loadComponent(
		'dist/SubscriptionStatusCard.svelte',
		'SubscriptionStatusCard.ssr.mjs'
	);
	const { body } = render(SubscriptionStatusCard, {
		props: {
			subscription: {
				subscription_id: 'sub_1',
				plan: 'pro',
				status: 'active',
				cancel_at_period_end: false,
				current_period_end_ms: 50
			}
		}
	});
	assert.match(body, /pro/);
	assert.match(body, /active/);
});

test('EntitlementGate hides children without the required grant during SSR', async () => {
	const { default: EntitlementGate } = await loadComponent(
		'dist/EntitlementGate.svelte',
		'EntitlementGate.ssr.mjs'
	);
	const denied = render(EntitlementGate, {
		props: { entitlements: [], requires: 'pro' }
	});
	assert.match(denied.body, /requires pro/);
	assert.doesNotMatch(denied.body, /secret-feature/);
});

test('BillingPortalButton renders during SSR', async () => {
	const { default: BillingPortalButton } = await loadComponent(
		'dist/BillingPortalButton.svelte',
		'BillingPortalButton.ssr.mjs'
	);
	const { body } = render(BillingPortalButton, {
		props: { onOpen: () => {} }
	});
	assert.match(body, /Manage billing/);
});
