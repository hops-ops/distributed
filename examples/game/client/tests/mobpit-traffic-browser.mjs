import assert from 'node:assert/strict';
import test from 'node:test';
import { delayRoomAdmission, startBrowserPit } from './helpers/webgpu-browser.mjs';
import { enter, walk } from './helpers/coppercross.mjs';

async function board(page, id, name) {
	await page.waitForFunction(name => window.mobpit.renderer.streetRide() === name, name);
	await page.keyboard.press('KeyF');
	await expectDriver(page, id);
	await page.waitForFunction(() => {
		const { client, pit, renderer } = window.mobpit;
		return [client.predictor.authoritative(), pit.me()?.fields].every(p => p?.dash === 0)
			&& renderer.streetPose()[16] === 1;
	});
	await page.waitForFunction(id => {
		const sound = window.mobpit.renderer.soundFrame();
		return sound.length === 114 && sound.every(Number.isFinite) && sound[75] === id && sound[76] > 0;
	}, id);
	await page.locator('.field-wheels:not([hidden])').waitFor();
	assert.equal(await page.locator('.field-wheels strong').textContent(), name);
}

async function findOnMap(page, { x, y }, label) {
	await page.keyboard.press('KeyM');
	const map = page.locator('.pit-rooms.chart-open canvas');
	await map.waitFor();
	const player = await page.evaluate(() => {
		const { x, y } = window.mobpit.pit.me().fields;
		return { x, y };
	});
	// The opening scale is three 40 m rooms. Hit the live vehicle itself.
	const box = await map.boundingBox();
	await page.mouse.move(box.x + box.width * (0.5 + (x - player.x) / 120),
		box.y + box.height * (0.5 - (y - player.y) / 120));
	await page.waitForFunction(label => document.querySelector('.chart-key b').textContent === 'Here · ' + label, label);
	await page.keyboard.press('KeyM');
}

async function expectDriver(page, id) {
	await page.waitForFunction(id => {
		const { pit, renderer, client } = window.mobpit;
		const predicted = pit.me()?.fields;
		const snapshot = client.predictor.authoritative();
		return predicted && snapshot && [predicted.drive, snapshot.drive, renderer.streetStats()[4]]
			.every(word => typeof word === 'number' && (word & 255) === id);
	}, id);
}

async function stopAndPark(page, lateParking = false) {
	await page.keyboard.up('KeyW');
	await page.keyboard.down('Space');
	try {
		await page.waitForFunction(() => {
			const { pit, client } = window.mobpit;
			return [pit.me()?.fields, client.predictor.authoritative()]
				.every(p => p?.drive && Math.hypot(p.vx, p.vy) < 0.09);
		});
	} finally {
		await page.keyboard.up('Space');
	}
	const { x, y } = await page.evaluate(() => window.mobpit.client.predictor.authoritative());
	const continuity = await page.evaluateHandle(lateParking => {
		if (lateParking) window.holdRoomUpdates();
		const { renderer, client } = window.mobpit;
		const id = renderer.streetStats()[4] & 255;
		const result = { id, running: true, moved: 0, missing: 0, peak: 0, predicted: 0 };
		let stopped;
		function track() {
			const pose = renderer.streetPose();
			const inCar = (renderer.streetStats()[4] & 255) === id;
			if (inCar && pose[17] > 0.32) {
				stopped ??= [pose[0], pose[1]];
				result.peak = Math.max(result.peak, pose[17]);
			}
			if (stopped) {
				const at = inCar ? 0 : 22;
				if (!inCar && (client.predictor.authoritative()?.drive & 255) === id) result.predicted++;
				if (!inCar && pose[21] !== id) result.missing++;
				else result.moved = Math.max(result.moved, Math.hypot(pose[at] - stopped[0], pose[at + 1] - stopped[1]));
			}
			if (result.running) requestAnimationFrame(track);
		}
		track();
		return result;
	}, lateParking);
	await page.keyboard.press('KeyF');
	await expectDriver(page, 0);
	// Stop this motor in both sound slots. A passing cab remains audible.
	await page.waitForFunction(id => {
		const audio = window.mobpit.renderer.soundFrame();
		return audio[75] !== id && audio[87] !== id;
	}, await continuity.evaluate(t => t.id));
	await page.locator('.field-wheels').waitFor({ state: 'hidden' });
	const trace = await continuity.evaluate(t => { t.running = false; return t; });
	await continuity.dispose();
	if (lateParking) assert.ok(trace.predicted > 0, 'the player stepped out before the parking patch arrived');
	if ([121, 122].includes(trace.id)) {
		assert.ok(trace.peak > 0.8, 'door opened during the exit');
		assert.equal(trace.missing, 0, 'the chassis never disappeared between snapshots');
		assert.ok(trace.moved < 0.09, `parked vehicle moved ${trace.moved} m during exit`);
	}
	return { x, y };
}

