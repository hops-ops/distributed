import assert from 'node:assert/strict';
import test from 'node:test';

import { choose, cutHair, figures, presets, sculpt, wardrobeFrame } from '../src/mobpit/outfit.ts';
import { compactAdapter, openPit, startBrowserPit } from './helpers/webgpu-browser.mjs';

// Test the actual side silhouette in the studio. Both the numeric state
// and the mesh can be valid while a misplaced morph has no visible effect.
async function expectIndependentProfiles(page, { starters, everyday, physique }) {
	const endpoints = key => [-8, 7].map(value =>
		sculpt(0, physique.find(f => f.key === key), value)
	);
	const options = [0, ...endpoints('seat'), ...endpoints('chest'), 0];
	const profiles = await page.evaluate(async ({ starters, everyday, options }) => {
		const size = 400;
		const canvas = document.createElement('canvas');
		canvas.style.cssText = 'position:fixed;left:-500px;top:0;width:400px;height:400px';
		// The WebGPU surface is sized from the canvas's layout bounds.
		document.body.append(canvas);
		let stage;
		try {
			stage = await window.mobpit.renderer.fittingRoom(canvas, true);
			const { complete } = await import('/src/mobpit/pipelines.ts');
			const { device } = canvas.getContext('webgpu').getConfiguration();
			const ctx = new OffscreenCanvas(size, size).getContext('2d', { willReadFrequently: true });
			const profiles = [];
			for (const look of starters) {
				const draw = shape => stage.draw(look, everyday, -Math.PI / 2, 0, 0, 0, 0, 0, 0, 0, 0, shape);
				const sample = shape => {
					draw(shape);
					ctx.drawImage(canvas, 0, 0, size, size);
					const pixels = ctx.getImageData(0, 0, size, size).data;
					// The white shirt and blue denim stand out from the dark grey
					// paper. Take a median over ten rows to ignore seams.
					const edge = (y, side) => {
						const values = [];
						for (let row = y; row < y + 10; row++) {
							let x = 200 + side * 65;
							while (x !== 200) {
								const p = (row * size + x) * 4;
								if (pixels[p] > 120 || pixels[p + 2] - pixels[p + 1] > 12) break;
								x -= side;
							}
							values.push(x);
						}
						return values.sort((a, b) => a - b)[5];
					};
					return { chest: edge(124, -1), seat: edge(193, 1), front: edge(199, -1) };
				};
				draw(0);
				while (!complete(device)) await new Promise(requestAnimationFrame);
				sample(0);
				profiles.push(options.map(sample));
			}
			return profiles;
		} finally {
			stage?.free();
			canvas.remove();
		}
	}, { starters, everyday, options });
	for (const [base, shallow, deep, flat, full, reset] of profiles) {
		assert.ok(shallow.seat < base.seat && base.seat < deep.seat, 'seat changes rear projection');
		assert.ok(flat.chest > base.chest && base.chest > full.chest, 'chest changes front projection');
		for (const v of [shallow, deep]) {
			assert.equal(v.front, base.front);
			assert.equal(v.chest, base.chest);
		}
		for (const v of [flat, full]) assert.equal(v.seat, base.seat);
		assert.deepEqual(reset, base);
	}
}

