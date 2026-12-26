/** Chromium flags shared by the standalone game and the signed-in host. */
export function webGpuArgs(software) {
	const args = ['--enable-unsafe-webgpu'];
	if (software) {
		args.push('--use-gl=angle', '--use-angle=swiftshader', '--enable-unsafe-swiftshader');
		// Linux must also use the SwiftShader Vulkan implementation. Otherwise
		// requesting an adapter can succeed but presenting the first canvas
		// fails to allocate a shared image and Chromium destroys the device.
		if (process.platform === 'linux') {
			args.push('--use-vulkan=swiftshader', '--enable-features=Vulkan', '--disable-vulkan-surface');
		}
	}
	return args;
}
