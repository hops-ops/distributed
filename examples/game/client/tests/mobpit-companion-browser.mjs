import assert from 'node:assert/strict';
import test from 'node:test';
import { openPit, startBrowserPit } from './helpers/webgpu-browser.mjs';

// Count actual mesh transfers on one client. The other must still play
// with no worker, including after several switches and coat changes.
function traceMeshes(blocked) {
	window.petMeshes = [];
	window.Worker = class extends Worker {
		constructor(url, ...options) {
			if (String(url).includes('companion-worker') && blocked) {
				window.petMeshes.push('blocked');
				throw new Error('Companion worker unavailable');
			}
			super(url, ...options);
			if (!String(url).includes('companion-worker')) return;
			this.postMessage = (request, ...args) => {
				this.addEventListener('message', ({ data }) => {
					const valid = data.value?.length && data.value.every(a => ArrayBuffer.isView(a) && a.byteLength);
					window.petMeshes.push(valid ? request.kind : 'invalid');
				}, { once: true });
				super.postMessage(request, ...args);
			};
		}
	};
}

// Use both scene configurations. The shadow pass is only present in Habitats.
test('summon, swap and recall follow the owner on both WebGPU clients', { timeout: 180_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const [owner, peer] = await Promise.all([
			openPit(h, 'webgpu', 'Scout', 'pit.0.0', { world: 'habitats', camera: 'close' }),
			openPit(h, 'webgpu', 'Walker', 'pit.0.0', { world: 'grid', explore: '1' })
		]);
		const { page } = owner;
		const selection = async (kind, coat = 0) => {
			const appearance = kind | coat << 3;
			await page.locator(`.pit-companion[data-pet="${kind}"][data-appearance="${appearance}"]`).waitFor();
			await peer.page.waitForFunction(expected =>
				window.mobpit.client.render().some(e => e.fields.name === 'Scout' && e.fields.pet === expected), appearance);
			assert.equal(await peer.page.evaluate(() => window.mobpit.pit.me().fields.pet), 0);
		};
		// Admission can precede the playable frame. The client sends
		// only idle input while the arrival screen covers a new room.
		await Promise.all([page, peer.page].map(p => p.waitForFunction(
			() => window.mobpit.pit.arrival.snapshot()?.status === 'playable'
		)));
		await selection(0);
		await page.evaluate(traceMeshes, false);
		await peer.page.evaluate(traceMeshes, true);
		await page.keyboard.press('Digit7');
		await selection(1);
		const call = page.locator('.pit-companion button').first();
		assert.match(await call.textContent(), /Ember/);
		// A gesture is a room action. Both players see it, but it never
		// changes the orbit used to aim movement or the peer's own HUD.
		const orbitBefore = await page.evaluate(() => Array.from(window.mobpit.cameraState()));
		await page.keyboard.press('Digit9');
		await page.keyboard.press('ArrowLeft');
		assert.equal(await page.locator('.pet-greet:focus').textContent(), 'Greet Ember');
		await page.keyboard.press('Enter');
		const greeting = page.locator('.pit-companion[data-greeting]');
		await Promise.all([
			greeting.waitFor(),
			peer.page.waitForFunction(() => window.mobpit.client.render().some(e => {
				const remaining = e.fields.pet_status & 255;
				return e.fields.name === 'Scout' && remaining >= 1 && remaining <= 30;
			}))
		]);
		assert.equal(await peer.page.locator('.pit-companion[data-greeting]').count(), 0);
		assert.deepEqual(await page.evaluate(() => Array.from(window.mobpit.cameraState())), orbitBefore);
		const start = await page.evaluate(() => window.mobpit.pit.me().fields);
		await page.keyboard.down('KeyW');
		try {
			await page.waitForFunction(({x, y}) => {
				const me = window.mobpit.pit.me().fields;
				return me.pet === 1 && Math.hypot(me.x - x, me.y - y) > 0.5;
			}, start);
		} finally {
			await page.keyboard.up('KeyW');
		}
		await greeting.waitFor({ state: 'hidden', timeout: 2500 });
		const playerOrbit = await page.evaluate(() => window.mobpit.cameraState().slice(0, 3));
		await page.keyboard.press('Digit0');
		await page.waitForFunction(() => Math.abs(window.mobpit.cameraState()[2] - 3.05) < 0.001);
		await page.mouse.move(620, 350);
		await page.mouse.wheel(0, -260);
		await page.waitForFunction(() => window.mobpit.cameraState()[2] < 2.55);
		await call.click();
		await selection(2);
		assert.match(await call.textContent(), /Rime/);
		assert.equal(await page.locator('.pet-camera').getAttribute('aria-pressed'), 'true');
		assert.ok(await page.evaluate(() => window.mobpit.cameraState()[2] < 2.55));
		await page.keyboard.press('Digit0');
		await page.waitForFunction(prior => prior.every((v, i) =>
			Math.abs(v - window.mobpit.cameraState()[i]) < 0.001), playerOrbit);
		for (const [kind, name] of [[3, /Bramble/], [4, /Miso/], [5, /Flint/]]) {
			await page.keyboard.press('Digit7');
			await selection(kind);
			assert.match(await call.textContent(), name);
			await peer.page.waitForFunction(kind => window.mobpit.client.render().some(e =>
				e.fields.name === 'Scout' && e.fields.pet === kind && e.fields.pet_offset !== 0), kind);
		}
		await page.keyboard.press('Digit7');
		await selection(0);
		await page.getByRole('button', { name: 'Choose companion' }).click();
		await page.getByRole('button', { name: /Miso · Cat/ }).click();
		await selection(4);
		const orbit = await page.evaluate(() => window.mobpit.cameraState().slice(0, 3));
		await page.keyboard.press('Digit0');
		await page.waitForFunction(() => Math.abs(window.mobpit.cameraState()[2] - 3.05) < 0.001);
		assert.equal(await page.locator('.pet-camera').getAttribute('aria-pressed'), 'true');
		// Zoom past the usual 2.85 m player limit. Exiting mid-scroll also
		// clears the pet orbit's remaining inertia.
		const { width, height } = page.viewportSize();
		await page.mouse.move(width / 2, height / 2);
		await page.mouse.wheel(0, -260);
		await page.waitForFunction(() => window.mobpit.cameraState()[2] < 2.55);
		await page.keyboard.press('Escape');
		await page.waitForFunction(prior => prior.every((v, i) =>
			Math.abs(v - window.mobpit.cameraState()[i]) < 0.001), orbit);
		await page.keyboard.press('Digit9');
		await page.keyboard.press('ArrowUp');
		await page.keyboard.press('Enter');
		await selection(3);
		await page.keyboard.press('Digit9');
		await page.getByRole('button', { name: 'Pet Bramble' }).click();
		await greeting.waitFor();
		// Guard interrupts the gesture even if the nearest enemy has followed Walker
		// out of range. Stoop and Pounce hit live targets in the room tests.
		await page.keyboard.press('Digit8');
		// A room snapshot can arrive between draws. Check the rendered button
		// and its cooldown together while the peer observes the same cast.
		await Promise.all([
			page.waitForFunction(() => (window.mobpit.pit.me().fields.pet_status >> 8 & 15) > 0 &&
				document.querySelector('.pit-companion[data-pet="3"] .pet-power')?.disabled),
			peer.page.waitForFunction(() => window.mobpit.client.render()
				.some(e => e.fields.name === 'Scout' && (e.fields.pet_status >> 8 & 15) > 0))
		]);

		assert.equal(await greeting.count(), 0);
		await page.keyboard.press('Minus');
		await selection(3, 1);

		// On a phone the map and wardrobe sit under the popover. Check
		// which element receives a tap, including the right edge of a row.
		await page.setViewportSize({ width: 360, height: 640 });
		await page.keyboard.press('Digit9');
		const list = page.locator('#pit-pet-list');
		await list.getByRole('button', { name: 'Frost coat' }).click();
		await selection(3, 2);
		assert.equal(await list.getByRole('button', { name: 'Frost coat' }).getAttribute('aria-pressed'), 'true');
		assert.equal(await list.evaluate(list => {
			const box = list.getBoundingClientRect();
			if (box.top < 0 || box.right > innerWidth || list.scrollWidth > list.clientWidth) return false;
			return [...list.querySelectorAll('header, button')].every(item => {
				const r = item.getBoundingClientRect();
				const y = r.y + r.height / 2;
				return y < box.top || y >= box.bottom || item.contains(document.elementFromPoint(r.right - 8, y));
			});
		}), true);
		await page.keyboard.press('KeyM');
		await page.keyboard.press('Digit9');
		assert.equal(await page.locator('.pet-choose').getAttribute('aria-expanded'), 'false');
		await page.keyboard.press('KeyM');
		await page.keyboard.press('Digit9');
		await page.getByRole('button', { name: 'Recall companion' }).click();
		await selection(0);

		// A second player uses only a standard gamepad. Hold the first press
		// across several frames and slide diagonally without cycling again.
		const pad = peer.page;
		await pad.bringToFront();
		await pad.evaluate(() => {
			window.petBlasts = [];
			window.mobpit.pit.on('blast', blast => window.petBlasts.push(blast));
			const controller = {
				id: 'Pet bindings', index: 0, mapping: 'standard', connected: true,
				buttons: Array.from({ length: 17 }, () => ({ value: 0, pressed: false })),
				axes: [0, 0, 0, 0]
			};
			Object.defineProperty(navigator, 'getGamepads', { configurable: true, value: () => [controller] });
		});
		const setPad = async (...keys) => {
			await pad.evaluate(async keys => {
				const controller = navigator.getGamepads()[0];
				controller.buttons.forEach((key, i) => { key.pressed = keys.includes(i); });
				await new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done)));
			}, keys);
		};
		// Pet controls are intentionally disabled during a respawn countdown.
		const press = async (...keys) => {
			if (keys.length) await pad.locator('.pet-cycle:enabled').waitFor();
			await setPad(...keys);
		};
		const current = kind => pad.locator(`.pit-companion[data-pet="${kind}"] .pet-cycle:enabled`).waitFor();
		await press();
		await press(14);
		await current(5);
		await press(14, 12);
		await press(14);
		await current(5);
		for (const kind of [4, 3]) {
			await press();
			await press(14);
			await current(kind);
		}
		await press();
		await press(12);
		await pad.waitForFunction(() => (window.mobpit.pit.me().fields.pet_status >> 12 & 7) > 0);
		await press();
		await press(13);
		assert.equal(await pad.locator('.pet-camera').getAttribute('aria-pressed'), 'true');
		await press();
		await press(15);
		await current(4);
		await page.waitForFunction(() => window.mobpit.client.render().some(e =>
			e.fields.name === 'Walker' && e.fields.pet === 4));
		assert.equal(await page.evaluate(() => window.mobpit.pit.me().fields.pet), 0);
		// Holding A while closing the roster must not also jump. A held B
		// closes the menu without changing the new selection.
		const book = pad.locator('#pit-pet-list');
		const pressOnce = async key => { await press(); await press(key); };
		await pressOnce(9);
		await book.waitFor();
		await pressOnce(13);
		assert.equal(await pad.evaluate(() => document.activeElement.dataset.kind), '5');
		await pressOnce(0);
		await current(5);
		await book.waitFor({ state: 'hidden' });
		await press(0);
		assert.equal(await pad.evaluate(() => {
			const { air, held } = window.mobpit.pit.me().fields;
			return air === 0 && !held;
		}), true);
		await pressOnce(9);
		await pressOnce(14);
		assert.equal(await book.locator('.pet-greet:focus').textContent(), 'Scratch Flint');
		await pressOnce(0);
		await pad.locator('.pit-companion[data-greeting]').waitFor();
		await pressOnce(9);
		await pressOnce(1);
		await book.waitFor({ state: 'hidden' });
		await current(5);
		await pressOnce(14);
		await current(4);
		// Draw a firearm. Right now changes weapons and Up holsters it.
		// Neither can change the current companion or blast the floor.
		await press();
		await pad.keyboard.press('Digit1');
		await pad.waitForFunction(() => !!window.mobpit.firearms().id);
		const weapon = await pad.evaluate(() => window.mobpit.firearms().id);
		// The firearm hides the pet controls and owns the pad until holstered.
		await setPad();
		await setPad(15);
		await pad.waitForFunction(old => window.mobpit.firearms().id && window.mobpit.firearms().id !== old, weapon);
		await setPad();
		await setPad(12);
		await pad.waitForFunction(() => !window.mobpit.firearms().id);
		await press(12);
		await press();
		await current(4);
		assert.deepEqual(await pad.evaluate(() => window.petBlasts), []);
		await page.waitForFunction(() => window.petMeshes.length >= 5);
		assert.deepEqual(await page.evaluate(() => window.petMeshes.slice().sort()), [1, 2, 3, 4, 5]);
		assert.deepEqual(await pad.evaluate(() => window.petMeshes), ['blocked']);
		assert.deepEqual([...owner.errors, ...peer.errors], []);
	} finally {
		await h.stop();
	}
});

