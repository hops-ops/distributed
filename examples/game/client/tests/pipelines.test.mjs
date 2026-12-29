import assert from 'node:assert/strict';
import test from 'node:test';

const flush = () => new Promise((done) => setImmediate(done));
const translations = [], errors = [], drawn = [];
globalThis.GPUDevice = class {
	createRenderPipeline(descriptor) {
		if (descriptor.broken) errors.push(descriptor.label);
		return { made: descriptor };
	}
	createRenderPipelineAsync(descriptor) {
		return new Promise((done, fail) => translations.push(() => descriptor.broken ? fail(new Error('broken')) : done({ made: descriptor })));
	}
};
globalThis.GPURenderPassEncoder = class {
	setPipeline(pipeline) { this.pipeline = pipeline.made.name; }
	draw(...counts) { drawn.push([this.pipeline, 'draw', ...counts]); }
	drawIndexed(...counts) { drawn.push([this.pipeline, 'drawIndexed', ...counts]); }
	drawIndirect(...counts) { drawn.push([this.pipeline, 'drawIndirect', ...counts]); }
	drawIndexedIndirect(...counts) { drawn.push([this.pipeline, 'drawIndexedIndirect', ...counts]); }
};
const { complete, translateAside } = await import('../src/mobpit/pipelines.ts');
translateAside();

/** One frame: each of these draws a triangle. Returns which were drawn. */
function frame(...pipelines) {
	drawn.length = 0;
	const pass = new GPURenderPassEncoder();
	for (const pipeline of pipelines) {
		pass.setPipeline(pipeline);
		pass.draw(3);
	}
	return drawn.map(([name]) => name);
}
const material = (name, more) => ({ label: 'material pipeline', name, ...more });

test('what needs a shader is left out until that is translated, and nothing else is', async () => {
	const device = new GPUDevice();
	const wall = device.createRenderPipeline(material('wall'));
	const sky = device.createRenderPipeline({ label: 'HDR background', name: 'sky' });
	assert.deepEqual(frame(wall, sky, wall), ['sky']);
	assert.equal(complete(device), false);
	translations.shift()();
	await flush();
	assert.equal(complete(device), true);
	assert.deepEqual(frame(wall, sky, wall), ['wall', 'sky', 'wall']);
});

test('the first companion and its shadow can become drawable in either order', async () => {
	for (const depthFirst of [true, false]) {
		const device = new GPUDevice();
		const fur = device.createRenderPipeline(material('fur'));
		const shadow = device.createRenderPipeline({ label: 'shadow depth', name: 'shadow' });
		assert.deepEqual(frame(shadow, fur), []);
		const [color, depth] = translations.splice(0);
		const [first, last] = depthFirst ? [depth, color] : [color, depth];
		first();
		await flush();
		assert.deepEqual(frame(shadow, fur), [depthFirst ? 'shadow' : 'fur']);
		assert.equal(complete(device), false);
		last();
		await flush();
		assert.equal(complete(device), true);
		assert.deepEqual(frame(shadow, fur), ['shadow', 'fur']);
	}
});

test('no way to draw gets past it', async () => {
	const wall = new GPUDevice().createRenderPipeline(material('wall'));
	const pass = new GPURenderPassEncoder();
	const draw = () => {
		drawn.length = 0;
		pass.setPipeline(wall);
		pass.draw(3, 1);
		pass.drawIndexed(3, 1, 0);
		pass.drawIndirect('commands', 0);
		pass.drawIndexedIndirect('commands', 16);
		return drawn.map(([, ...how]) => how);
	};
	assert.deepEqual(draw(), []);
	translations.shift()();
	await flush();
	assert.deepEqual(draw(), [['draw', 3, 1], ['drawIndexed', 3, 1, 0], ['drawIndirect', 'commands', 0], ['drawIndexedIndirect', 'commands', 16]]);
});

test('each device waits for its own', async () => {
	const [world, portrait] = [new GPUDevice(), new GPUDevice()];
	world.createRenderPipeline(material('wall'));
	assert.equal(complete(world), false);
	assert.equal(complete(portrait), true);
	translations.shift()();
	await flush();
	assert.equal(complete(world), true);
});

test('a broken shader is reported where any other is, and does not hold up the rest', async () => {
	const device = new GPUDevice();
	device.createRenderPipeline(material('wall', { broken: true }));
	assert.deepEqual(errors, []);
	translations.shift()();
	await flush();
	assert.deepEqual(errors, ['material pipeline']);
	assert.equal(complete(device), true);
});

test('a software renderer draws nothing until it can draw everything', () => {
	const device = new GPUDevice();
	device.adapterInfo = { architecture: 'swiftshader' };
	const wall = device.createRenderPipeline(material('wall'));
	const shadow = device.createRenderPipeline({ label: 'shadow depth', name: 'shadow' });
	assert.equal(translations.length, 0);
	assert.equal(complete(device), true);
	assert.deepEqual(frame(shadow, wall), ['shadow', 'wall']);
});
