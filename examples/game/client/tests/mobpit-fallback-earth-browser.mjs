/** Actual GPU loss followed by continued play on the same excavated road. */
import assert from 'node:assert/strict';
import test from 'node:test';
import { BUTTON, PIT_RULES, PIT_WORLD } from '#mobpit';
import { alignWithDoorway, openPit, recordCommands, startBrowserPit } from './helpers/webgpu-browser.mjs';

const zone = 'pit.4.0';
const software = process.env.MOBPIT_WEBGPU_SWIFTSHADER === '1';
const pageOptions = { viewport: { width: 800, height: 450 }, deviceScaleFactor: software ? 0.4 : 1 };
const timeout = software ? 240_000 : 100_000;
const ready = page => page.waitForFunction(() => {
	const game = window.mobpit;
	return game?.pit.arrival.snapshot()?.status === 'playable' && game.client.authority?.connection.canSendInput();
});

async function checkArrival(page, exploring) {
	await page.waitForFunction(() => window.sent.playable.length > 0);
	const { pending, playable } = await page.evaluate(() => window.sent);
	assert.ok(pending.length > 0 && pending.every(b => b === BUTTON.explore), JSON.stringify(pending));
	assert.ok(playable.every(b => !!(b & BUTTON.explore) === exploring), JSON.stringify(playable));
}

async function watchGround(page, keepCamera = false) {
	await ready(page);
	await page.waitForFunction(() => window.mobpit.scene.getMeshByName('pit.4.0-water')?.getTotalIndices());
	await page.evaluate(keepCamera => {
		const game = window.mobpit;
		if (!keepCamera) game.setCamera(0, 0.91, 10.5);
		window.blasts = [];
		game.pit.on('blast', () => window.blasts.push(performance.now()));
		const mesh = suffix => game.scene.getMeshByName('pit.4.0-' + suffix);
		// The bed directly below the road, in Babylon's x, up, y order.
		const grid = mesh('terrain').getVerticesData('position');
		const post = grid.findIndex((v, i) => i % 3 === 0 && v === -1.5 && grid[i + 2] === 4.5);
		if (post < 0) throw new Error('Missing Old Wood road vertex');
		window.survey = () => {
			const cuts = game.client.authority.replica.entities().find(e => e.kind === 4).fields.earth;
			return {
				report: Array.from(cuts),
				bank: mesh('bank')?.getTotalIndices() ?? 0,
				roof: mesh('roof')?.getTotalIndices() ?? 0,
				water: mesh('water').getTotalIndices(),
				waterId: mesh('water').uniqueId,
				bed: mesh('terrain').getVerticesData('position')[post + 1],
				counts: ['terrain', 'bank', 'roof', 'water'].map(name =>
					game.scene.meshes.filter(m => m.name === 'pit.4.0-' + name).length)
			};
		};
	}, keepCamera);
}

function scenery(page) {
	return page.evaluate(() => {
		const parts = ['stone', 'plants'].map(name => window.mobpit.scene.getMeshByName('pit.4.0-habitat-' + name));
		return {
			...window.survey(),
			meshes: parts.map(m => [m.uniqueId, m.getTotalVertices()]),
			indices: parts.map(m => m.getTotalIndices())
		};
	});
}