async function centre(page) {
	const [x, y] = await page.evaluate(() => {
		const p = window.mobpit.pit.me().fields;
		return [p.x, p.y];
	});
	// From the south entrance the taxi turns towards us and stops to
	// yield. Cross on the east side instead of walking into its bumper.
	if (Math.abs(x) > 4) await walk(page, x, Math.sign(y) * 1.17);
	else if (y < -4) {
		await walk(page, 1.7, y);
		await walk(page, 1.7, 0);
	}
	await walk(page, 0, 0);
}

test('a car crosses a live boundary and a second driver takes the parked car', { timeout: 130_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await enter(h, 'Northbound');
		await page.waitForFunction(() => {
			const [parked, drivers, people, moving, , outfits, dressed] = window.mobpit.renderer.streetStats();
			return parked >= 7 && drivers === 0 && people >= 8 && moving && outfits >= 7 && dressed >= 6;
		});
		await findOnMap(page, { x: -2.89, y: 6.87 }, 'Inline skates');
		await walk(page, 3.51, 8.68);
		await board(page, 121, 'Car');
		await page.keyboard.press('KeyV');
		await page.waitForFunction(() => window.mobpit.renderer.view() === 'first');
		await page.keyboard.press('KeyV');
		// Deliberately look across the street. Forward stays north.
		await page.evaluate(() => window.mobpit.renderer.setCamera(0, 1.28, 7));
		await page.keyboard.down('KeyW');
		await page.waitForFunction(() => Number(document.querySelector('.field-wheels output')?.textContent) > 8);
		const north = 'pit.20.-59';
		// All selected residents are within 26 m, well inside the avatar
		// detail range even from this offset camera. Check every frame across
		// the origin change, including the first few metres in the new block.
		const origin = await page.evaluate(() => window.mobpit.pit.streetSeconds() * 1000 - performance.now());
		await page.waitForFunction(({ room, origin }) => {
			const { pit, renderer } = window.mobpit;
			// The two connections have different monotonic clocks. The
			// pedestrian should keep walking while the new Hello is in flight.
			const drift = pit.streetSeconds() * 1000 - performance.now() - origin;
			if (Math.abs(drift) > 250) throw Error(`Street clock jumped by ${drift} ms at the boundary`);
			const [, , people, , , , dressed] = renderer.streetStats();
			if (dressed !== people) throw Error(`Lost resident rigs during a handoff (${dressed}/${people})`);
			return pit.room() === room && pit.me()?.fields.y > -17;
		}, { room: north, origin });
		const parked = await stopAndPark(page);
		assert.ok(Math.abs(parked.x - 2.06) < 0.05 && parked.y < 0 && parked.y > -18);
		assert.equal(await page.evaluate(() => window.mobpit.client.predictor.active), true);
		// Only the destination has this car now. A fresh browser gets the
		// parked coordinates from the room without a local boarding history.
		// The first browser need not be present to keep the vehicle parked.
		await page.close();
		// Delay only incoming state for the return driver's exit. The
		// predictor, input stream, animation and real room all keep ticking.
		const other = await enter(h, 'ReturnTrip', north,
			page => delayRoomAdmission(page, north, 3800, { onDemand: true }));
		await findOnMap(other.page, parked, 'Car');
		await centre(other.page);
		await walk(other.page, parked.x - 1.54, parked.y);
		await board(other.page, 121, 'Car');
		await other.page.keyboard.down('KeyS');
		await other.page.waitForFunction(() => window.mobpit.client.predictor.authoritative()?.vy < -0.75);
		await other.page.keyboard.up('KeyS');
		await stopAndPark(other.page, true);
		assert.deepEqual([...errors, ...other.errors], []);
	} finally {
		await h.stop();
	}
});

