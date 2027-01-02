import { sveltekit } from '@sveltejs/kit/vite';
import { distributedSvelteKit } from '@hops-ops/distributed/sveltekit/vite';
import { defineConfig } from 'vite';

import { distributedViteOptions } from './distributed.config.js';

export default defineConfig({
	plugins: [distributedSvelteKit({
		...distributedViteOptions,
		wasmBindings: { MOBPIT_RENDERER: '/mobpit-renderer/mobpit_renderer.js' }
	}), sveltekit()],
	resolve: { dedupe: ['@hops-ops/distributed'] },
	server: { fs: { allow: ['..', '../../../js'] }, port: Number(process.env.PORT ?? 5573), strictPort: true }
});
