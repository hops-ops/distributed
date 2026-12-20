import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { relative } from 'node:path';
import test from 'node:test';

test('the npm archive ships public entry points and the validated GraphQL sources', () => {
	const name = '@hops-ops/distributed-domain-commerce';
	const require = createRequire(import.meta.url);
	const [archive] = JSON.parse(execFileSync('npm', ['pack', '--dry-run', '--ignore-scripts', '--json'], { encoding: 'utf8' }));
	const paths = new Set(archive.files.map(({ path }) => path));
	const entry = (suffix) => {
		const file = require.resolve(name + suffix);
		assert.ok(paths.has(relative(process.cwd(), file)), suffix);
		return readFileSync(file, 'utf8');
	};
	entry('');
	entry('/styles.css');
	const components = entry('/components');
	for (const view of ['PlanSelector', 'EntitlementGate', 'BillingPortalButton', 'SubscriptionStatusCard']) {
		assert.ok(components.includes(`./${view}.svelte`));
		assert.ok(paths.has(`dist/${view}.svelte`));
		assert.ok(paths.has(`dist/${view}.svelte.d.ts`));
	}
	for (const operation of ['CommercePlans', 'CommerceSubscription']) {
		const path = `/graphql/${operation}.graphql`;
		assert.equal(entry(path), readFileSync(new URL('../..' + path, import.meta.url), 'utf8'));
	}
});
