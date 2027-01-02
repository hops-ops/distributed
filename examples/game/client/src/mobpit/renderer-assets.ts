// The signed-in host fingerprints the Wasm and its bindings together.
// Standalone development pages use the files directly from public/.
const assets = import.meta.env?.MOBPIT_RENDERER;
export const rendererScript = assets?.script ?? '/mobpit-renderer/mobpit_renderer.js';
export const rendererWasm = assets?.wasm ?? '/mobpit-renderer/mobpit_renderer_bg.wasm';

// wasm-bindgen resolves a sibling when called without an explicit URL,
// which would discard the query and reuse the previous build.
export interface RendererBindings {
	default(options: { module_or_path: string | ArrayBuffer }): Promise<unknown>;
}
