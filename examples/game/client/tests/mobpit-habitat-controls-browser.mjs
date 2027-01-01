/** Local world controls exercise the live WASM renderer and the actual audio guest. */
import { audioProbe } from './helpers/audio-probe.mjs';
import assert from 'node:assert/strict';
import test from 'node:test';
import { compactAdapter, openPit, startBrowserPit } from './helpers/webgpu-browser.mjs';

const control = (page, name) => page.locator(`#habitat-controls [name="${name}"]`);
const panel = page => page.locator('#habitat-controls');

async function setRange(input, value) {
	// A range's numeric value is quantized by the browser. Dispatch the same
	// input/change sequence as a completed slider gesture.
	await input.evaluate((element, next) => {
		element.value = String(next);
		element.dispatchEvent(new Event('input', { bubbles: true }));
		element.dispatchEvent(new Event('change', { bubbles: true }));
	}, value);
}

async function rendererCalls(page) {
	// Observe successful calls through the WASM prototype, including calls
	// made by a replacement renderer. Do not stub the underlying methods.
	await page.evaluate(() => {
		window.habitatCalls = {};
		const proto = Object.getPrototypeOf(window.mobpit.renderer);
		for (const name of ['setDaylight', 'setOcean', 'setPlanting', 'setFire', 'setFinish', 'setReducedMotion', 'setClouds', 'setCloudProfile', 'setGrass']) {
			const original = proto[name];
			if (!original) throw new Error(`Missing renderer method ${name}`);
			proto[name] = function (...args) {
				const result = original.apply(this, args);
				const recorded = name === 'setFinish' ? [args[0], args[1], args[2].byteLength]
					: name === 'setCloudProfile' ? [Array.from(args[0])] : args;
				window.habitatCalls[name] = { count: (window.habitatCalls[name]?.count ?? 0) + 1, args: recorded, result };
				return result;
			};
		}
	});
}

const calls = page => page.evaluate(() => window.habitatCalls);
const params = page => new URL(page.url()).searchParams;
const cloudFields = ['cloud-bearing', 'cloud-spacing', 'cloud-density', 'cloud-height', 'cloud-wisps'];
const cloudValues = [105, 780, 0.72, 1.17, 0.44];
const grassValues = { grass: 'lush', grassForm: 'oat', grassHeight: '1.25', grassWind: '0.35', grassTouch: '0' };

async function grassControls(page, values) {
	for (const name of ['grass', 'grassForm', 'grassHeight', 'grassWind']) {
		assert.equal(await control(page, name).inputValue(), values[name], name);
	}
	assert.equal(await control(page, 'grassTouch').isChecked(), values.grassTouch === '1');
	for (const [name, value] of Object.entries(values)) assert.equal(params(page).get(name), value, name);
}

async function cloudProfileApplied(page, values) {
	const recorded = (await calls(page)).setCloudProfile.args[0];
	assert.equal(recorded.length, values.length);
	for (const [i, v] of values.entries()) assert.ok(Math.abs(recorded[i] - v) < 0.00001);
}

async function cloudSliders(page, values) {
	for (const [i, name] of cloudFields.entries()) {
		assert.ok(Math.abs(Number(await control(page, name).inputValue()) - values[i]) < 0.001);
	}
}


async function finishApplied(page, id) {
	await page.waitForFunction(next => document.querySelector('#habitat-controls [name=finish]')?.dataset.applied === next, id);
	assert.equal(await control(page, 'finish').inputValue(), id);
}

async function audioRunning(page, contexts) {
	await page.waitForFunction(count => window.habitatAudio.length === count && window.habitatAudio.at(-1).context.state === 'running' && window.habitatAudioRms() > 0.0005,
		contexts, { polling: 100, timeout: 15_000 });
	assert.equal(await control(page, 'sound').isChecked(), true);
	assert.equal(await page.locator('#habitat-audio-status').textContent(), '');
}

