import { basename } from 'node:path';

import { render } from 'svelte/server';

import { demoProps, listServerComponents, loadServer } from './helpers.mjs';

const props = demoProps();
const html = {};
for (const file of await listServerComponents()) {
	const name = basename(file).replace('.svelte.server.js', '');
	const component = await loadServer(file);
	html[name] = render(component, { props: props[name] ?? { client: props.client } }).html;
}
process.stdout.write(JSON.stringify(html));
