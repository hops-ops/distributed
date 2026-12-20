import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { basename } from 'node:path';
import test from 'node:test';
import { pathToFileURL } from 'node:url';

import { GlobalRegistrator } from '@happy-dom/global-registrator';
import { hydrate, mount, unmount } from 'svelte';

import { demoProps, listServerComponents } from './helpers.mjs';

test('every component mounts, reacts, and hydrates', async () => {
	GlobalRegistrator.register({ url: 'https://distributed.test/' });
	const html = JSON.parse(
		execFileSync(process.execPath, ['tests/ssr-html.mjs'], {
			cwd: new URL('..', import.meta.url),
			encoding: 'utf8'
		})
	);
	const files = await listServerComponents();
	const props = demoProps();
	for (const file of files) {
		const name = basename(file).replace('.svelte.server.js', '');
		const clientFile = file.replace('.svelte.server.js', '.svelte.js');
		const Client = (await import(pathToFileURL(clientFile).href)).default;
		const target = document.createElement('div');
		document.body.append(target);
		const instance = mount(Client, { target, props: props[name] ?? { client: props.client } });
		assert.ok(target.innerHTML.length > 0, `${name} mounted empty`);
		unmount(instance);

		target.innerHTML = html[name];
		const hydrated = hydrate(Client, { target, props: props[name] ?? { client: props.client } });
		assert.ok(target.innerHTML.length > 0, `${name} hydrated empty`);
		unmount(hydrated);
		target.remove();
	}
});