// Names of movements can all be right while a face does nothing. Look at the pixels of one: a
// mood and a word have to change it, and both have to leave it as it was.
async function expectFaces(page, { starters, everyday }) {
	const moved = await page.evaluate(async ({ starters, everyday }) => {
		const size = 400;
		const canvas = document.createElement('canvas');
		canvas.style.cssText = 'position:fixed;left:-500px;top:0;width:400px;height:400px';
		document.body.append(canvas);
		let stage;
		try {
			stage = await window.mobpit.renderer.fittingRoom(canvas, true);
			const { complete } = await import('/src/mobpit/pipelines.ts');
			const { device } = canvas.getContext('webgpu').getConfiguration();
			const ctx = new OffscreenCanvas(size, size).getContext('2d', { willReadFrequently: true });
			const moved = [];
			for (const look of starters) {
				const draw = (seconds = 0) => {
					for (let t = 0; t <= seconds; t += 0.05) stage.draw(look, everyday, 0, 1, 0, 50, 0, 0, 0, 0, 0, 0);
				};
				const pixels = () => {
					ctx.drawImage(canvas, 0, 0, size, size);
					// Around the mouth. Someone left alone also gets finer hair.
					return ctx.getImageData(160, 210, 80, 70).data;
				};
				draw();
				while (!complete(device)) await new Promise(requestAnimationFrame);
				draw(3);
				const rest = pixels();
				const change = () => {
					const now = pixels();
					let sum = 0;
					for (let i = 0; i < now.length; i++) sum += Math.abs(now[i] - rest[i]) > 24;
					return sum;
				};
				const faces = {};
				stage.feel(1, 0);
				draw(2);
				faces.joy = change();
				stage.feel(0, 0);
				draw(4);
				faces.calm = change();
				stage.say('[AA AA AA AA]');
				draw(0.35);
				faces.word = change();
				draw(3);
				faces.silent = change();
				moved.push(faces);
			}
			return moved;
		} finally {
			stage?.free();
			canvas.remove();
		}
	}, { starters, everyday });
	for (const { joy, calm, word, silent } of moved) {
		assert.ok(joy > 2000 && word > 1500, JSON.stringify(moved));
		// Breath holds somewhere else each time, which moves the edges of the lips a little.
		assert.ok(calm < joy / 3 && silent < word / 3, JSON.stringify(moved));
	}
}

async function expectSelection(page, { look, gear, physique = 0 }) {
	await page.waitForFunction(([look, gear, physique]) => {
		const { client, renderer } = window.mobpit;
		const peer = client.render().find(e => e.kind === 1 && e.fields.name === 'Kael')?.fields;
		return peer?.look === look && peer?.gear === gear && peer?.physique === physique && renderer.avatarStats()[2] === 1 + (look & 1);
	}, [look, gear, physique]);
}

function observeFitting() {
	const frame = window.requestAnimationFrame;
	const held = [];
	window.requestAnimationFrame = callback => frame(now => {
		if (window.holdFrames) held.push(callback);
		else callback(now);
	});
	window.resumeFrames = () => {
		window.holdFrames = false;
		for (const callback of held.splice(0)) frame(callback);
	};
	// SwiftShader translates a material synchronously per pipeline. Count
	// translations per canvas so a warm shader cache can't hide a new one.
	const shaders = new WeakMap(), counts = new WeakMap(), worlds = new Map();
	const gpu = GPUDevice.prototype;
	const compile = gpu.createShaderModule, build = gpu.createRenderPipeline;
	gpu.createShaderModule = function (descriptor) {
		const module = compile.call(this, descriptor);
		if (descriptor.code.includes('fn vesper_fibers(')) shaders.set(module, 'fibers');
		if (descriptor.code.includes('fn diffuse_light(s:VertexOut,n:vec3f)')) shaders.set(module, 'albedo');
		return module;
	};
	gpu.createRenderPipeline = function (descriptor) {
		const shader = shaders.get(descriptor.fragment?.module);
		if (shader) {
			const programs = counts.get(this) ?? { fibers: 0, albedo: 0 };
			programs[shader]++;
			counts.set(this, programs);
		}
		if (shader === 'albedo') {
			const { module } = descriptor.fragment, layouts = worlds.get(module) ?? new Set();
			worlds.set(module, layouts.add(JSON.stringify(descriptor.vertex.buffers)));
		}
		return build.call(this, descriptor);
	};
	// Of each compact module, the vertex layouts it was translated for.
	window.compactLayouts = () => [...worlds.values()].map(layouts => [...layouts]);
	window.wardrobePipelines = canvas => counts.get(canvas.getContext('webgpu').getConfiguration().device);
}

async function software(page) {
	await compactAdapter(page);
	await page.addInitScript(observeFitting);
}

