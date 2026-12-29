// The signed-in host fingerprints the Wasm and its bindings together.
// Standalone development pages use the files directly from public/.
const revision = import.meta.env?.MOBPIT_RENDERER_REVISION;
const query = revision ? `?v=${revision}` : '';
export const rendererScript = '/mobpit-renderer/mobpit_renderer.js' + query;
export const rendererWasm = '/mobpit-renderer/mobpit_renderer_bg.wasm' + query;

// wasm-bindgen resolves a sibling when called without an explicit URL,
// which would discard the query and reuse the previous build.
export interface RendererBindings {
	default(options: { module_or_path: string }): Promise<unknown>;
}
