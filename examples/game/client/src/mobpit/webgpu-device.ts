// WebGPU types aren't in the DOM library used by this client. The configured
// canvas exposes the actual device that wgpu created, without requesting another.
export type RendererDevice = EventTarget & {
	adapterInfo?: { isFallbackAdapter?: boolean };
	queue: { onSubmittedWorkDone(): Promise<void> };
	lost: Promise<{ message: string }>;
	destroy(): void;
};
export type RendererContext = { getConfiguration?(): { device: RendererDevice } | null; unconfigure(): void };

export function rendererContext(canvas: HTMLCanvasElement): RendererContext | undefined {
	return (canvas.getContext('webgpu') as RendererContext | null) ?? undefined;
}
