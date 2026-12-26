/// <reference types="vite/client" />
/** Runs one full-screen WGSL scene. Add a scene: write `<name>.wgsl` with an
 * `image(uv)` function and list it here. */
import common from './common.wgsl?raw';
import aurora from './aurora.wgsl?raw';
import cavern from './cavern.wgsl?raw';
import dunes from './dunes.wgsl?raw';
import forest from './forest.wgsl?raw';
import ink from './ink.wgsl?raw';
import lagoon from './lagoon.wgsl?raw';
import livingWalls from './living-walls.wgsl?raw';
import neon from './neon.wgsl?raw';
import observatory from './observatory.wgsl?raw';
import portal from './portal.wgsl?raw';
import post from './post.wgsl?raw';
import temple from './temple.wgsl?raw';

/** For scenes with a `step_state`: `rate` is simulation passes per second and
 * `grid` the size of the simulated texture. */
type Scene = { title: string; hint: string; code: string; rate?: number; grid?: [number, number] };
const scenes: Record<string, Scene> = {
	lagoon: { title: 'Glowing Lagoon', hint: 'Move across the water. Drag to look.', code: lagoon, rate: 180, grid: [1024, 1024] },
	observatory: { title: 'The Observatory', hint: 'Drag to orbit the black hole.', code: observatory },
	aurora: { title: 'Aurora Tundra', hint: 'Drag to look around.', code: aurora },
	temple: { title: 'Fractal Temple', hint: 'Drag to look around.', code: temple },
	walls: { title: 'Living Walls', hint: 'Hold and paint to grow coral.', code: livingWalls, rate: 1200, grid: [1024, 512] },
	dunes: { title: 'Singing Dunes', hint: 'Drag to look around.', code: dunes },
	cavern: { title: 'Crystal Cavern', hint: 'Drag to look around.', code: cavern },
	forest: { title: 'Ancient Forest', hint: 'Drag to look around. Look up.', code: forest },
	portal: { title: 'Portal Garden', hint: 'Drag to look around as you walk through.', code: portal },
	neon: { title: 'Neon City', hint: 'Drag to look around.', code: neon },
	ink: { title: 'Ink World', hint: 'Hold and paint with wet ink.', code: ink, rate: 120, grid: [1024, 512] }
};
const LIGHT = 'rgba16float';
const BLOOM_LEVELS = 7;

const canvas = document.querySelector('canvas')!;
const heading = document.querySelector('h1')!;
const hint = document.querySelector('p')!;
const nav = document.querySelector('nav')!;

// TypeScript's DOM library has no WebGPU types yet.
type Gpu = any;
const gpu: Gpu = (navigator as Gpu).gpu;
const device: Gpu = await (await gpu?.requestAdapter({ powerPreference: 'high-performance' }))?.requestDevice();
if (!device) {
	heading.textContent = 'WebGPU is unavailable';
	hint.textContent = 'This gallery needs a browser and graphics card with WebGPU.';
	throw new Error('WebGPU is unavailable');
}
const context: Gpu = canvas.getContext('webgpu');
const format = gpu.getPreferredCanvasFormat();
context.configure({ device, format, alphaMode: 'opaque' });

const FRAGMENT = 2; // GPUShaderStage.FRAGMENT
const layout = device.createBindGroupLayout({
	entries: [
		{ binding: 0, visibility: FRAGMENT, buffer: {} },
		{ binding: 1, visibility: FRAGMENT, texture: {} },
		{ binding: 2, visibility: FRAGMENT, sampler: {} }
	]
});
const pipelineLayout = device.createPipelineLayout({ bindGroupLayouts: [layout] });
const uniforms = device.createBuffer({ size: 48, usage: 0x40 | 0x08 }); // UNIFORM | COPY_DST
const sampler = device.createSampler({ magFilter: 'linear', minFilter: 'linear', addressModeU: 'repeat', addressModeV: 'repeat' });

const pointer = { x: 0, y: -0.45, down: false };
const look = { yaw: 0, pitch: 0 };
let stop = () => {};

const bind = (view: Gpu) =>
	device.createBindGroup({
		layout,
		entries: [
			{ binding: 0, resource: { buffer: uniforms } },
			{ binding: 1, resource: view },
			{ binding: 2, resource: sampler }
		]
	});
const pipeline = (code: string, entryPoint: string, target: string) => {
	const module = device.createShaderModule({ label: entryPoint, code });
	return device.createRenderPipelineAsync({
		layout: pipelineLayout,
		vertex: { module, entryPoint: 'cover' },
		fragment: { module, entryPoint, targets: [{ format: target }] }
	});
};
const blank = 'fn image(uv: vec2f) -> vec3f { return vec3f(uv, 0.); }';
const [halve, finish] = await Promise.all([pipeline(common + blank + post, 'halve', LIGHT), pipeline(common + blank + post, 'finish', format)]);

