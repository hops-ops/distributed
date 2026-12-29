import { createHash } from 'node:crypto';
import { existsSync, readFileSync } from 'node:fs';
import { sveltekit } from '@sveltejs/kit/vite';
import { distributedSvelteKit } from '@hops-ops/distributed/sveltekit/vite';
import { defineConfig } from 'vite';

import { distributedViteOptions } from './distributed.config.js';

// These public files bypass Vite's asset graph. A returning player must
// fetch a matching pair even when just one of the two files changed.
const glue = 'static/mobpit-renderer/mobpit_renderer.js';
const wasm = 'static/mobpit-renderer/mobpit_renderer_bg.wasm';
const revision = existsSync(glue) && existsSync(wasm)
	? createHash('sha256').update(readFileSync(glue)).update(readFileSync(wasm)).digest('hex').slice(0, 16)
	: '';

export default defineConfig({
	plugins: [distributedSvelteKit(distributedViteOptions), sveltekit()],
	define: {
		'import.meta.env.MOBPIT_WEBGPU': !!revision,
		'import.meta.env.MOBPIT_RENDERER_REVISION': JSON.stringify(revision)
	},
	resolve: { dedupe: ['@babylonjs/core', '@hops-ops/distributed-game-babylon', '@hops-ops/distributed'] },
	server: { fs: { allow: ['..', '../../../js', '../../../distributed_game_babylon'] }, port: Number(process.env.PORT ?? 5573), strictPort: true }
});