test('every other market ride accelerates, brakes and returns to the street', { timeout: 200_000 }, async () => {
	const h = await startBrowserPit();
	try {
		for (const [id, kind, x, y] of [
			[122, 'Truck', -10.60, 0.51], [123, 'Motorcycle', -1.29, -8.1],
			[124, 'Bicycle', 7.52, -1.5], [125, 'Moped', 13.76, -1.41],
			[126, 'Skateboard', 2.02, -6.90], [127, 'Inline skates', -1.94, 6.87]
		]) {
			const { page, errors } = await enter(h, 'Rider' + id);
			await centre(page);
			await walk(page, x, y);
			await board(page, id, kind);
			await page.keyboard.down('KeyW');
			await page.waitForFunction(id => {
				const p = window.mobpit.client.predictor.authoritative();
				return (p?.drive & 255) === id && Math.hypot(p.vx, p.vy) > 1.1;
			}, id);
			await stopAndPark(page);
			assert.deepEqual(errors, [], kind);
			await page.close();
		}
	} finally {
		await h.stop();
	}
});

test('standard pad meters throttle while steering, reverses and parks on the server', { timeout: 75_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await enter(h, 'Pedals');
		await walk(page, 3.51, 8.68);
		await page.waitForFunction(() => window.mobpit.renderer.streetRide() === 'Car');
		const pad = (steer, pressed) => page.evaluate(([steer, pressed]) => {
			const buttons = Array.from({ length: 17 }, (_, i) => ({
				pressed: (pressed[i] ?? 0) > 0.5, value: pressed[i] ?? 0
			}));
			const pad = { index: 0, id: 'test', connected: true, mapping: 'standard', axes: [steer, 0, 0, 0], buttons };
			Object.defineProperty(navigator, 'getGamepads', { configurable: true, value: () => [pad] });
		}, [steer, pressed]);
		await pad(0, { 3: 1 });
		await expectDriver(page, 121);
		await page.locator('.wheel-keys').filter({ hasText: 'RT LT' }).waitFor();
		await pad(-0.31, { 7: 0.55 });
		await page.waitForFunction(() => {
			const p = window.mobpit.client.predictor.authoritative();
			return p?.vy > 1.25 && p.vx < -0.08 && ((p.drive << 3) >> 25) > 12;
		});
		await pad(0, { 6: 0.85 });
		await page.waitForFunction(() => window.mobpit.client.predictor.authoritative()?.vy < -0.5);
		await pad(0, { 2: 1 });
		await page.waitForFunction(() => {
			const p = window.mobpit.client.predictor.authoritative();
			return p?.drive && Math.hypot(p.vx, p.vy) < 0.1 && (p.drive & (1 << 29));
		});
		await page.locator('.field-use').filter({ hasText: 'Y Get out' }).waitFor();
		await pad(0, { 3: 1 });
		await page.waitForFunction(() => window.mobpit.client.predictor.authoritative()?.drive === 0);
		await pad(0, {});
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});

test('a utility pole falls on contact, the collision sounds once and the dents stay with the parked car', { timeout: 110_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await enter(h, 'PoleRoute');
		await walk(page, 3.51, 8.68);
		await board(page, 121, 'Car');
		// Start turning halfway to the zebra crossing. The utility pole
		// on the other pavement lies in the swept path of the front axle.
		await page.keyboard.down('KeyW');
		await page.waitForFunction(() => window.mobpit.pit.me()?.fields.y > 9.23);
		await page.keyboard.down('KeyA');
		await page.waitForFunction(() => window.mobpit.renderer.streetPose()[3] > 2.7);
		await page.keyboard.up('KeyA');
		// The sound is soon over. Read it when the pole gives way.
		const struck = await page.waitForFunction(() => {
			const { renderer } = window.mobpit;
			const f = renderer.soundFrame();
			return renderer.streetPose()[11] > 0
				&& [99, 104, 109].map(i => Array.from(f.slice(i, i + 5))).find(row => row[1] === 4);
		});
		await page.keyboard.up('KeyW');
		const hit = await struck.jsonValue();
		assert.ok(hit?.[0] > 0 && hit[2] > 1.5 && hit[3] < 5, 'fresh spatial wood contact');
		await page.keyboard.down('Space');
		await page.waitForFunction(() => {
			const { client, renderer } = window.mobpit;
			const p = client.predictor.authoritative();
			return p?.dents && Math.hypot(p.vx, p.vy) < 0.09 && renderer.streetPose()[8] === p.dents;
		});
		await page.keyboard.up('Space');
		const dents = await page.evaluate(() => window.mobpit.client.predictor.authoritative().dents);
		await stopAndPark(page);
		await board(page, 121, 'Car');
		await page.waitForFunction(expected => {
			const { client, renderer } = window.mobpit;
			const f = renderer.soundFrame();
			return client.predictor.authoritative()?.dents === expected && renderer.streetPose()[8] === expected
				&& renderer.streetPose()[11] > 0 && [99, 104, 109].every(i => f[i] === 0);
		}, dents);
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});