test('pet orders and the character preview still work while the world frame is pending', { timeout: 120_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await openPit(h, 'webgpu', 'Fern', 'pit.0.0', { world: 'habitats' });
		await page.waitForFunction(() => window.mobpit.pit.arrival.snapshot()?.status === 'playable');
		// Delay the world's completion signal only. The browser still draws
		// both canvases and sends all pet commands to the real room.
		await page.evaluate(() => {
			const gpu = document.querySelector('#stage').getContext('webgpu').getConfiguration().device;
			Object.defineProperty(gpu, 'adapterInfo', { value: { isFallbackAdapter: true } });
			const queue = gpu.queue;
			const complete = queue.onSubmittedWorkDone.bind(queue);
			queue.onSubmittedWorkDone = () => {
				queue.onSubmittedWorkDone = complete;
				return new Promise(resolve => { window.resumeTerrain = resolve; });
			};
		});
		await page.waitForFunction(() => !!window.resumeTerrain);
		await page.getByRole('button', { name: 'Choose companion' }).click();
		await page.getByRole('button', { name: /Bramble · Dog/ }).click();
		await page.locator('.pit-companion[data-pet="3"]').waitFor();
		await page.keyboard.press('Minus');
		await page.locator('.pit-companion[data-appearance="11"]').waitFor();
		// Keep the portrait's final submission pending through the save,
		// independently of the world queue. The portrait still draws.
		await page.evaluate(() => {
			const preview = document.querySelector('dialog.vr canvas').getContext('webgpu');
			const configured = preview.getConfiguration.bind(preview);
			preview.getConfiguration = () => {
				const config = configured();
				if (!config) return config;
				preview.getConfiguration = configured;
				const { device } = config;
				Object.defineProperty(device, 'adapterInfo', { value: { architecture: 'swiftshader' } });
				const submitted = device.queue.onSubmittedWorkDone.bind(device.queue);
				device.queue.onSubmittedWorkDone = () => {
					device.queue.onSubmittedWorkDone = submitted;
					const draw = submitted();
					return new Promise(resolve => { window.resumePortrait = () => resolve(draw); });
				};
				return config;
			};
		});
		await page.keyboard.press('KeyU');
		await page.waitForFunction(() => !!window.resumePortrait);
		await page.locator('dialog.vr canvas[data-rendered]').waitFor();
		// A software compositor can also withhold animation callbacks.
		// Save through the same keys and room messages as a real player.
		await page.evaluate(() => {
			const raf = window.requestAnimationFrame;
			window.requestAnimationFrame = () => 0;
			window.resumeAnimation = () => { window.requestAnimationFrame = raf; };
		});
		const panel = page.getByRole('dialog', { name: 'Your character' });
		await panel.getByRole('button', { name: 'Equipment', exact: true }).press('Enter');
		await panel.getByRole('button', { name: 'Training', exact: true }).press('Enter');
		await panel.locator('[data-op=save]').press('Enter');
		await page.waitForFunction(() => window.mobpit.pit.me()?.fields.gear === 22 &&
			!document.querySelector('dialog.vr[open]'), null, { polling: 50, timeout: 9000 });
		const frame = await page.evaluate(() => {
			window.resumeAnimation();
			window.resumeTerrain();
			return window.mobpit.renderer.info();
		});
		await page.keyboard.press('Digit7');
		await page.waitForFunction(() => window.mobpit.pit.me()?.fields.pet === 4);
		assert.equal(await page.evaluate(() => window.mobpit.renderer.info()), frame);
		await page.evaluate(() => window.resumePortrait());
		await page.waitForFunction(old => window.mobpit.renderer.info() !== old, frame);
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});