test('the fitting room draws and saves while the world is waiting for its GPU queue', { timeout: 120_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await openPit(h, 'webgpu', 'Fitting', 'pit.0.0', {}, software);
		await page.waitForFunction(() => window.mobpit.pit.arrival.snapshot()?.status === 'playable');
		// Hold each completion separately. Both canvases still submit their
		// real GPU work, including on hardware adapters.
		await page.evaluate(() => {
			const hold = (device, name) => {
				const submitted = device.queue.onSubmittedWorkDone.bind(device.queue);
				device.queue.onSubmittedWorkDone = () => {
					device.queue.onSubmittedWorkDone = submitted;
					const done = submitted();
					return new Promise(resolve => { window[name] = () => resolve(done); });
				};
			};
			hold(document.querySelector('#stage').getContext('webgpu').getConfiguration().device, 'finishWorldFrame');
			const preview = document.querySelector('dialog.vr canvas').getContext('webgpu');
			const configured = preview.getConfiguration.bind(preview);
			preview.getConfiguration = () => {
				const config = configured();
				if (config) {
					preview.getConfiguration = configured;
					hold(config.device, 'finishPortrait');
				}
				return config;
			};
		});
		await page.waitForFunction(() => !!window.finishWorldFrame);
		await page.locator('.vr-launch').click();
		await page.locator('dialog.vr canvas[data-rendered]').waitFor();
		await page.waitForFunction(() => !!window.finishPortrait);
		// A software compositor can withhold animation callbacks while it
		// presents. The two fitting inputs must still reach the room.
		await page.evaluate(() => {
			window.holdFrames = true;
		});
		await page.getByRole('button', { name: 'Equipment', exact: true }).press('Enter');
		await page.getByRole('button', { name: 'Training', exact: true }).press('Enter');
		await page.locator('dialog.vr [data-op=save]').press('Enter');
		await page.waitForFunction(() => window.mobpit.pit.me()?.fields.gear === 22 &&
			!document.querySelector('dialog.vr[open]'), null, { polling: 50, timeout: 9000 });
		// Closing the dialog releases the controls. Keep sending input while
		// the last portrait is pending, without submitting another world draw.
		const frame = await page.evaluate(() => {
			const { client, renderer } = window.mobpit;
			window.inputs = 0;
			const send = client.sendInput.bind(client);
			client.sendInput = input => { window.inputs++; return send(input); };
			window.finishWorldFrame();
			return renderer.info();
		});
		await page.waitForFunction(() => window.inputs >= 4, null, { polling: 50, timeout: 5000 });
		assert.equal(await page.evaluate(() => window.mobpit.renderer.info()), frame);
		await page.evaluate(() => {
			window.resumeFrames();
			window.finishPortrait();
		});
		await page.waitForFunction(before => window.mobpit.renderer.info() !== before, frame);
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});

test('on a software adapter animals wear the players\' shader without translating it again', { timeout: 120_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await openPit(h, 'webgpu', 'Herder', 'pit.0.0', { world: 'habitats', wildlife: 'horse' }, software);
		await page.waitForFunction(() => {
			const [models, , drawn] = window.mobpit?.renderer?.faunaStats() ?? [];
			return models > 0 && drawn > 0 && window.mobpit.pit.arrival.snapshot()?.status === 'playable';
		});
		const layouts = await page.evaluate(() => window.compactLayouts());
		assert.deepEqual(layouts.map(l => l.length), [1], JSON.stringify(layouts, null, 1));
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});