async function show(key: string) {
	const scene = scenes[key];
	stop();
	let running = true;
	stop = () => (running = false);
	heading.textContent = scene.title;
	hint.textContent = scene.hint;
	for (const link of nav.querySelectorAll('a')) {
		if (link.hash === `#${key}`) link.setAttribute('aria-current', 'page');
		else link.removeAttribute('aria-current');
	}
	look.yaw = look.pitch = 0;

	const paint = await pipeline(common + scene.code, 'paint', LIGHT);
	const step = scene.rate ? await pipeline(common + scene.code, 'step_state', LIGHT) : null;
	if (!running) return;

	const usage = 0x10 | 0x04; // RENDER_ATTACHMENT | TEXTURE_BINDING
	const textures = [0, 1].map(() => device.createTexture({ size: scene.grid ?? [512, 512], format: LIGHT, usage }));
	const views = textures.map((texture) => texture.createView());
	const groups = views.map(bind);
	// The picture, and ever smaller copies of it for bloom.
	let picture: Gpu;
	let levels: Gpu[] = [];
	let copies: Gpu[] = [];
	let whole: Gpu;
	let current = 0;
	let index = 0;
	let previous = performance.now();
	let average = 12;
	let scale = Math.min(devicePixelRatio, 1.5);
	let owed = 0;
	const started = previous;

	const frame = (now: number) => {
		if (!running) {
			for (const texture of [...textures, picture]) texture?.destroy();
			return;
		}
		// Trade resolution for a steady frame rate on slower cards. The cap on
		// each sample and the slow average ignore a brief stall.
		const elapsed = Math.min(now - previous, 100);
		average += (Math.min(elapsed, 40) - average) * 0.02;
		previous = now;
		if (average > 20 && scale > 0.5) {
			scale = Math.max(scale * 0.8, 0.5);
			average = 12;
		}
		const width = Math.max(1, Math.round(innerWidth * scale));
		const height = Math.max(1, Math.round(innerHeight * scale));
		if (!picture || picture.width !== width || picture.height !== height) {
			Object.assign(canvas, { width, height });
			picture?.destroy();
			const mipLevelCount = Math.min(BLOOM_LEVELS, 1 + Math.floor(Math.log2(Math.max(width, height))));
			picture = device.createTexture({ size: [width, height], format: LIGHT, usage, mipLevelCount });
			levels = Array.from({ length: mipLevelCount }, (_, baseMipLevel) => picture.createView({ baseMipLevel, mipLevelCount: 1 }));
			copies = levels.map(bind);
			whole = bind(picture.createView());
		}

		device.queue.writeBuffer(
			uniforms,
			0,
			new Float32Array([width, height, (now - started) / 1000, index, pointer.x, pointer.y, look.yaw, look.pitch, pointer.down ? 1 : 0])
		);
		const encoder = device.createCommandEncoder();
		const draw = (target: Gpu, program: Gpu, group: Gpu) => {
			const pass = encoder.beginRenderPass({ colorAttachments: [{ view: target, loadOp: 'clear', storeOp: 'store' }] });
			pass.setPipeline(program);
			pass.setBindGroup(0, group);
			pass.draw(3);
			pass.end();
		};
		if (step) {
			// The first frame runs one step, which seeds the state. Slow frames
			// drop simulation time instead of falling further behind.
			owed = index === 0 ? 1 : Math.min(owed + (elapsed * scene.rate!) / 1000, scene.rate! / 30);
			for (; owed >= 1; owed--) {
				draw(views[1 - current], step, groups[current]);
				current = 1 - current;
			}
		}
		draw(levels[0], paint, groups[current]);
		for (let i = 1; i < levels.length; i++) draw(levels[i], halve, copies[i - 1]);
		draw(context.getCurrentTexture().createView(), finish, whole);
		device.queue.submit([encoder.finish()]);
		index++;
		requestAnimationFrame(frame);
	};
	requestAnimationFrame(frame);
}

canvas.addEventListener('pointermove', (event) => {
	pointer.x = (event.clientX * 2 - innerWidth) / innerHeight;
	pointer.y = 1 - (event.clientY * 2) / innerHeight;
	if (!pointer.down) return;
	look.yaw -= event.movementX * 0.003;
	look.pitch = Math.max(-1.2, Math.min(1.2, look.pitch + event.movementY * 0.003));
});
canvas.addEventListener('pointerdown', (event) => {
	pointer.down = true;
	canvas.setPointerCapture(event.pointerId);
});
for (const end of ['pointerup', 'pointercancel']) canvas.addEventListener(end, () => (pointer.down = false));

for (const [key, scene] of Object.entries(scenes)) {
	const link = document.createElement('a');
	link.href = `#${key}`;
	link.textContent = scene.title;
	nav.append(link);
}
const route = () => {
	const key = location.hash.slice(1);
	void show(key in scenes ? key : 'lagoon');
};
addEventListener('hashchange', route);
route();