test('only the owner sees bond XP and both players see a confirmed charm', { timeout: 120_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await openPit(h, 'webgpu', 'Sage', 'pit.0.0',
			{ world: 'habitats', camera: 'close', explore: '1' }, undefined, { hasTouch: true });
		await page.waitForFunction(() => window.mobpit.pit.arrival.snapshot()?.status === 'playable');
		const list = page.locator('#pit-pet-list');
		const choose = page.getByRole('button', { name: 'Choose companion' });
		const star = list.getByRole('button', { name: /Star.*Pounce/ });
		await choose.tap();
		await list.getByRole('button', { name: /Miso · Cat/ }).tap();
		await page.locator('.pit-companion[data-pet="4"]').waitFor();
		// Approach the nearest patrol before attacking. It can wander
		// outside Pounce range while a cold WebGPU renderer starts.
		await page.waitForFunction(() => !!window.mobpit.pit.profile());
		await page.keyboard.down('KeyW');
		try {
			await page.waitForFunction(() => {
				const { pit, client, renderer } = window.mobpit;
				const owner = pit.me().fields;
				const mob = client.render().filter(e => !e.stale && e.zoneId === pit.room() &&
					e.fields.tier && e.fields.hp).map(({ fields }) => ({
					x: fields.x - owner.x, y: fields.y - owner.y
				})).sort((a, b) => Math.hypot(a.x, a.y) - Math.hypot(b.x, b.y))[0];
				if (!mob) return false;
				renderer.setCamera(Math.atan2(-mob.y, -mob.x), 1.13, 4.5);
				return Math.hypot(mob.x, mob.y) < 4.6;
			});
		} finally {
			await page.keyboard.up('KeyW');
		}
		await page.locator('.pet-power').tap();
		await page.waitForFunction(() => (window.mobpit.pit.me().fields.pet_status >> 8 & 15) > 0);
		await page.waitForFunction(() => window.mobpit.pit.training()?.xp[3] >= 10);
		await page.locator('.pet-earned-toast').tap();
		assert.equal(await list.locator('.pet-bond').textContent(), 'Bond 2');
		assert.equal(await star.isDisabled(), true, 'no change during ability recovery');
		const peer = await openPit(h, 'webgpu', 'Birch', 'pit.0.0', { world: 'grid', explore: '1' });
		// Both pages render the same cat. Observe the WebGPU draw packets
		// as well as the room byte so that an omitted charm is caught.
		await peer.page.keyboard.press('KeyK'); // include off-screen players
		await Promise.all([page, peer.page].map(p => p.evaluate(() => {
			const view = window.mobpit.renderer;
			const sync = view.sync.bind(view);
			view.sync = (json, dt) => {
				sync(json, dt);
				const pet = JSON.parse(json).find(e => e.pet === 4);
				window.presentedGear = pet?.pet_coat === 1 ? (pet.pet_charm ?? 0) : undefined;
			};
		})));
		await page.bringToFront();
		await page.setViewportSize({ width: 844, height: 390 });
		await list.getByRole('button', { name: 'Silver coat' }).tap();
		await star.tap();
		const visibleGear = async expected => {
			await page.waitForFunction(gear => window.mobpit.pit.me().fields.pet === gear, expected);
			await peer.page.waitForFunction(gear => window.mobpit.client.render().some(e =>
				e.fields.name === 'Sage' && e.fields.pet === gear), expected);
			await Promise.all([page, peer.page].map(p =>
				p.waitForFunction(charm => window.presentedGear === charm, expected >> 5)));
		};
		await visibleGear(4 | 1 << 3 | 2 << 5);
		const skills = list.locator('.pet-skills dd');
		assert.match(await skills.nth(1).textContent(), /^30 damage/);
		assert.equal(await star.getAttribute('aria-pressed'), 'true');
		assert.equal(await list.evaluate(el => {
			const r = el.getBoundingClientRect();
			return r.top >= 0 && r.bottom <= innerHeight && el.scrollWidth === el.clientWidth;
		}), true);
		assert.deepEqual(await peer.page.evaluate(() => [...window.mobpit.pit.training().xp]), [0, 0, 0, 0, 0]);
		await page.setViewportSize({ width: 360, height: 640 });
		const fang = list.getByRole('button', { name: /Fang.*Rake/ });
		await fang.tap();
		await visibleGear(4 | 1 << 3 | 1 << 5);
		assert.match(await skills.first().textContent(), /^6 damage/);
		assert.match(await skills.nth(1).textContent(), /^26 damage/);
		const remove = list.getByRole('button', { name: 'Remove' });
		await remove.focus();
		await page.keyboard.press('Enter');
		await visibleGear(4 | 1 << 3);
		await list.locator('.pet-charm[data-charm="1"]:focus').waitFor();
		assert.deepEqual([...errors, ...peer.errors], []);
	} finally {
		await h.stop();
	}
});