test('a software adapter draws the creator first and starts terrain after saving', { timeout: 120_000 }, async () => {
	const h = await startBrowserPit();
	try {
		// Exercise software scheduling on real WebGPU canvases even in
		// hardware browser runs. Delay only the portrait completion signal.
		// Animals with a picture on their coat have a material of their own.
		const { page, errors } = await openPit(h, 'webgpu', 'Creator', 'pit.0.0',
			{ creator: 1, world: 'habitats', wildlife: 0 }, software);
		const panel = page.locator('dialog.vr');
		await panel.locator('canvas[data-rendered]').waitFor();
		assert.deepEqual(await panel.locator('canvas').evaluate(canvas => window.wardrobePipelines(canvas)),
			{ fibers: 1, albedo: 0 });
		await panel.locator('canvas').evaluate(canvas => {
			const { queue } = canvas.getContext('webgpu').getConfiguration().device;
			const done = queue.onSubmittedWorkDone.bind(queue);
			queue.onSubmittedWorkDone = () => done().then(() => new Promise(resolve => {
				window.finishPortrait = resolve;
			}));
		});
		await page.waitForFunction(() => !!window.finishPortrait);
		await panel.getByRole('button', { name: 'Lean', exact: true }).click();
		assert.equal(await page.evaluate(() => window.mobpit.renderer.triangles()), 0);
		// A software compositor can stop delivering animation callbacks
		// while the network and input events still run. The save takes
		// multiple commands and the panel closes on the server reply.
		await page.evaluate(() => {
			window.holdFrames = true;
			document.querySelector('dialog.vr [data-op=save]').click();
		});
		await page.waitForFunction(() => !document.querySelector('dialog.vr').open, null,
			{ polling: 50, timeout: 10_000 });
		await page.evaluate(() => window.resumeFrames());
		await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() =>
			requestAnimationFrame(() => requestAnimationFrame(resolve)))));
		assert.equal(await page.evaluate(() => window.mobpit.renderer.triangles()), 0);
		await page.evaluate(() => window.finishPortrait());
		await page.waitForFunction(() => window.mobpit.renderer.triangles() > 0 &&
			window.mobpit.pit.arrival.snapshot()?.status === 'playable');
		// Only the portrait needs the full fabric model. In the world all
		// outfits share a single compact material on a software device.
		assert.deepEqual(await page.locator('#stage').evaluate(canvas => window.wardrobePipelines(canvas)),
			{ fibers: 0, albedo: 1 });
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});

// Pixels as red over green over blue as skin is.
async function skin(page, canvas) {
	const png = (await canvas.screenshot()).toString('base64');
	return page.evaluate(async png => {
		const bytes = Uint8Array.from(atob(png), c => c.charCodeAt(0));
		const image = await createImageBitmap(new Blob([bytes], { type: 'image/png' }));
		const ctx = new OffscreenCanvas(image.width, image.height).getContext('2d');
		ctx.drawImage(image, 0, 0);
		const { data } = ctx.getImageData(0, 0, image.width, image.height);
		let count = 0;
		for (let i = 0; i < data.length; i += 4) {
			const [r, g, b] = data.subarray(i, i + 3);
			if (r > 70 && r > 1.2 * g && g > 1.1 * b) count++;
		}
		return count;
	}, png);
}

test('a software adapter draws the skin of both figures with one program', { timeout: 120_000 }, async t => {
	const h = await startBrowserPit();
	try {
		// A new player's name chooses the figure: here Kael, then Lyra.
		for (const name of ['Kael', 'Creator']) {
			const { page, errors } = await openPit(h, 'webgpu', name, 'pit.0.0',
				{ creator: 1, world: 'habitats' }, software);
			const canvas = page.locator('dialog.vr canvas[data-rendered]');
			await canvas.waitFor();
			assert.deepEqual(await canvas.evaluate(canvas => window.wardrobePipelines(canvas)),
				{ fibers: 1, albedo: 0 }, name);
			const pixels = await skin(page, canvas);
			t.diagnostic(`${pixels} pixels of skin on ${name}`);
			assert.ok(pixels > 3000, `${name} shows ${pixels} pixels of skin`);
			assert.deepEqual(errors, []);
			await page.context().close();
		}
	} finally {
		await h.stop();
	}
});

