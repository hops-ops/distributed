export {};

declare module '../../vendor/synth-6k/src/gelatin-synth6k.js' {
	export function createGelatinSynth6k(device: unknown): {
		supportsBC: boolean;
		supportsASTC: boolean;
		bakeMaterial(preset: Uint8Array, opts: Record<string, unknown>): Promise<unknown>;
		releaseScratch(): void;
		dispose(): void;
	};
}

declare module '../../vendor/synth-6k/src/s6k-codec.js' {
	export function decodeS6k(bytes: Uint8Array): unknown;
}