test('a WebGPU tunnel survives device loss, camera fitting, melee and a first-person extension in Babylon', { timeout }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await openPit(h, 'webgpu', 'LostDeviceMiner', zone,
			{ world: 'habitats', season: 'summer', weather: 'fair', hour: '15', explore: '0' },
			p => p.setDefaultTimeout(software ? 100_000 : 30_000), pageOptions);
		await ready(page);
		const guest = await page.evaluate(() => {
			// A preference changed during play must survive the switch too.
			document.querySelector('#habitat-controls [name=explore]').click();
			window.mobpit.renderer.setCamera(0, 0.83, 8);
			return window.mobpit.api.last.principal;
		});
		await page.keyboard.press('Shift+KeyX');
		await page.waitForFunction(() => JSON.parse(window.mobpit.renderer.chartSurvey()).some(t => t.roofs?.length));
		const report = await page.evaluate(() => {
			const room = window.mobpit.client.authority.replica.entities().find(e => e.kind === 4);
			const data = Array.from(room.fields.earth);
			document.querySelector('#stage').getContext('webgpu').getConfiguration().device.destroy();
			return data;
		});
		await page.waitForURL(url => url.pathname === '/mobpit/');
		await watchGround(page, true);
		const orbit = await page.evaluate(() => window.mobpit.cameraState());
		assert.ok(orbit.every((n, i) => Math.abs(n - [0, 0.83, 8][i]) < 1e-5), JSON.stringify(orbit));
		assert.equal(new URL(page.url()).searchParams.get('explore'), '1');
		await page.waitForFunction(() => document.querySelector('.habitat-time')?.textContent === '15:00' &&
			document.querySelector('.habitat-weather')?.textContent === 'fair · Local');
		assert.equal(new URL(page.url()).searchParams.get('season'), 'summer');
		assert.equal(await page.evaluate(() => window.mobpit.api.last.principal), guest);
		await page.waitForFunction(() => window.survey().roof && window.survey().bank);
		const road = await page.evaluate(() => window.survey());
		assert.deepEqual(road.report, report);
		assert.deepEqual(road.counts, [1, 1, 1, 1]);
		assert.ok(road.bed < -2.5);
		await page.waitForFunction(() => window.mobpit.scene.getMeshByName('pit.4.0-habitat-fragments'));
		const original = await scenery(page);

		await page.keyboard.down('KeyW');
		try {
			await page.waitForFunction(() => window.mobpit.pit.me().fields.x < -1.2, null, { polling: 20 });
		} finally {
			await page.keyboard.up('KeyW');
		}
		await page.waitForFunction(() => Math.abs(window.mobpit.pit.me().fields.vx) < 0.07);
		const lens = await page.evaluate(() => new Promise(resolve => {
			const game = window.mobpit;
			game.scene.onBeforeCameraRenderObservable.addOnce(camera => {
				const { radius, minZ } = camera;
				const feet = game.pit.me().fields.z;
				game.scene.onAfterRenderObservable.addOnce(() => resolve({ radius, minZ, feet, orbit: game.cameraState() }));
			});
		}));
		assert.ok(Math.abs(lens.feet - road.bed) < 0.03, JSON.stringify(lens));
		assert.ok(lens.radius < 8 && lens.minZ <= 0.05, JSON.stringify(lens));
		assert.deepEqual(lens.orbit, orbit, 'the fitted lens never changes the chosen orbit');

		// The confirmed arc can last just one draw on a slow software GPU.
		await page.evaluate(() => {
			const { scene } = window.mobpit;
			const watch = scene.onAfterRenderObservable.add(() => {
				const arc = scene.meshes.find(m => m.name.endsWith('-arc') && m.isEnabled() && m.getIndices()?.some(i => i));
				if (!arc) return;
				window.swingHeight = arc.getVerticesData('position')[1];
				scene.onAfterRenderObservable.remove(watch);
			});
		});
		await page.keyboard.press('Space');
		await page.waitForFunction(() => Number.isFinite(window.swingHeight));
		assert.ok(await page.evaluate(() => window.swingHeight < -2.5));
		await page.keyboard.press('KeyV');
		await page.waitForFunction(() => !window.mobpit.scene.activeCamera.radius);
		await page.keyboard.press('Shift+KeyX');
		await page.waitForFunction(roof => window.survey().roof > roof, road.roof);
		const extended = await scenery(page);
		assert.deepEqual(extended.counts, [1, 1, 1, 1]);
		assert.deepEqual(extended.meshes, original.meshes, 'extending a tunnel keeps the original scenery on the GPU');
		assert.equal(await page.evaluate(() => window.mobpit.scene.meshes.filter(m =>
			m.name === 'pit.4.0-habitat-fragments').length), 1);
		await page.keyboard.press('KeyM');
		await page.locator('.pit-rooms.chart-open .chart-key b', { hasText: 'You · Tunnel' }).waitFor();
		assert.equal(await page.locator('.chart-heading small').textContent(), 'Room 4, 0 · live');
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});

test('successive dry blasts remove unsupported paving and plants from resident Babylon meshes', { timeout }, async () => {
	const h = await startBrowserPit();
	const sceneryReady = Promise.withResolvers();
	try {
		const { page, errors } = await openPit(h, 'babylon', 'OldWood', zone,
			{ world: 'habitats', season: 'summer', hour: '15', weather: 'fair', grass: 'lush' },
			async p => {
				await p.addInitScript(recordCommands);
				await p.route('**/mobpit-renderer/mobpit_renderer.js*', async route => {
					await sceneryReady.promise;
					await route.continue();
				});
			}, pageOptions);
		await watchGround(page);
		sceneryReady.resolve();
		await page.waitForFunction(() => window.mobpit.scene.getMeshByName('pit.4.0-habitat-plants'));
		assert.deepEqual(await page.evaluate(() => window.mobpit.cameraState()), [0, 0.91, 10.5]);
		await checkArrival(page, true);
		const before = await scenery(page);
		await page.keyboard.press('KeyZ');
		await page.waitForFunction(() => window.blasts.length === 1 && window.survey().bank);
		const dry = await scenery(page);
		assert.equal(dry.waterId, before.waterId);
		await page.waitForFunction(ms => performance.now() - window.blasts[0] > ms, PIT_RULES.fireCooldown * 1000 / 30);
		await page.keyboard.press('Shift+KeyZ');
		// This second charge deepens the road without reaching a stream or
		// the water table. The existing shoreline should stay on the GPU.
		await page.waitForFunction(bed => window.blasts.length === 2 && window.survey().bed < bed, dry.bed);
		const deeper = await scenery(page);
		assert.equal(deeper.waterId, dry.waterId);
		assert.equal(deeper.water, before.water);
		for (const [a, b] of [[before, dry], [dry, deeper]]) {
			assert.deepEqual(b.meshes, a.meshes);
			assert.ok(b.indices.every((n, i) => n > 0 && n < a.indices[i]));
		}
		assert.deepEqual(errors, []);
	} finally {
		sceneryReady.resolve();
		await h.stop();
	}
});

