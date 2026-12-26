type Request = { gluePath: string; module: WebAssembly.Module; bytes: Uint8Array };

self.onmessage = async ({ data }: MessageEvent<Request>) => {
	try {
		// Load the same static bindings as the page. The compiled module
		// crosses by structured clone, so initSync never fetches another Wasm.
		const glue = await import(/* @vite-ignore */ data.gluePath);
		glue.initSync({ module: data.module });
		const value: Uint8Array = await glue.expandAvatarBundle(data.bytes);
		self.postMessage({ value }, { transfer: [value.buffer] });
	} catch (error) {
		self.postMessage({ error: String(error) });
	}
};
export {};
