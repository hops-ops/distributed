/**
 * Run `node tests/mobpit-temporal-quality.mjs [off native upscale]` after
 * building the renderer. Each output line is JSON. Pixel reads deliberately
 * serialize the GPU, so use the separate perf replay to measure throughput.
 * Set MOBPIT_RENDER_REPORT to save a self-contained temporal.html inspection.
 */
import assert from 'node:assert/strict';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { PIT_WORLD } from '../src/generated/mobpit/constants.ts';
import { scenes } from '../src/mobpit/replay-scenes.ts';
import { evaluateRenderer } from './helpers/renderer-fixture.mjs';

const directory = process.env.MOBPIT_RENDER_REPORT;
const reports = [];
const modes = ['off', 'native', 'upscale'];
const selected = process.argv.slice(2);
for (const mode of selected.length ? selected : modes) {
	assert.ok(modes.includes(mode), mode);
	const { snapshots, ...result } = await evaluateRenderer(600, 400, measure, {
		mode, meadow: scenes.meadow, ...PIT_WORLD, capture: !!directory
	});
	assert.ok(result.triangles > 0, 'the meadow must contain grass');
	assert.deepEqual(result.output, [600, 400]);
	assert.deepEqual(result.scene, mode === 'upscale' ? [450, 300] : result.output);
	if (mode !== 'off') {
		assert.ok(result.displacement.pixels > 0, 'the hero must expose visible ground');
		assert.ok(result.displacement.oldTint.pixels > 0, 'the old outfit must change color');
	}
	console.log(JSON.stringify({ mode, ...result }));
	if (directory) reports.push({ mode, snapshots, ...result });
}

if (directory) {
	const template = await readFile(new URL('./helpers/temporal-report.html', import.meta.url), 'utf8');
	const data = JSON.stringify(reports).replaceAll('<', '\\u003c');
	await mkdir(directory, { recursive: true });
	await writeFile(join(directory, 'temporal.html'), template.replace('/* results */', () => data));
}

