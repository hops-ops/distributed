import assert from 'node:assert/strict';
import { basename } from 'node:path';
import test from 'node:test';

import { render } from 'svelte/server';

import { demoProps, listServerComponents, loadServer } from './helpers.mjs';

test('every component server-renders with svelte/server', async () => {
	const files = await listServerComponents();
	assert.ok(files.length >= 31, `expected all components, got ${files.length}`);
	const props = demoProps();
	for (const file of files) {
		const name = basename(file).replace('.svelte.server.js', '');
		const component = await loadServer(file);
		const rendered = render(component, { props: props[name] ?? { client: props.client } });
		assert.equal(typeof rendered.html, 'string', `${name} must return HTML`);
		assert.ok(rendered.html.length > 0, `${name} rendered empty HTML`);
	}
});
