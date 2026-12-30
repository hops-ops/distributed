// Multi-page Vite app: `/` lists the demos, `/<demo>/` is one demo.
// Add a demo: create `<demo>/index.html` + `src/<demo>/main.ts` and list it
// in DEMOS. In dev, game traffic is proxied to the Rust `game-demos` server
// (GAME_DEMOS_SERVER, default http://127.0.0.1:2567), whose gateway routes
// Mob Pit's rooms (`/zones/{room}`) on to celld.
import { resolve } from 'node:path';
import { distributedGames } from '@hops-ops/distributed/game/vite';
import { defineConfig } from 'vite';

import { distributedGamesOptions } from './distributed.config.js';

const DEMOS = ['mobpit', 'leaderboard'];
// The WebGPU page is a separate entry so the default build (and CI) does not
// require the three-rs wasm artifact. Dev still serves mobpit/webgpu/index.html
// from disk. Set WEBGPU=1 to include it in `vite build`.
const webgpu = process.env.WEBGPU === '1';
const PAGES = webgpu ? [...DEMOS, 'mobpit/webgpu', 'mobpit/replay', 'three-scene', 'guide', 'shaders'] : DEMOS;
const server = process.env.GAME_DEMOS_SERVER ?? 'http://127.0.0.1:2567';

export default defineConfig({
	define: { 'import.meta.env.MOBPIT_WEBGPU': JSON.stringify(webgpu) },
	// The offline viewer also works in a checkout without generated game bindings.
	...(process.env.GAME_DEMOS_REPLAY === '1' ? { optimizeDeps: { entries: ['mobpit/replay/index.html'] } } : {}),
	// Generates src/generated/<surface>/ (typed client + WASM) from the Rust
	// surfaces on dev start, Rust changes and build.
	// GAME_CODEGEN=external: something else generates them (the local hops
	// pod's Node container has no cargo; its services container does it).
	plugins: process.env.GAME_CODEGEN === 'external' ? [] : [distributedGames(distributedGamesOptions)],
	// The linked renderer also installs its Babylon peer for its own tests.
	// Resolve both callers to one engine, including shared shader registries.
	resolve: { dedupe: ['@babylonjs/core'] },
	server: {
		port: Number(process.env.GAME_DEMOS_CLIENT_PORT ?? 5173),
		strictPort: true,
		proxy: {
			'/zones': { target: server, ws: true },
			'/dev': server,
			'/metrics': server
		},
		// The SDK is a symlinked local package (file:../../../js).
		fs: {
			allow: [
				resolve(__dirname, '..'),
				resolve(__dirname, '../../../js'),
				resolve(__dirname, '../../../distributed_game_babylon')
			]
		}
	},
	build: {
		// The optional three-scene entry awaits its Wasm module at top level.
		...(webgpu ? { target: 'es2022' } : {}),
		chunkSizeWarningLimit: 2000,
		rollupOptions: {
			input: Object.fromEntries([
				['index', resolve(__dirname, 'index.html')],
				...PAGES.map((page) => [page.replaceAll('/', '-'), resolve(__dirname, `${page}/index.html`)])
			])
		}
	}
});