async function measure({ mode, meadow, defaultSeed, roomSize, capture }) {
	const { default: init, PitRenderer } = await import('/mobpit_renderer.js');
	await init();
	const canvas = document.querySelector('canvas');
	const r = await PitRenderer.mount(canvas, true, 0, false, undefined, mode, 2);
	const device = canvas.getContext('webgpu').getConfiguration().device;
	const { vendor, architecture } = device.adapterInfo;
	const { width, height } = canvas;
	const body = async name => new Uint8Array(await (await fetch('/vesper/' + name + '.glb')).arrayBuffer());
	r.setAvatars(await body('kael'), await body('lyra'));
	const [rx, ry, hour, weather, distance] = meadow;
	const hero = { k: 'hero', kind: 'player', mine: true, rx, ry, x: -14.5, y: 9.6, z: 1.36,
		avatar: 1, hp: 100, interest: 1, look: 818113699, gear: 26 };
	const start = hero.x;
	const follow = () => r.setFollow(rx * roomSize + start, hero.z + 1.2, ry * roomSize + hero.y, 3000);
	const camera = (offset = 0) => r.setCamera(2.85 + offset - Math.PI / 2, Math.PI / 2 - 0.32, distance);
	const sync = (dt = 0) => r.sync(JSON.stringify([hero]), dt);
	const read = async () => {
		await device.queue.onSubmittedWorkDone();
		const data = await r.readback();
		const header = new DataView(data.buffer, data.byteOffset, 8);
		if (header.getUint32(0, true) !== width || header.getUint32(4, true) !== height) throw Error('size changed');
		return data.subarray(8);
	};
	// Copy actual sampled frames, never advance the jitter sequence for a
	// screenshot. PNG conversion is outside any throughput measurements.
	const snapshots = {};
	function save(name, rgba) {
		if (!capture) return;
		const image = document.createElement('canvas');
		image.width = width;
		image.height = height;
		const pixels = new ImageData(new Uint8ClampedArray(rgba), width, height);
		image.getContext('2d', { alpha: false }).putImageData(pixels, 0, 0);
		snapshots[name] = image.toDataURL();
	}
	const hold = async count => {
		for (let i = 1; i <= count; i++) {
			r.render(0);
			if (i % 5 === 0) await device.queue.onSubmittedWorkDone();
		}
	};

	// Score a whole 32-sample Halton cycle. Report both luma variation
	// and detail so simple blurring cannot look like a free improvement.
	async function motion(step) {
		let previous, before;
		const sum = new Uint16Array(width * height);
		let change = 0, acceleration = 0, contrast = 0, count = 0;
		for (let i = 0; i < 40; i++) {
			camera(i * step);
			r.render(0);
			const rgba = await read(), frame = new Uint8Array(width * height);
			for (let y = 2; y < height - 2; y++) {
				for (let x = 2; x < width - 2; x++) {
					const p = x + y * width, j = 4 * p;
					const value = (54 * rgba[j] + 183 * rgba[j + 1] + 19 * rgba[j + 2]) >> 8;
					frame[p] = value;
					if (i < 8) continue;
					sum[p] += value;
					if (x === 2 || y === 2) continue;
					change += Math.abs(value - previous[p]);
					acceleration += Math.abs(value - 2 * previous[p] + before[p]);
					contrast += Math.abs(value - frame[p - 1]) + Math.abs(value - frame[p - width]);
					count++;
				}
			}
			if (i === 39) save(step ? 'pan' : 'fixed', rgba);
			before = previous;
			previous = frame;
		}
		const result = { meanAbsChange: change / count, meanAbsSecond: acceleration / count, contrast: contrast / (2 * count) };
		if (!step) {
			// Average first so a changing noise pattern cannot score as
			// stable detail. Both sums contain the same 32 samples.
			let edges = 0;
			for (let y = 3; y < height - 2; y++) {
				for (let x = 3; x < width - 2; x++) {
					const p = x + y * width;
					edges += Math.abs(sum[p] - sum[p - 1]) + Math.abs(sum[p] - sum[p - width]);
				}
			}
			result.settledContrast = edges / (2 * count);
		}
		return result;
	}

	// Jump the avatar 75 cm sideways while keeping the lens fixed. Project
	// each residual colour onto the difference between settled poses. Zero
	// means no old colour remains on that axis, one means the entire pose.
	async function displacement() {
		const pose = offset => { hero.x = start + offset; follow(); camera(); sync(); r.render(0); };
		const reference = async name => {
			const avg = new Float32Array(4 * width * height);
			for (let i = 0; i < 8; i++) {
				r.render(0);
				const frame = await read();
				if (i === 7) save(name, frame);
				for (let j = 0; j < frame.length; j++) avg[j] += frame[j] / 8;
			}
			return avg;
		};
		pose(0);
		await hold(58);
		const a = await reference('before');
		pose(0.75);
		const samples = [];
		for (let index = 1; index <= 16; index++) {
			if (index > 1) r.render(0);
			if ([1, 2, 4, 8, 16].includes(index)) samples.push({ index, frame: await read(), dot: 0, error: 0 });
		}
		await hold(40);
		const b = await reference('settled');
		for (const { index, frame } of samples) save(index, frame);
		// The spatial reference needs matching pictures but has no motion mask.
		if (mode === 'off') return null;

		// Green marks moving geometry in the inspector. Only score strongly
		// contrasting pixels covered in pose A and uncovered in pose B.
		r.setMotionDebug(true);
		pose(0);
		const maskA = await read();
		pose(0.75);
		const maskB = await read();
		const covered = (m, j) => m[j + 1] > Math.max(m[j], m[j + 2]) + 35;
		let pixels = 0, norm = 0;
		for (let j = 0; j < a.length; j += 4) {
			if (!covered(maskA, j) || covered(maskB, j)) continue;
			const difference = [a[j] - b[j], a[j + 1] - b[j + 1], a[j + 2] - b[j + 2]];
			const squared = difference.reduce((sum, value) => sum + value * value, 0);
			if (squared < 60 ** 2) continue;
			norm += squared;
			pixels++;
			for (const s of samples) {
				for (let c = 0; c < 3; c++) {
					const residual = s.frame[j + c] - b[j + c];
					s.dot += difference[c] * residual;
					s.error += Math.abs(residual);
				}
			}
		}
		r.setMotionDebug(false);
		const oldTint = await changedOutfit(pose, j => covered(maskA, j) && !covered(maskB, j));
		return { pixels, oldTint, frames: samples.map(({ index, dot, error }) =>
			({ index, oldProjection: dot / norm, meanAbsError: error / (3 * pixels) })) };
	}

	// Change only the *previous* garment color. Identical newly visible
	// ground should not retain the old dye. Each run takes two 32-frame
	// cycles, starting with a camera reset and ending at the same pose.
	async function changedOutfit(pose, exposed) {
		const original = hero.look;
		const replay = async look => {
			r.setView('first'); r.setView('third');
			hero.look = look;
			pose(0);
			await hold(47);
			const old = await read();
			hero.look = original;
			pose(0.75);
			const frames = [await read()];
			await hold(3); frames.push(await read());
			await hold(4); frames.push(await read());
			await hold(8);
			return { old, frames };
		};
		const a = await replay(original);
		// Vesper dye and trim are three-bit fields at 19 and 25.
		const b = await replay(original ^ (7 << 19) ^ (7 << 25));
		const errors = [0, 0, 0];
		let pixels = 0, signal = 0;
		for (let j = 0; j < a.old.length; j += 4) {
			if (!exposed(j)) continue;
			const difference = (left, right) => Math.abs(left[j] - right[j])
				+ Math.abs(left[j + 1] - right[j + 1]) + Math.abs(left[j + 2] - right[j + 2]);
			const old = difference(a.old, b.old);
			if (old < 45) continue;
			pixels++;
			signal += old;
			for (let i = 0; i < errors.length; i++) errors[i] += difference(a.frames[i], b.frames[i]);
		}
		return { pixels, initial: signal / (3 * pixels), frames: [1, 4, 8].map((index, i) =>
			({ index, meanAbsError: errors[i] / (3 * pixels) })) };
	}

	r.setFocus(defaultSeed, rx, ry);
	follow();
	r.setCamera(-Math.PI / 2, 1.34, 4.6);
	r.worldMode(0, false, false);
	r.setDaylight(hour, 0.25, 0, false);
	r.setWeather(weather);
	r.setGrass(3, 1, 1, true, 0);
	sync(16);
	r.render(16);
	for (let i = 0; i < 5; i++) { sync(); r.render(0); }
	camera();
	await hold(41);
	const result = {
		vendor, architecture, output: [width, height], scene: Array.from(r.temporalStats()).slice(1, 3),
		triangles: r.grassStats()[4], fixed: await motion(0), pan: await motion(0.00045),
		displacement: mode === 'off' && !capture ? null : await displacement(), snapshots
	};
	r.dispose();
	r.free();
	return result;
}