test('graphics quality applies in place, survives a new visit and yields to a shared link', { timeout: 180_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await openPit(h, 'webgpu', 'Graphics', 'pit.2.-7',
			{ world: 'habitats', controls: '1' }, p => p.setDefaultTimeout(90_000), { viewport: { width: 864, height: 540 } });
		const picker = panel(page).getByRole('combobox', { name: 'Graphics quality' });
		const ready = () => page.waitForFunction(() => window.mobpit?.pit?.arrival.snapshot()?.status === 'playable');
		await ready();
		// In the walking view the player's feet reach the bottom of the
		// screen, slightly left of centre. Keep the shortcuts clear of them.
		const shortcuts = page.locator('.habitat-guide');
		assert.equal(await shortcuts.isVisible(), false);
		await page.setViewportSize({ width: 1280, height: 720 });
		await shortcuts.waitFor({ state: 'visible' });
		assert.ok(await shortcuts.locator('kbd').evaluateAll(keys => keys.length > 0 && keys.every(key => {
			const { left, right, width } = key.getBoundingClientRect();
			return width > 0 && left >= innerWidth / 2 && right <= innerWidth;
		})));
		assert.equal(await picker.inputValue(), 'auto');
		await page.locator('#play-tab').click();
		const camera = control(page, 'camera');
		assert.equal(await camera.inputValue(), 'exploration');
		for (const [preset, radius] of [['combat', 5.6], ['overview', 12.8], ['exploration', 2.85]]) {
			await camera.selectOption(preset);
			await page.waitForFunction(r => Math.abs(window.mobpit.renderer.cameraState()[2] - r) < .01, radius);
			assert.equal(await page.evaluate(() => window.mobpit.renderer.cameraPreset()), preset);
			assert.equal(params(page).get('camera'), preset);
		}
		// Starting at the walking radius still leaves room for deliberate
		// close-ups. A wheel gesture owns the radius until reselecting a preset.
		const wheel = deltaY => page.locator('#stage').evaluate((canvas, deltaY) =>
			canvas.dispatchEvent(new WheelEvent('wheel', { deltaY, cancelable: true })), deltaY);
		await wheel(-260);
		await page.waitForFunction(() => window.mobpit.renderer.cameraState()[2] < 2.25 && window.mobpit.renderer.captureCamera()[15] === 3);
		await wheel(400);
		await page.waitForFunction(() => window.mobpit.renderer.cameraState()[2] > 2.9);
		await camera.selectOption('combat');
		await camera.selectOption('exploration');
		await page.waitForFunction(() => Math.abs(window.mobpit.renderer.cameraState()[2] - 2.85) < .01 && window.mobpit.renderer.captureCamera()[15] === 1);
		const original = new URL(page.url());
		const renderer = await page.evaluateHandle(() => window.mobpit.renderer);
		for (const [choice, tier] of [['low', 0], ['medium', 1], ['high', 2], ['ultra', 3], ['auto', null], ['low', 0]]) {
			await picker.selectOption(choice);
			if (tier !== null) await page.waitForFunction(t => window.mobpit.renderer.filmStats()[0] === t, tier);
			assert.ok(await page.evaluate(r => r === window.mobpit.renderer, renderer));
			const expected = new URL(original);
			expected.searchParams.set('quality', choice);
			assert.equal(page.url(), expected.href);
		}
		await page.goto(original.href);
		await ready();
		assert.equal(await picker.inputValue(), 'low');
		assert.equal(await page.evaluate(() => window.mobpit.renderer.filmStats()[0]), 0);
		original.searchParams.set('quality', 'medium');
		await page.goto(original.href);
		await ready();
		assert.equal(await picker.inputValue(), 'medium');
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});

