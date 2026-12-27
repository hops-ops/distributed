// Some Chromium builds report a software implementation by name only.
export function softwareRenderer(device: GPUDevice | undefined) {
	const info = device?.adapterInfo;
	return !!info && (info.isFallbackAdapter || /swiftshader|llvmpipe|software/i.test(
		[info.vendor, info.architecture, info.description].join(' ')
	));
}