test('a doorway blast drops both Babylon landing markers and draws one continuous bank', { timeout }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await openPit(h, 'babylon', 'GateMiner', 'pit.2.0', {}, undefined, pageOptions);
		await ready(page);
		await page.evaluate(({ half, doorHalf }) => {
			const game = window.mobpit;
			game.setCamera(-Math.PI / 2, 0.84, 9.4);
			const landing = (room, side) => {
				const grid = game.scene.getMeshByName(room + '-terrain').getVerticesData('position');
				const heights = [];
				for (let i = 0; i < grid.length; i += 3) {
					if (grid[i] === side * half && Math.abs(grid[i + 2]) <= doorHalf) heights.push(grid[i + 1]);
				}
				return { heights, marked: !!game.scene.getMeshByName(room + '-door-v' + side) };
			};
			window.landings = () => [landing('pit.2.0', 1), landing('pit.3.0', -1)];
		}, PIT_WORLD);
		await alignWithDoorway(page);
		await page.keyboard.down('KeyD');
		try {
			await page.waitForFunction(() => window.mobpit.pit.me().fields.x > 13.5, null, { polling: 20 });
		} finally {
			await page.keyboard.up('KeyD');
		}
		await page.waitForFunction(() => Math.abs(window.mobpit.pit.me().fields.vx) < 0.05);
		assert.ok(await page.evaluate(() => window.landings().every(d => d.marked)));
		await page.evaluate(() => window.mobpit.setCamera(Math.PI, 0.91, 9.5));
		await page.keyboard.press('Shift+KeyZ');
		await page.waitForFunction(() => window.landings().every(d => d.heights.some(h => h < -0.5)));
		const [from, to] = await page.evaluate(() => window.landings());
		assert.deepEqual(from.heights, to.heights);
		assert.ok(!from.marked && !to.marked);
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});

test('the plain Babylon grid rebuilds the waterline and disposes broken roofs without duplicate meshes', { timeout }, async () => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await openPit(h, 'babylon', 'BlastGrid', zone, {},
			p => p.addInitScript(recordCommands), pageOptions);
		await watchGround(page);
		await checkArrival(page, false);
		const before = await page.evaluate(() => window.survey());
		assert.deepEqual(before.counts, [1, 0, 0, 1]);
		await page.keyboard.press('Shift+KeyX');
		await page.waitForFunction(() => window.blasts.length === 1 && window.survey().roof);
		const tunnel = await page.evaluate(() => window.survey());
		assert.equal(tunnel.water, before.water);
		assert.equal(tunnel.waterId, before.waterId);
		assert.deepEqual(tunnel.counts, [1, 1, 1, 1]);
		await page.waitForFunction(ms => performance.now() - window.blasts[0] > ms, PIT_RULES.fireCooldown * 1000 / 30);
		await page.keyboard.press('Shift+KeyZ');
		await page.waitForFunction(() => window.blasts.length === 2 && !window.survey().roof);
		const opened = await page.evaluate(() => window.survey());
		assert.deepEqual(opened.counts, [1, 1, 0, 1]);
		assert.ok(opened.bed <= tunnel.bed);
		await page.waitForFunction(ms => performance.now() - window.blasts[1] > ms, PIT_RULES.bombCooldown * 1000 / 30);
		await page.keyboard.press('Shift+KeyZ');
		await page.waitForFunction(water => window.blasts.length === 3 && window.survey().water > water, before.water);
		assert.deepEqual(await page.evaluate(() => window.survey().counts), opened.counts);
		await page.waitForFunction(() => !window.mobpit.scene.getMeshByName('soil-burst'));
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});