test('compact Auto can compile full graphics quality during the same game session', { timeout: 240_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await openPit(h, 'webgpu', 'CompactGraphics', 'pit.2.-7',
			{ world: 'habitats', weather: 'storm', flashes: '0', hour: '12' }, async p => {
				p.setDefaultTimeout(90_000);
				await compactAdapter(p);
			}, { viewport: { width: 864, height: 540 } });
		const picker = panel(page).getByRole('combobox', { name: 'Graphics quality' });
		const ready = () => page.waitForFunction(() => window.mobpit?.pit?.arrival.snapshot()?.status === 'playable');
		const budgets = (tier, mask) => page.waitForFunction(({ tier, mask }) => {
			const film = window.mobpit.renderer.filmStats();
			return film.slice(0, 4).every(value => value === tier) && film[13] === mask && film[14] === 0;
		}, { tier, mask });
		await ready();
		await page.keyboard.press('KeyB');
		assert.equal(await picker.inputValue(), 'auto');
		await budgets(0, 0);
		const original = new URL(page.url());
		const session = await page.evaluateHandle(() => ({
			renderer: window.mobpit.renderer,
			client: window.mobpit.client,
			device: document.querySelector('#stage').getContext('webgpu').getConfiguration().device
		}));
		for (const [choice, tier] of [['high', 2], ['ultra', 3]]) {
			await picker.selectOption(choice);
			await budgets(tier, 7);
			assert.ok(await page.evaluate(s => s.renderer === window.mobpit.renderer && s.client === window.mobpit.client &&
				s.device === document.querySelector('#stage').getContext('webgpu').getConfiguration().device, session));
			const expected = new URL(original);
			expected.searchParams.set('quality', choice);
			assert.equal(page.url(), expected.href);
		}
		await page.goto(original.href);
		await ready();
		await page.keyboard.press('KeyB');
		assert.equal(await picker.inputValue(), 'ultra');
		await budgets(3, 7);
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});