// A warm OS shader cache can conceal seconds of blocking on the first
// drive into the forest. Check which shaders the browser has translated,
// without any wall-clock threshold. Creating the modules is insufficient.
function observeRoadMaterials() {
	const modules = new WeakMap();
	window.roadShaders = [];
	window.roadFrames = new Set();
	const device = GPUDevice.prototype;
	const compile = device.createShaderModule, build = device.createRenderPipeline, aside = device.createRenderPipelineAsync;
	device.createShaderModule = function (descriptor) {
		const module = compile.call(this, descriptor);
		const match = descriptor.code.match(/fn (sea_runup|plant_flex|sunbeam|splash_up|surf_hash|frond|fall_hash|puff_age|tyre_slot|vesper_fibers)\(/);
		if (match) modules.set(module, match[1]);
		return module;
	};
	const translated = (descriptor, frame) => {
		// Droplet deformation only appears in the vertex module. Dust
		// shares the forest lighting helper in its fragment module.
		let material = modules.get(descriptor.vertex?.module) ?? modules.get(descriptor.fragment?.module);
		// Untextured Vesper accessories have normal, UV, colour, UV1 and UV2
		// attributes. Track only this layout, not every face and hairstyle.
		if (material === 'vesper_fibers') {
			if (descriptor.vertex.entryPoint !== 'vs_main_206') return;
			material += '/' + (descriptor.primitive?.frontFace ?? 'ccw');
		}
		if (material) {
			window.roadShaders.push(material);
			window.roadFrames.add(frame);
		}
	};
	device.createRenderPipeline = function (descriptor) {
		translated(descriptor, document.timeline.currentTime);
		return build.call(this, descriptor);
	};
	device.createRenderPipelineAsync = async function (descriptor) {
		// Count the frame that requested a translation, even if the browser
		// resolves several unrelated promises together later.
		const frame = document.timeline.currentTime;
		const pipeline = await aside.call(this, descriptor);
		translated(descriptor, frame);
		return pipeline;
	};
}

test('the market car drives over the city limit, locks its wheels, parks on the bank and spins up the driven axle', { timeout: 125_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await enter(h, 'BankRoute', undefined, page => page.addInitScript(observeRoadMaterials));
		await walk(page, 3.51, 8.68);
		await board(page, 121, 'Car');
		await page.waitForFunction(() => window.mobpit.feel().complete);
		const prepared = await page.evaluate(() => window.roadShaders);
		const frames = await page.evaluate(() => window.roadFrames.size);
		assert.ok(frames >= 5, `road materials requested in only ${frames} frames as play began`);
		assert.deepEqual([...new Set(prepared)].sort(),
			['fall_hash', 'frond', 'plant_flex', 'puff_age', 'sea_runup', 'splash_up', 'sunbeam', 'surf_hash', 'tyre_slot',
				'vesper_fibers/ccw', 'vesper_fibers/cw']);
		await page.keyboard.down('KeyW');
		await page.waitForFunction(() => {
			const { pit, renderer } = window.mobpit;
			return pit.room() === 'pit.20.-58' && pit.me()?.fields.y >= 11.2 && Math.abs(renderer.streetPose()[4]) > 0.05;
		});
		await page.keyboard.up('KeyW');
		await page.keyboard.down('Space');
		await page.waitForFunction(() => {
			const { client, renderer } = window.mobpit;
			const drive = client.predictor.authoritative()?.drive ?? 0;
			return drive >>> 31 && renderer.streetPose()[13] > 0 && renderer.soundFrame()[79] > 0;
		});
		await stopAndPark(page);
		assert.equal(await page.evaluate(() => window.mobpit.pit.room()), 'pit.20.-57');
		await board(page, 121, 'Car');
		await page.keyboard.down('KeyW');
		await page.waitForFunction(() => {
			const { renderer } = window.mobpit;
			const p = renderer.streetPose();
			const f = renderer.soundFrame();
			return p[15] === 1 && p[9] > 0.25 && Math.abs(p[6] - p[4]) > 0.25 && f[83] === 1 && f[84] > 0.25;
		});
		await page.waitForFunction(() => {
			const { renderer } = window.mobpit;
			const p = renderer.streetPose();
			return p[14] > 0.11 && p[15] === 0 && renderer.soundFrame()[86] > 0.11;
		});
		await page.keyboard.up('KeyW');
		await page.waitForFunction(() => window.mobpit.feel().complete);
		assert.deepEqual(await page.evaluate(() => window.roadShaders), prepared);
		assert.deepEqual(errors, []);
		// A fresh renderer has no local tyre history. It must get both
		// impressions from the room even after the driver disconnects.
		await page.close();
		const visitor = await enter(h, 'BankWalker', 'pit.20.-57');
		await visitor.page.waitForFunction(() => {
			const { client, pit, renderer } = window.mobpit;
			const earth = client.render().find(r => !r.stale && r.zoneId === pit.room() && r.kind === 4)?.fields.earth;
			return earth?.[0] === 255 && earth[1] === 255 && earth[2] > 0
				&& earth[2] <= 32 && renderer.streetPose()[13] > 0 && pit.me()?.fields.drive === 0;
		});
		assert.deepEqual(visitor.errors, []);
	} finally {
		await h.stop();
	}
});

