import assert from 'node:assert/strict';
import { evaluateRenderer, rendererAsset } from './helpers/renderer-fixture.mjs';
import test from 'node:test';
import { chromium } from 'playwright';
import { PIT_WORLD } from '../src/generated/mobpit/constants.ts';
import { webGpuArgs } from './helpers/webgpu-launch.mjs';

test('filtered lighting uses the temporal depth and survives jitter, cuts and resize', { timeout: 240_000 }, async () => {
	const result = await evaluateRenderer(320, 180, async ({ seed, software }) => {
		const glue = await import('/mobpit_renderer.js');
		await glue.default();
		const canvas = document.querySelector('canvas');
		const r = await glue.PitRenderer.mount(canvas, true, 0, false, undefined, () => software, 'upscale', 'high');
		if (software) r.spareShaders();
		r.setFocus(seed, 0, 0);
		r.setFollow(11.2, -0.26, -16.5, 2000);
		r.setDaylight(14.8, 0.48, 0, true);
		const draw = async mode => {
			r.setDenoising(mode);
			for (let i = 0; i < 3; i++) r.render(16);
			await canvas.getContext('webgpu').getConfiguration().device.queue.onSubmittedWorkDone();
			return Array.from(r.temporalStats());
		};
		const filtered = await draw(1);
		const same = await draw(1);
		const raw = await draw(2);
		canvas.style.width = '277px';
		const resized = await draw(1);
		// At night the contact ray returns full visibility. Only the
		// reflection filter should run until the sun rises again.
		const passes = [];
		const begin = GPUCommandEncoder.prototype.beginComputePass;
		GPUCommandEncoder.prototype.beginComputePass = function (descriptor) {
			if (descriptor?.label) passes.push(descriptor.label);
			return begin.apply(this, arguments);
		};
		async function at(hour) {
			passes.length = 0;
			r.setDaylight(hour, 0.48, 0, true);
			await draw(1);
			return {
				shadow: passes.some(p => p.endsWith('filter_0')),
				reflection: passes.some(p => p.endsWith('resolve_temporal'))
			};
		}
		try {
			return { filtered, same, raw, resized, night: await at(0), day: await at(14.8) };
		} finally {
			GPUCommandEncoder.prototype.beginComputePass = begin;
			r.dispose();
			r.free();
		}
	}, { seed: PIT_WORLD.defaultSeed, software: process.env.MOBPIT_WEBGPU_SWIFTSHADER === '1' });
	const { filtered, same, raw, resized } = result;
	assert.equal(filtered[0], 2);
	assert.ok(filtered[1] < filtered[3]);
	assert.ok(same[5] > filtered[5]);
	assert.equal(same[6], filtered[6]);
	assert.ok(raw[6] > same[6]);
	assert.ok(resized[1] < raw[1] && resized[6] > raw[6]);
	assert.deepEqual(result.night, { shadow: false, reflection: true });
	assert.deepEqual(result.day, { shadow: true, reflection: true });
});

test('Habitats filters noisy lighting before presentation and rebuilds history on resize', { timeout: 240_000 }, async () => {
	const software = process.env.MOBPIT_WEBGPU_SWIFTSHADER === '1';
	const browser = await chromium.launch({
		channel: 'chromium', executablePath: process.env.MOBPIT_CHROMIUM, headless: true, args: webGpuArgs(software)
	});
	try {
		const page = await browser.newPage({ viewport: { width: 640, height: 360 } });
		const origin = 'http://localhost:8666';
		await page.route(origin + '/', route => route.fulfill({
			contentType: 'text/html', body: '<canvas style="width:100vw;height:100vh"></canvas>'
		}));
		for (const file of ['mobpit_renderer.js', 'mobpit_renderer_bg.wasm']) {
			const path = rendererAsset(file);
			await page.route(origin + '/' + file, route => route.fulfill({ path }));
		}
		await page.goto(origin);
		const result = await page.evaluate(async ({ seed, software }) => {
			const glue = await import('/mobpit_renderer.js');
			await glue.default();
			const canvas = document.querySelector('canvas');
			const r = await glue.PitRenderer.mount(canvas, true, undefined, false, undefined, () => software);
			if (software) r.spareShaders();
			const { device } = canvas.getContext('webgpu').getConfiguration();
			const errors = [];
			device.addEventListener('uncapturederror', e => errors.push(e.error.message));
			// Hold the world still at the south pond. Only the ray jitter should change.
			r.setCamera(1.65, 0.62, 7.7);
			r.setFocus(seed, 0, 0);
			r.setFollow(11.2, -0.26, -16.5, 2000);
			r.setDaylight(14.8, 0.48, 0, true);
			r.setReducedMotion(true);
			r.setWeather(0);
			const frame = async ms => {
				r.render(ms);
				await device.queue.onSubmittedWorkDone();
			};
			for (let i = 0; i < 12; i++) await frame(64);
			const capture = async () => { await frame(0); return r.readback(); };
			const change = (a, b) => {
				let sum = 0;
				for (let i = 8; i < a.length; i++) sum += Math.abs(a[i] - b[i]);
				return sum / (a.length - 8);
			};
			const base = await capture();
			r.setDenoising(2);
			const raw = change(await capture(), await capture());
			r.setDenoising(1);
			for (let i = 0; i < 8; i++) await frame(0);
			const filtered = await capture();
			const jitter = change(filtered, await capture());
			r.setDenoising(0);
			const restored = change(base, await capture());
			r.setDenoising(1);
			canvas.style.width = '501px';
			await capture();
			canvas.style.height = '305px';
			const resized = await capture();
			return { errors, raw, jitter, effect: change(base, filtered), restored, resized: resized.length < base.length };
		}, { seed: PIT_WORLD.defaultSeed, software });
		assert.deepEqual(result.errors, []);
		assert.ok(result.resized);
		assert.ok(result.effect > result.restored + 0.05, JSON.stringify(result));
		assert.ok(result.jitter < result.raw, JSON.stringify(result));
	} finally {
		await browser.close();
	}
});