test('world panel controls the real renderer and restores the last successful material', { timeout: 120_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await openPit(h, 'webgpu', 'WorldAuthor', 'pit.-1.-2', {
			world: 'habitats', controls: '1', weather: 'clear', flashes: '0', hour: '12'
		});
		await page.waitForFunction(() => window.mobpit.renderer.habitatRooms() > 0);
		await rendererCalls(page);
		assert.ok(await panel(page).isVisible());
		assert.equal(await page.locator('.habitat-compass').getAttribute('aria-expanded'), 'true');
		await page.keyboard.press('Escape');
		assert.equal(await panel(page).isVisible(), false);
		await page.keyboard.press('KeyB');
		assert.ok(await panel(page).isVisible());

		const slider = panel(page).getByRole('slider', { name: /shared water forecast/ });
		await page.waitForFunction(() => document.querySelector('.basin-line')?.getAttribute('d')?.length > 80);
		const before = new URL(page.url()).search;
		await slider.focus();
		await page.keyboard.press('End');
		assert.match(await slider.getAttribute('aria-valuetext'), /^\+3:00, /);
		assert.equal(new URL(page.url()).search, before);
		assert.equal((await calls(page)).setDaylight, undefined);
		assert.equal((await calls(page)).setOcean, undefined);
		await slider.press('Home');
		assert.match(await slider.getAttribute('aria-valuetext'), /^Now, /);
		await control(page, 'rate').selectOption('60');
		await page.waitForFunction(() => window.mobpit.renderer.solarHour() > 12.01);
		await setRange(page.locator('#habitat-hour'), 9.5);
		assert.equal(await control(page, 'rate').inputValue(), '0');
		await control(page, 'season').selectOption('autumn');
		await page.waitForFunction(() => Math.abs(window.mobpit.renderer.solarHour() - 9.5) < 0.02);
		assert.deepEqual((await calls(page)).setDaylight.args.slice(1), [0.5, 0, false]);
		assert.equal(await page.locator('#habitat-hour').getAttribute('aria-valuetext'), '09:30');

		await control(page, 'weather').selectOption('snow');
		await page.waitForFunction(() => window.mobpit.renderer.landscapeStats()[2] > 0.7);
		assert.match(await page.locator('.habitat-weather').textContent(), /snow · Local/);
		await control(page, 'sea').selectOption('squall');
		const cloudDetail = panel(page).locator('.habitat-clouds');
		await cloudDetail.locator('summary').click();
		assert.match(await cloudDetail.locator('.cloud-hint').textContent(), /Choose a cloud formation/);
		await control(page, 'clouds').selectOption('anvil');
		const cloudPreset = await page.evaluate(() => Array.from(window.mobpit.renderer.cloudProfile(1)));
		assert.equal(cloudPreset.length, cloudFields.length);
		for (const [i, name] of cloudFields.entries()) {
			assert.ok(Math.abs(Number(await control(page, name).inputValue()) - cloudPreset[i]) <= (i < 2 ? 0.51 : 0.0051));
			await setRange(control(page, name), cloudValues[i]);
		}
		await cloudProfileApplied(page, cloudValues);
		assert.deepEqual((await calls(page)).setClouds.args, [1]);
		assert.equal(params(page).get('cloudProfile'), cloudValues.join(','));
		await cloudDetail.getByRole('button', { name: 'Reset shape' }).click();
		await cloudProfileApplied(page, []);
		assert.equal(params(page).has('cloudProfile'), false);
		for (const [i, name] of cloudFields.entries()) await setRange(control(page, name), cloudValues[i]);
		await cloudDetail.locator('summary').click();
		await page.locator('.habitat-shore summary').click();
		for (const [name, value] of [['foam', 1.65], ['lifetime', 0.55], ['wash', 2.2], ['drainage', 0.8]]) {
			await setRange(control(page, name), value);
			assert.ok(Math.abs(Number(await control(page, name).inputValue()) - value) < 0.001);
		}
		const ocean = (await calls(page)).setOcean.args;
		assert.equal(ocean[0], 2);
		for (const [actual, wanted] of ocean.slice(1).map((v, i) => [v, [1.65, 0.55, 2.2, 0.8][i]])) assert.ok(Math.abs(actual - wanted) < 0.001);

		await panel(page).getByRole('tab', { name: 'Land' }).click();
		await panel(page).getByText(/^Grass fields/).click();
		assert.equal(await control(page, 'grass').inputValue(), 'normal');
		const variety = panel(page).getByRole('combobox', { name: 'Variety' });
		assert.equal(await variety.inputValue(), 'local');
		assert.deepEqual(await variety.locator('option').allTextContents(), ['Local mix', 'Meadow rye', 'Fine fescue', 'Woodland oats']);
		await control(page, 'grass').selectOption('lush');
		await variety.selectOption('rye');
		assert.equal((await calls(page)).setGrass.args[4], 1);
		await page.waitForFunction(() => window.mobpit.renderer.grassStats()[4] > 0);
		const grass = await page.evaluate(() => ({
			stats: Array.from(window.mobpit.renderer.grassStats()),
			total: window.mobpit.renderer.triangles(),
		}));
		assert.equal(grass.stats.length, 8);
		assert.ok(grass.stats[4] > 0 && grass.stats[4] <= grass.total, 'submitted grass triangles are included in the total');
		assert.ok(grass.stats[5] >= 1 && grass.stats[5] <= 5, 'grass uses a bounded number of draws');
		await control(page, 'grass').selectOption('off');
		await page.waitForFunction(() => window.mobpit.renderer.grassStats().every(count => count === 0));
		assert.equal(await variety.isDisabled(), true);
		assert.equal(await variety.inputValue(), 'rye');
		assert.equal(params(page).get('grassForm'), 'rye');
		assert.equal(await control(page, 'grassHeight').isDisabled(), true);
		assert.equal(await control(page, 'grassWind').isDisabled(), true);
		assert.equal(await control(page, 'grassTouch').isDisabled(), true);
		assert.equal(params(page).get('grass'), 'off');
		await control(page, 'grass').selectOption('lush');
		assert.equal(await variety.isEnabled(), true);
		await variety.selectOption('fescue');
		assert.equal((await calls(page)).setGrass.args[4], 2);
		await variety.selectOption('oat');
		await setRange(control(page, 'grassHeight'), 1.25);
		await setRange(control(page, 'grassWind'), 0.35);
		await control(page, 'grassTouch').uncheck();
		assert.deepEqual((await calls(page)).setGrass.args, [3, 1.25, 0.35, false, 3]);
		await grassControls(page, grassValues);
		await panel(page).getByText(/^Grass fields/).click();

		await control(page, 'plants').selectOption('cottage');
		assert.deepEqual((await calls(page)).setPlanting.args, ['cottage']);
		assert.equal((await calls(page)).setPlanting.result, true);
		await control(page, 'fire').selectOption('forge');
		const palette = await control(page, 'palette').locator('option:not([value=auto])').first().getAttribute('value');
		assert.ok(palette);
		await control(page, 'palette').selectOption(palette);
		assert.deepEqual((await calls(page)).setFire.args, ['forge', palette, true]);
		assert.equal((await calls(page)).setFire.result, true);
		await control(page, 'fire').selectOption('off');
		assert.deepEqual((await calls(page)).setFire.args, ['brazier', palette, false]);

		await page.waitForFunction(() => !document.querySelector('#habitat-controls [name=finish]').disabled);
		assert.equal(await control(page, 'finish').locator('option').count(), 25);
		const textureUploads = await page.evaluate(() => window.mobpit.renderer.surfaceStats()[1]);
		await control(page, 'finish').selectOption('marble');
		await finishApplied(page, 'marble');
		const material = (await calls(page)).setFinish.args;
		assert.equal(material[0], 'marble');
		assert.ok(material[1] >= 16 && material[2] === 12 * material[1] ** 2);
		await page.waitForFunction(before => window.mobpit.renderer.surfaceStats()[1] >= before + 3, textureUploads);

		// A late response from a superseded selection must never overwrite
		// the newer finish. Gate one response without a timing-dependent sleep.
		let release;
		const gate = new Promise(resolve => { release = resolve; });
		const delayed = '**/mobpit-renderer/materials/hammer.rgba';
		await page.route(delayed, async route => {
			await gate;
			await route.continue().catch(() => {});
		});
		try {
			const intercepted = page.waitForRequest(request => request.url().endsWith('/hammer.rgba'));
			await control(page, 'finish').selectOption('hammer');
			await intercepted;
			await control(page, 'finish').selectOption('brass');
			await finishApplied(page, 'brass');
		} finally {
			release();
			await page.unroute(delayed);
		}
		assert.equal((await calls(page)).setFinish.args[0], 'brass');
		assert.equal(params(page).get('finish'), 'brass');

		// Reject an incomplete texture before the native renderer receives it.
		const broken = '**/mobpit-renderer/materials/oxide.rgba';
		await page.route(broken, route => route.fulfill({ status: 200, body: Buffer.alloc(8) }));
		const prior = (await calls(page)).setFinish.count;
		await control(page, 'finish').selectOption('oxide');
		await page.waitForFunction(() => document.querySelector('#habitat-finish-status')?.textContent?.includes('Kept the previous material'));
		assert.equal(await control(page, 'finish').inputValue(), 'brass');
		assert.equal(await control(page, 'finish').getAttribute('data-applied'), 'brass');
		assert.equal((await calls(page)).setFinish.count, prior);
		assert.equal(params(page).get('finish'), 'brass');

		const beforeCloudRemount = (await calls(page)).setCloudProfile.count;
		const beforeGrassRemount = (await calls(page)).setGrass.count;
		await page.evaluate(() => window.mobpit.remountRenderer());
		await page.waitForFunction(() => window.mobpit.renderer.habitatRooms() > 0);
		await page.waitForFunction(count => window.habitatCalls.setCloudProfile.count > count, beforeCloudRemount);
		assert.ok((await calls(page)).setCloudProfile.count > beforeCloudRemount);
		await page.waitForFunction(count => window.habitatCalls.setGrass.count > count, beforeGrassRemount);
		assert.deepEqual((await calls(page)).setGrass.args, [3, 1.25, 0.35, false, 3]);
		await grassControls(page, grassValues);
		await page.waitForFunction(() => window.mobpit.renderer.grassStats()[4] > 0);
		await cloudProfileApplied(page, cloudValues);
		await cloudSliders(page, cloudValues);
		assert.equal(params(page).get('cloudProfile'), cloudValues.join(','));
		await finishApplied(page, 'brass');
		await page.unroute(broken);
		assert.ok((await calls(page)).setFinish.count > prior);
		assert.equal((await calls(page)).setFinish.args[0], 'brass');
		await page.waitForFunction(() => window.mobpit.renderer.landscapeStats()[2] > 0.7);
		assert.ok(Math.abs(await page.evaluate(() => window.mobpit.renderer.solarHour()) - 9.5) < 0.02);
		for (const [name, value] of [['plants', 'cottage'], ['sea', 'squall'], ['season', 'autumn'], ['fire', 'off'], ['palette', palette], ['foam', '1.65']]) {
			assert.equal(await control(page, name).inputValue(), value);
			assert.equal(params(page).get(name), value);
		}
		assert.deepEqual((await calls(page)).setPlanting.args, ['cottage']);
		assert.deepEqual((await calls(page)).setFire.args, ['brazier', palette, false]);
		assert.deepEqual((await calls(page)).setOcean.args, ocean);

		// The URL also restores controls on a fresh page and WASM instance.
		await page.reload();
		await page.waitForFunction(() => window.mobpit?.pit?.me()?.predicted && window.mobpit?.renderer?.habitatRooms() > 0);
		await finishApplied(page, 'brass');
		await grassControls(page, grassValues);
		assert.equal(await control(page, 'plants').inputValue(), 'cottage');
		assert.equal(await control(page, 'fire').inputValue(), 'off');
		assert.equal(await control(page, 'sea').inputValue(), 'squall');
		assert.ok(Math.abs(await page.evaluate(() => window.mobpit.renderer.solarHour()) - 9.5) < 0.02);
		assert.equal(await control(page, 'clouds').inputValue(), 'anvil');
		await cloudSliders(page, cloudValues);
		assert.equal(params(page).get('cloudProfile'), cloudValues.join(','));
		await rendererCalls(page);
		await control(page, 'clouds').selectOption('lenticular');
		await cloudProfileApplied(page, []);
		assert.equal(params(page).has('cloudProfile'), false);
		await setRange(control(page, 'cloud-spacing'), 980);
		assert.ok(params(page).has('cloudProfile'));
		await panel(page).getByRole('button', { name: 'Use live weather' }).click();
		await cloudProfileApplied(page, []);
		assert.equal(params(page).has('cloudProfile'), false);
		const synced = new URL(page.url()).searchParams;
		for (const [k, v] of Object.entries({ weather: 'live', season: 'live', sea: 'weather', clouds: 'auto', hour: '9.5', foam: '1.65' })) {
			assert.equal(synced.get(k), v, k);
		}
		await panel(page).getByRole('button', { name: 'Use live weather' }).waitFor({ state: 'hidden' });
		await rendererCalls(page);
		await panel(page).getByRole('button', { name: 'Reset' }).click();
		await finishApplied(page, 'auto');
		assert.deepEqual((await calls(page)).setFinish.args, ['auto', 0, 0]);
		assert.deepEqual((await calls(page)).setOcean.args, [-1, 1, 1, 1, 1]);
		assert.deepEqual((await calls(page)).setPlanting.args, ['auto']);
		assert.deepEqual((await calls(page)).setGrass.args, [2, 1, 1, true, 0]);
		await grassControls(page, { grass: 'normal', grassForm: 'local', grassHeight: '1', grassWind: '1', grassTouch: '1' });
		assert.deepEqual((await calls(page)).setFire.args, ['brazier', 'auto', true]);
		assert.equal(await control(page, 'weather').inputValue(), 'live');
		assert.equal(params(page).get('finish'), 'auto');
		assert.equal(params(page).get('plants'), 'auto');
		assert.deepEqual(errors, []);

		// The WebGL Habitats fallback cannot expose WebGPU-only grass controls.
		await page.goto(`${h.url}/mobpit/?${new URLSearchParams({ name: 'WorldAuthor', zone: 'pit.-1.-2', world: 'habitats', controls: '1', ...grassValues })}`);
		await page.waitForFunction(() => window.mobpit?.habitatStats?.().enabled);
		assert.equal(await control(page, 'grass').isVisible(), false);
		assert.equal(await control(page, 'grassForm').isVisible(), false);
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});