test('a rear passenger crosses with the driver, steps out and pulls them from the stopped car', { timeout: 115_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const driver = await enter(h, 'CityDriver');
		await walk(driver.page, 3.51, 8.68);
		await board(driver.page, 121, 'Car');
		const rider = await enter(h, 'SeatThree');
		await centre(rider.page);
		await walk(rider.page, 3.55, 7.72);
		await rider.page.waitForFunction(() => window.mobpit.renderer.streetPose()[18] === 1);
		await rider.page.keyboard.press('KeyF');
		await rider.page.waitForFunction(() => {
			const { client, renderer } = window.mobpit;
			const state = client.predictor.authoritative();
			return state?.travel >>> 6 === 3 && renderer.streetPose()[29] > 0.65;
		});
		const together = (page, room, seat) => page.waitForFunction(([room, seat]) => {
			const { client, pit, renderer } = window.mobpit;
			const pose = renderer.streetPose();
			return pit.room() === room && pose[18] === 9 && pose[19] === seat && pose[16] === 1
				&& renderer.streetStats()[1] === 1 && [client.predictor.authoritative(), pit.me()?.fields]
					.every(p => (p?.drive & 255) === 121 && (p.travel >>> 6) === seat && !p.dash);
		}, [room, seat]);
		await together(rider.page, 'pit.20.-60', 3);
		assert.equal(await rider.page.locator('.field-wheels strong').textContent(), 'Rear seat');
		await together(driver.page, 'pit.20.-60', 0);
		await driver.page.keyboard.down('KeyW');
		const north = 'pit.20.-59';
		await driver.page.waitForFunction(room => {
			const { pit } = window.mobpit;
			return pit.room() === room && pit.me()?.fields.y > -17;
		}, north);
		await driver.page.keyboard.up('KeyW');
		await driver.page.keyboard.down('Space');
		await driver.page.waitForFunction(() => {
			const p = window.mobpit.client.predictor.authoritative();
			return p && Math.hypot(p.vx, p.vy) < 0.05;
		});
		await driver.page.keyboard.up('Space');
		await together(rider.page, north, 3);
		await together(driver.page, north, 0);
		const positions = await Promise.all([driver, rider].map(({ page }) => page.evaluate(() => {
			const p = window.mobpit.client.predictor.authoritative();
			return [p.x, p.y, p.z, p.dents];
		})));
		assert.deepEqual(positions[0], positions[1]);
		await rider.page.keyboard.press('KeyF');
		await expectDriver(rider.page, 0);
		await rider.page.waitForFunction(() => window.mobpit.renderer.streetPose()[18] === 1);
		await rider.page.keyboard.down('ShiftLeft');
		await rider.page.keyboard.press('KeyF');
		await rider.page.keyboard.up('ShiftLeft');
		await driver.page.waitForFunction(() => {
			const { client, renderer } = window.mobpit;
			const pose = renderer.streetPose();
			return (client.predictor.authoritative()?.dash & 192) === 192 && pose[20] && pose[17] > 0.1;
		});
		await rider.page.waitForFunction(() => window.mobpit.renderer.streetPose()[31] === 121);
		await expectDriver(driver.page, 0);
		await rider.page.waitForFunction(() => window.mobpit.renderer.streetPose()[21] === 121);
		const [former, person] = await Promise.all([driver, rider].map(({ page }) =>
			page.evaluate(() => window.mobpit.client.predictor.authoritative())));
		assert.ok(Math.hypot(former.x - person.x, former.y - person.y) > 0.75);
		await board(rider.page, 121, 'Car');
		assert.deepEqual([...driver.errors, ...rider.errors], []);
	} finally {
		await h.stop();
	}
});

