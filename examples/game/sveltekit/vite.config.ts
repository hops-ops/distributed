import { statSync } from 'node:fs';
import { sveltekit } from '@sveltejs/kit/vite';
import { distributedSvelteKit } from '@hops-ops/distributed/sveltekit/vite';
import { defineConfig } from 'vite';

import { distributedViteOptions } from './distributed.config.js';

export default defineConfig({
	plugins: [distributedSvelteKit({
		...distributedViteOptions,
		wasmBindings: { MOBPIT_RENDERER: '/mobpit-renderer/mobpit_renderer.js' }
	}), sveltekit(), {
		// Read after game-client generation. Content-Length on Brotli responses
		// counts encoded bytes, while fetch streams deliver decoded bytes.
		name: 'mobpit-entry-sizes',
		resolveId(id) {
			if (id === 'virtual:entry-sizes') return '\0' + id;
		},
		load(id) {
			if (id !== '\0virtual:entry-sizes') return;
			const size = (file: string) => {
				return statSync(file, { throwIfNoEntry: false })?.size ?? 0;
			};
			const sizes = {
				renderer: size('static/mobpit-renderer/mobpit_renderer_bg.wasm'),
				characters: size('static/mobpit-renderer/vesper/vesper-v3.zst'),
				simulation: size('src/lib/generated/mobpit/wasm/mobpit.wasm')
			};
			return 'export default ' + JSON.stringify(sizes);
		}
	}],
	resolve: { dedupe: ['@hops-ops/distributed'] },
	server: { fs: { allow: ['..', '../../../js'] }, port: Number(process.env.PORT ?? 5573), strictPort: true }
});