test('environmental audio is opt-in, responds to volume and survives a renderer remount', { timeout: 90_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await openPit(h, 'webgpu', 'SoundProbe', 'pit.0.0', {
			world: 'habitats', controls: '1', weather: 'storm', flashes: '0'
		});
		await page.waitForFunction(() => window.mobpit.renderer.soundFrame()[0] > 0.7);
		assert.equal(await control(page, 'sound').isChecked(), false);
		assert.equal(await control(page, 'flashes').isChecked(), false);
		const initial = await page.evaluate(() => performance.getEntriesByType('resource').map(entry => entry.name));
		assert.equal(initial.some(url => /\/(mobpit_audio\.wasm|sound-worklet\.js)$/.test(url)), false, 'audio resources loaded without opt-in');
		await page.evaluate(audioProbe);
		await rendererCalls(page);
		await panel(page).getByRole('tab', { name: 'Play & sound' }).click();
		await control(page, 'sound').check();
		await audioRunning(page, 1);
		const samples = await page.evaluate(() => {
			const data = window.mobpit.renderer.soundFrame();
			return Array.from(data);
		});
		assert.equal(samples.length, 114);
		assert.ok(samples.every(Number.isFinite));
		assert.ok(samples[0] > 0.7 && samples[2] > 0.7);
		assert.equal(samples[10], 0, 'explicitly disabled lightning must emit no strike');

		await setRange(control(page, 'volume'), 0);
		await page.waitForFunction(() => window.habitatAudioRms() < 0.0001, null, { polling: 100 });
		await setRange(control(page, 'volume'), 0.8);
		await audioRunning(page, 1);

		await page.evaluate(() => window.mobpit.remountRenderer());
		await page.waitForFunction(() => window.mobpit.renderer.soundFrame()[0] > 0.7);
		await audioRunning(page, 1);
		assert.equal(await control(page, 'volume').inputValue(), '0.8');
		assert.equal(params(page).has('sound'), false);
		assert.equal(params(page).has('volume'), false);

		await control(page, 'sound').uncheck();
		await page.waitForFunction(() => window.habitatAudio[0].context.state === 'closed');
		await control(page, 'sound').check();
		await audioRunning(page, 2);

		// Dynamic preference changes disable the control and the actual WASM
		// strike state, even when a user previously enabled flashes.
		await control(page, 'flashes').check();
		await page.emulateMedia({ reducedMotion: 'reduce' });
		await page.waitForFunction(() => document.querySelector('[name=flashes]').disabled && !document.querySelector('[name=flashes]').checked && window.habitatCalls.setReducedMotion?.args[0] === true);
		assert.equal((await calls(page)).setDaylight.args[3], false);
		await page.waitForFunction(() => window.mobpit.renderer.soundFrame()[10] === 0);
		const strike = await page.evaluate(() => new Promise(resolve => {
			const until = performance.now() + 4_700;
			let max = 0;
			const sample = () => {
				max = Math.max(max, window.mobpit.renderer.soundFrame()[10]);
				if (performance.now() >= until) resolve(max);
				else requestAnimationFrame(sample);
			};
			requestAnimationFrame(sample);
		}));
		assert.equal(strike, 0);
		await page.emulateMedia({ reducedMotion: 'no-preference' });
		await page.waitForFunction(() => !document.querySelector('[name=flashes]').disabled);
		assert.equal(await control(page, 'flashes').isChecked(), false);
		await panel(page).getByRole('button', { name: 'Reset' }).click();
		await page.waitForFunction(() => window.habitatAudio[1].context.state === 'closed');
		assert.equal(await control(page, 'sound').isChecked(), false);
		assert.equal(await control(page, 'volume').inputValue(), '0.62');
		assert.deepEqual(errors, []);

		// A reload under the reduced-motion preference must override an
		// earlier URL request for lightning without starting the audio guest.
		await page.emulateMedia({ reducedMotion: 'reduce' });
		const url = new URL(page.url());
		url.searchParams.set('weather', 'storm');
		url.searchParams.set('flashes', '1');
		await page.goto(url.href);
		await page.waitForFunction(() => window.mobpit?.pit?.me()?.predicted && window.mobpit?.renderer?.soundFrame()[0] > 0.7);
		await page.keyboard.press('KeyB');
		assert.equal(await control(page, 'flashes').isDisabled(), true);
		assert.equal(await control(page, 'flashes').isChecked(), false);
		assert.equal(await control(page, 'sound').isChecked(), false);
		assert.equal(await page.evaluate(() => performance.getEntriesByType('resource').some(entry => /\/(mobpit_audio\.wasm|sound-worklet\.js)$/.test(entry.name))), false);
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});