test('a greeting answers once at contact and releases on a cast', { timeout: 90_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await openPit(h, 'webgpu', 'Listener', 'pit.0.0', {
			world: 'habitats', controls: '1', explore: '1'
		});
		await page.waitForFunction(() => window.mobpit.pit.arrival.snapshot()?.status === 'playable');
		// Observe the real worklet port. Keep the processor and the game clock.
		await page.evaluate(() => {
			window.petSounds = [];
			const post = MessagePort.prototype.postMessage;
			MessagePort.prototype.postMessage = function (data, ...rest) {
				if (data?.type === 'greeting' || data?.type === 'companion') {
					window.petSounds.push([data.type, data.kind, window.mobpit.pit.me().fields.pet_status & 255]);
				}
				return post.call(this, data, ...rest);
			};
		});
		await page.locator('#play-tab').click();
		await page.locator('#habitat-controls input[name=sound]').check();
		await page.waitForFunction(() => !document.querySelector('#habitat-audio-status').textContent);
		await page.keyboard.press('KeyB');
		await page.keyboard.press('Digit9');
		await page.getByRole('button', { name: /Bramble · Dog/ }).click();
		await page.locator('.pit-companion[data-pet="3"]').waitFor();
		await page.keyboard.press('Digit9');
		await page.getByRole('button', { name: 'Pet Bramble' }).click();
		await page.waitForFunction(() => window.petSounds.some(([type]) => type === 'greeting'));
		// Let repeated snapshots through before interrupting the sound.
		await page.waitForFunction(() => {
			const stamp = window.mobpit.pit.me().fields.pet_status & 255;
			return stamp > 0 && stamp <= 18;
		});
		await page.keyboard.press('Digit8');
		await page.waitForFunction(() => window.petSounds.some(([, , stamp]) => stamp >> 5 === 4));
		const heard = await page.evaluate(() => window.petSounds);
		assert.deepEqual(heard.map(([type, kind]) => [type, kind]), [
			['companion', 3], ['greeting', 3], ['greeting', 0], ['companion', 3]
		]);
		assert.ok(heard[1][2] >= 18 && heard[1][2] <= 21);
		assert.equal(heard[2][2], heard[3][2]);
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});