test('a local taxi takes a passenger round the market to the next stop', { timeout: 115_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await enter(h, 'MarketFare');
		await centre(page);
		await walk(page, -7.26, 0.65);
		// The first cab may be about to pull away. Catch its next arrival
		// using the same stopped, reachable taxi prompt the player sees.
		await page.waitForFunction(() => window.mobpit.renderer.streetRide() !== 'Taxi');
		await page.waitForFunction(() => {
			const { renderer } = window.mobpit;
			return renderer.streetRide() === 'Taxi' && (renderer.streetPose()[18] & 1) !== 0;
		}, null, { timeout: 52_000 });
		await page.keyboard.press('KeyF');
		await expectDriver(page, 130);
		await page.waitForFunction(() => {
			const { client, renderer } = window.mobpit;
			const p = client.predictor.authoritative();
			const audio = renderer.soundFrame();
			return (p.travel >>> 6) > 0 && !p.dash && Math.hypot(p.vx, p.vy) > 1.5
				&& renderer.streetPose()[16] === 1
				&& [75, 87].some(i => audio[i] === 130 && audio[i + 2] > 1.);
		});
		await page.waitForFunction(() => {
			const { client, pit } = window.mobpit;
			return [pit.me()?.fields, client.predictor.authoritative()].every(p =>
				(p?.drive & 255) === 130 && p.y < -18.45 && Math.hypot(p.vx, p.vy) < 0.05);
		}, null, { timeout: 30_000 });
		await page.keyboard.press('KeyF');
		await expectDriver(page, 0);
		const exit = await page.evaluate(() => window.mobpit.client.predictor.authoritative());
		assert.ok(exit.y < -16 && exit.y > -20, 'step out in the same block');
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});

test('a solo visitor can pull out the waiting driver and take their rear passenger for a ride', { timeout: 105_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await enter(h, 'EastCurb');
		await centre(page);
		await walk(page, 15.58, 0.52);
		const seats = mask => page.waitForFunction(mask => window.mobpit.renderer.streetPose()[18] === mask, mask);
		await seats(9);
		await page.keyboard.down('ShiftLeft');
		await page.keyboard.press('KeyF');
		await page.keyboard.up('ShiftLeft');
		await page.waitForFunction(() => {
			const p = window.mobpit.renderer.streetPose();
			return p[31] === 128 && p[26] > 0.65;
		});
		await seats(8);
		await page.waitForFunction(() => window.mobpit.client.render().some(e =>
			e.kind === 8 && e.fields.handle === 128 && !e.fields.drive && Math.hypot(e.fields.vx, e.fields.vy) > 0.1));
		await board(page, 128, 'Car');
		await seats(9);
		await page.keyboard.down('KeyW');
		await page.waitForFunction(() => window.mobpit.client.predictor.authoritative()?.x < 13.5);
		await seats(9);
		const parked = await stopAndPark(page);
		assert.ok(parked.x < 13.5 && Math.abs(parked.y - 2.06) < 0.06);
		await seats(8);
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});