test('WebGPU fitting stays private, rejects locked equipment and replicates the saved character', { timeout: 180_000 }, async () => {
	const h = await startBrowserPit();
	try {
		// Hold the first ticket past the neighbour watch refresh. A fresh
		// guest must still own the same character after the page reloads.
		let newGuests = 0;
		const slowJoin = async page => {
			page.on('request', r => {
				if (r.url().endsWith('/dev/ticket') && !r.postDataJSON().guest) newGuests++;
			});
			await page.route('**/dev/ticket', async route => {
				const response = await route.fetch();
				await page.waitForTimeout(1150);
				await route.fulfill({ response });
			}, { times: 1 });
		};
		const [{ page, errors }, peer] = await Promise.all([
			openPit(h, 'webgpu', 'Kael', 'pit.0.0', { creator: 1, world: 'habitats', camera: 'close' }, slowJoin),
			openPit(h, 'webgpu', 'Lyra', 'pit.0.0')
		]);
		const panel = page.locator('dialog.vr');
		const op = key => panel.locator('[data-op=' + key + ']');
		const pick = (field, i) => panel.locator('[data-field=' + field + '] [data-value="' + i + '"]').click();
		await panel.locator('canvas[data-rendered]').waitFor();
		await peer.page.keyboard.press('KeyK');
		const catalog = await page.evaluate(() => JSON.parse(window.mobpit.renderer.wardrobeCatalog()));
		const preset = presets(catalog);
		await expectIndependentProfiles(page, catalog);
		await expectFaces(page, catalog);
		assert.equal(await panel.locator('[data-field=height] output').textContent(), '182 cm');
		assert.equal(await panel.locator('[data-field=hair] button').count(), 16);
		const initial = { look: catalog.starters[0], gear: preset.Everyday };
		await expectSelection(peer.page, initial);
		const light = panel.getByLabel('Preview lighting');
		const sample = panel.getByLabel('Preview condition');
		await light.selectOption('2');
		await sample.selectOption('1');
		await op('zoom').click();
		await sample.selectOption('2');
		await light.selectOption('1');
		await light.selectOption('3');
		await expectSelection(peer.page, initial);
		const worn = await peer.page.evaluate(() =>
			window.mobpit.client.render().find(e => e.kind === 1 && e.fields.name === 'Kael').fields);
		assert.equal(worn.wear, 0);
		assert.equal(worn.condition & 0xffff, 0);
		await op('zoom').click();
		// Nobody else sees the face that is tried on, and a line can have a U in it.
		const mood = panel.getByRole('button', { name: 'Anger' });
		await mood.click();
		assert.equal(await mood.getAttribute('aria-pressed'), 'true');
		await panel.getByLabel('A line to say').fill('');
		await panel.getByLabel('A line to say').pressSequentially('You too');
		await panel.getByRole('button', { name: 'Say' }).click();
		await mood.click();
		assert.equal(await mood.getAttribute('aria-pressed'), 'false');
		await expectSelection(peer.page, initial);
		const field = key => catalog.features.find(f => f.key === key);
		const look = choose(choose(choose(initial.look, field('frame'), 1), field('beard'), 0), field('hair'), 4);
		const edited = { look: choose(look, field('nose'), 7), gear: preset.Training };

		await pick('frame', 1);
		assert.equal(await panel.locator('[data-field=height] output').textContent(), '170 cm');
		await pick('hair', 2);
		await pick('hair', 5);
		await pick('hair', 4);
		await panel.locator('[data-field=nose] input').press('End');
		await op('kit').click();
		assert.equal(await panel.locator('[data-preset]').count(), 20);
		const sheet = key => panel.locator(key).first().evaluate(el => getComputedStyle(el, '::before').backgroundImage);
		assert.notEqual(await sheet('[data-preset]'), await sheet('[data-field=hair] button'));
		await panel.locator('[data-preset=Ranger]').click();
		assert.equal(await op('save').isDisabled(), true);
		assert.match(await panel.locator('.vr-status').textContent(), /Not yours yet: .+ find it in an arena/);
		await op('guard').click();
		await op('fly').click();
		await expectSelection(peer.page, initial);
		// Bypass the disabled button with the actual wire command. The room
		// must enforce ownership independently of the editor.
		const result = await page.evaluate(frame => new Promise(resolve => {
			const { pit, client } = window.mobpit;
			pit.on('wardrobe', e => resolve(e));
			client.sendInput(frame);
		}), wardrobeFrame({ look: edited.look, gear: preset.Ranger }, true));
		assert.deepEqual([result.status, result.gear, result.revision], ['locked', initial.gear, 0]);

		await panel.locator('[data-preset=Training]').click();
		await op('save').click();
		await panel.waitFor({ state: 'hidden' });
		await expectSelection(peer.page, edited);
		await page.waitForFunction(({ look, gear }) => {
			const me = window.mobpit.pit.me()?.fields;
			return me?.look === look && me?.gear === gear && !(me.travel & 16);
		}, edited);

		await page.keyboard.press('KeyU');
		assert.equal(await light.inputValue(), '0');
		assert.equal(await sample.inputValue(), '0');
		await panel.locator('[data-preset=Everyday]').click();
		await page.keyboard.press('Escape');
		await panel.waitFor({ state: 'hidden' });
		await expectSelection(peer.page, edited);
		const principal = await page.evaluate(() => window.mobpit.api.last.principal);
		await page.reload();
		await panel.locator('canvas[data-rendered]').waitFor();
		assert.equal(await page.evaluate(() => window.mobpit.api.last.principal), principal);
		assert.equal(newGuests, 1);
		assert.equal(await panel.locator('[data-field=hair] [aria-pressed=true]').textContent(), 'Ponytail');
		assert.equal(await panel.locator('[data-field=nose] input').inputValue(), '7');
		await op('kit').click();
		assert.equal(await panel.locator('[data-preset=Training]').getAttribute('aria-pressed'), 'true');
		// The second haircut bank, the signed shape channels and the high
		// gear bits must all survive a preset switch and a real save.
		await op('features').click();
		const measure = key => panel.locator('[data-field=' + key + '] input');
		const body = key => catalog.physique.find(f => f.key === key);
		const slot = key => catalog.slots.find(f => f.key === key);
		await panel.locator('[data-figure=Lean]').click();
		await op('side').click();
		assert.equal(await measure('seat').inputValue(), '-7');
		await panel.locator('[data-clear=seat]').click();
		assert.equal(await measure('seat').inputValue(), '0');
		assert.equal(await measure('chest').inputValue(), '-6');
		await measure('seat').press('Home');
		await measure('chest').press('End');
		assert.equal(await measure('seat').inputValue(), '-8');
		assert.equal(await measure('hipWidth').inputValue(), '-5');
		await op('back').click();
		await op('front').click();
		await panel.locator('[data-jump=groom]').click();
		await pick('hair', 14);
		await op('kit').click();
		await panel.locator('[data-preset=Rider]').click();
		assert.equal(await op('save').isDisabled(), false);
		await pick('shell', 7);
		await panel.locator('[data-jump=footwear]').click();
		await pick('feet', 5);
		assert.equal(await op('boots').getAttribute('aria-pressed'), 'true');
		await expectSelection(peer.page, edited);
		const { Lean } = figures(catalog);
		const changed = cutHair({
			look: choose(edited.look, field('build'), Lean.build),
			gear: choose(choose(preset.Rider, slot('shell'), 7), slot('feet'), 5),
			physique: sculpt(sculpt(Lean.physique, body('seat'), -8), body('chest'), 7)
		}, field('hair'), catalog, 14);
		await op('save').click();
		await panel.waitFor({ state: 'hidden' });
		await expectSelection(peer.page, changed);
		await page.keyboard.press('KeyU');
		await op('features').click();
		await op('neutral').click();
		assert.equal(await measure('seat').inputValue(), '0');
		await op('cancel').click();
		await panel.waitFor({ state: 'hidden' });
		await expectSelection(peer.page, changed);
		await page.reload();
		await panel.locator('canvas[data-rendered]').waitFor();
		assert.equal(await measure('seat').inputValue(), '-8');
		assert.equal(await measure('chest').inputValue(), '7');
		assert.equal(await panel.locator('[data-field=hair] [aria-pressed=true]').textContent(), 'Space buns');
		await op('kit').click();
		assert.equal(await panel.locator('[data-field=feet] [aria-pressed=true]').textContent(), 'Work boots');
		assert.equal(await panel.locator('[data-field=shell] [aria-pressed=true]').getAttribute('data-value'), '7');
		assert.equal(await page.evaluate(() => window.mobpit.api.last.principal), principal);
		assert.equal(newGuests, 1);
		await page.setViewportSize({ width: 390, height: 844 });
		await page.waitForFunction(() => {
			const canvas = document.querySelector('dialog.vr canvas');
			return Math.abs(canvas.width / canvas.height - canvas.clientWidth / canvas.clientHeight) < .01;
		});
		assert.equal(await panel.evaluate(el => el.scrollWidth > el.clientWidth), false);
		assert.deepEqual([...errors, ...peer.errors], []);
	} finally {
		await h.stop();
	}
});
