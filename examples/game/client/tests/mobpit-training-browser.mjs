// Real authority and WebGPU. Aim the camera like a relative pointer, then
// let the ordinary controls, command sampler, physics and HUD do the rest.
import assert from 'node:assert/strict';
import test from 'node:test';
import { openPit, startBrowserPit } from './helpers/webgpu-browser.mjs';
import { AVATAR_BUNDLE } from '../src/mobpit/avatars.ts';
import { LIVE, ROUND, OVER } from '../src/mobpit/arms/match.ts';
import { RANGE_ZONE, YARD_ZONE } from '../src/mobpit/arms/yard-site.ts';

const info = (page) =>
	page.evaluate(() => {
		const { pit, renderer, firearms } = window.mobpit;
		const { x, y, z } = pit.me().fields;
		return { x, y, z, zone: pit.room(), gpu: Array.from(renderer.firearmStats()), ...firearms() };
	});

async function open(server, name, place) {
	const models = [];
	const tab = await openPit(server, name, 'pit.0.0', { debug: '0', world: 'grid', [place]: '1' },
		page => page.on('request', request => {
			const path = new URL(request.url()).pathname;
			if (path.startsWith('/mobpit-renderer/vesper/')) models.push(path.split('/').pop());
		}));
	const { page } = tab;
	await page.waitForFunction(
		(where) => {
			const a = window.mobpit.firearms();
			return a.training.place === where && !!a.arms && window.mobpit.renderer.firearmStats()[3] > 2;
		},
		place,
		{ timeout: 30000 }
	);
	assert.equal((await info(page)).zone, place === 'range' ? RANGE_ZONE : YARD_ZONE);
	assert.equal(await page.evaluate(() => window.mobpit.preparation()), undefined, 'sealed practice sites need no terrain worker');
	return { ...tab, models };
}

function aim(page, x, y, z) {
	return page.evaluate(
		([x, y, z]) => {
			const { renderer: r, pit } = window.mobpit;
			const me = pit.me().fields;
			const yaw = Math.atan2(y - me.y, x - me.x);
			const pitch = Math.atan2(z - me.z - 1.5, Math.hypot(x - me.x, y - me.y));
			r.look((r.aimYaw() - yaw) / 0.0025, (r.aimPitch() - pitch) / 0.0025);
		},
		[x, y, z]
	);
}

async function fire(page, duration) {
	await page.mouse.down();
	try {
		await page.waitForTimeout(duration);
	} finally {
		await page.mouse.up();
	}
}

async function capturePointer(page) {
	await page.mouse.click(640, 350);
	await page.waitForFunction(
		() => document.pointerLockElement || document.querySelector('.fp-interact')?.textContent.includes('Drag')
	);
}

async function strafeToBoard(page) {
	await aim(page, 0, 84, 3.5);
	await page.keyboard.down('a');
	try {
		await page.waitForFunction(() => window.mobpit.pit.me().fields.x < -6.15, null, { timeout: 15000 });
	} finally {
		await page.keyboard.up('a');
	}
	await page.waitForTimeout(350);
}

async function checkRangeHud(page) {
	const original = page.viewportSize();
	await page.locator('.fp-training').waitFor({ state: 'visible' });
	for (const [width, height] of [[390, 780], [704, 366], [800, 540]]) {
		await page.setViewportSize({ width, height });
		const clear = await page.evaluate(() => {
			const box = (name) => document.querySelector('.fp-' + name).getBoundingClientRect();
			const card = box('training');
			const compass = box('compass');
			return (
				card.right < compass.left &&
				card.bottom < innerHeight / 2 &&
				box('interact').top > innerHeight * 0.6 &&
				box('keys').top > innerHeight * 0.6 &&
				box('vitals').right < box('ammo').left
			);
		});
		assert.ok(clear, `training HUD leaves the sights clear at ${width} × ${height}`);
	}
	await page.setViewportSize(original);
}

test('the generated range scores live fire at 10 and 100 metres and groups wall strikes', { timeout: 160000 }, async () => {
	const server = await startBrowserPit();
	try {
		const { page, errors, models } = await open(server, 'Scout', 'range');
		await checkRangeHud(page);
		await capturePointer(page);
		// Hardware translates materials asynchronously and omits the draws
		// until they're ready. A first impact can be gone by then. Count any
		// late requests through the first magnified hit without timing the GPU.
		await page.waitForFunction(() => window.mobpit.pit.arrival.snapshot()?.status === 'playable' && window.mobpit.feel().complete);
		await page.evaluate(() => {
			const device = GPUDevice.prototype;
			const create = device.createRenderPipelineAsync;
			window.lateMaterials = [];
			device.createRenderPipelineAsync = function (descriptor) {
				if (descriptor.label === 'material pipeline') window.lateMaterials.push(descriptor.multisample?.count ?? 1);
				return create.call(this, descriptor);
			};
		});
		await page.mouse.down({ button: 'right' });
		await page.waitForFunction(() => window.mobpit.firearms().ads > 0.98);
		await aim(page, -3.5, -6, 3.22);
		await fire(page, 450);
		await page.waitForFunction(() => window.mobpit.firearms().training.hits > 0);
		const near = await info(page);
		assert.equal(near.training.last.target, 0);
		assert.ok(near.training.last.damage > 0);
		await page.mouse.up({ button: 'right' });
		await page.keyboard.press('Digit2');
		await page.waitForFunction(() => (window.mobpit.firearms().arms & 15) === 3);
		await page.waitForTimeout(550);
		await page.mouse.down({ button: 'right' });
		await page.keyboard.down('Shift');
		await page.waitForFunction(() => window.mobpit.firearms().ads > 0.99 && window.mobpit.renderer.firearmStats()[4] > 1);
		for (let n = 0; n < 5; n++) {
			await aim(page, 0, 84, 3.24);
			await fire(page, 130);
			await page.waitForTimeout(1160);
			if ((await info(page)).training.last?.target === 6) break;
		}
		const far = await info(page);
		assert.equal(far.training.last.target, 6, JSON.stringify(far.training));
		assert.ok(Math.abs(far.training.last.distance - 10000) < 60);
		assert.ok(far.training.last.time > 100 && far.training.last.time < 180);
		assert.deepEqual(await page.evaluate(() => window.lateMaterials), [], 'the main and scope views had their first hit ready');
		await page.keyboard.up('Shift');
		await page.mouse.up({ button: 'right' });
		await page.keyboard.press('KeyJ');
		await page.keyboard.press('Digit1');
		await page.waitForFunction(() => (window.mobpit.firearms().arms & 15) === 4);
		await page.keyboard.press('KeyY');
		await page.waitForFunction(() => window.mobpit.firearms().training.hits === 0);
		await strafeToBoard(page);
		await aim(page, -6.5, -1, 3.2);
		await fire(page, 630);
		await page.waitForFunction(() => window.mobpit.firearms().training.marks >= 2);
		await page.keyboard.press('KeyY');
		await page.waitForFunction(() => window.mobpit.firearms().training.marks === 0);
		assert.equal((await info(page)).training.hits, 0);
		const pouch = async (n) => {
			await page.keyboard.press('KeyL');
			await page.locator('[data-kit="smoke"]').selectOption(String(n));
			await page.keyboard.press('Escape');
		};
		await pouch(2);
		await page.waitForFunction(() => window.mobpit.firearms().smoke === 2);
		assert.equal((await info(page)).grenades, 1);
		// Observe the actual batches sent to the WASM renderer. The shell
		// must be gone on the first frame of the burst, even at high FPS.
		await page.evaluate(() => {
			const r = window.mobpit.renderer;
			const draw = r.effects.bind(r);
			r.effects = json => {
				draw(json);
				const kinds = JSON.parse(json).map(v => v.look?.kind);
				if (kinds.includes('blast')) {
					window.burstFrame = kinds;
					r.effects = draw;
				}
			};
		});
		await page.keyboard.down('KeyB');
		await page.locator('.fp-fuse').waitFor({ state: 'visible' });
		await page.keyboard.up('KeyB');
		await page.waitForFunction(() => window.mobpit.firearms().grenades === 0);
		await pouch(0);
		const burst = await page.waitForFunction(() => window.burstFrame);
		const kinds = await burst.jsonValue();
		assert.ok(kinds.includes('fragments') && !kinds.includes('canister'));
		await page.keyboard.press('KeyJ');
		await page.waitForFunction(() => window.mobpit.firearms().grenades === 3);
		assert.equal((await info(page)).smoke, 0);
		assert.deepEqual(models, [], 'the solo range uses only procedural actors');
		await page.keyboard.press('KeyH');
		await page.waitForFunction(() => window.mobpit.renderer.avatarStats()[0] === 1);
		assert.deepEqual(models, [AVATAR_BUNDLE], 'orbit reveals the fitted character');
		assert.deepEqual(errors, []);
	} finally {
		await server.stop();
	}
});

test('a shared firing station stays clear until the other shooter steps aside', { timeout: 120000 }, async () => {
	const server = await startBrowserPit();
	try {
		const scout = await open(server, 'Scout', 'range');
		const hunter = await open(server, 'Hunter', 'range');
		for (const [tab, name] of [[scout, 'Hunter'], [hunter, 'Scout']]) {
			await tab.page.waitForFunction(other => window.mobpit.client.render().some(e =>
				!e.stale && e.fields.name === other), name);
			const { gpu } = await info(tab.page);
			await tab.page.waitForFunction(frame => window.mobpit.renderer.firearmStats()[3] > frame + 2, gpu[3]);
			assert.deepEqual(tab.models, [], 'a gun inside the camera should not load a player rig');
		}
		// The other outfit may take longer to arrive than this entire walk.
		// It must not stop the player or release the held movement key.
		const download = Promise.withResolvers();
		await hunter.page.route('**/mobpit-renderer/vesper/*', async route => {
			await download.promise;
			await route.continue();
		});
		try {
			await capturePointer(hunter.page);
			await strafeToBoard(hunter.page);
			assert.deepEqual(hunter.models, [AVATAR_BUNDLE]);
			await hunter.page.keyboard.press('KeyH');
			await hunter.page.locator('.pit-arrival:not(.arrived)').waitFor();
		} finally {
			download.resolve();
		}
		await hunter.page.waitForFunction(() => window.mobpit.renderer.avatarStats()[0] > 0);
		assert.deepEqual(hunter.models, [AVATAR_BUNDLE], 'orbit shares the pending download');
		await hunter.page.keyboard.press('Digit1');
		await hunter.page.waitForFunction(() => (window.mobpit.firearms().arms & 15) === 4);
		const { x, y, z } = await info(hunter.page);
		await aim(scout.page, x, y, z + 1.2);
		await scout.page.waitForFunction(() => {
			const { renderer } = window.mobpit;
			return renderer.avatarStats()[0] > 0 && renderer.firearmStats()[5] > 0;
		});
		assert.deepEqual(scout.models, [AVATAR_BUNDLE]);
		assert.deepEqual([...scout.errors, ...hunter.errors], []);
	} finally {
		await server.stop();
	}
});

test('a yard signup waits for visible players and survives a failed download', { timeout: 120000 }, async () => {
	const server = await startBrowserPit();
	try {
		const { page, errors, models } = await open(server, 'Scout', 'yard');
		await page.waitForFunction(() => window.mobpit.pit.arrival.snapshot()?.status === 'playable');
		await page.evaluate(() => window.mobpit.remountRenderer());
		await page.waitForFunction(() => window.mobpit.renderer.firearmStats()[3] > 1);
		assert.deepEqual(models, [], 'recovering a solo renderer still needs no rig');
		let offline = true;
		await page.route('**/mobpit-renderer/vesper/*', route => offline
			? route.fulfill({ status: 503, body: 'Unavailable' })
			: route.continue());
		await capturePointer(page);
		await page.keyboard.press('KeyJ');
		const retry = page.getByRole('button', { name: 'Retry', exact: true });
		await retry.waitFor();
		await page.waitForFunction(() => !document.pointerLockElement);
		assert.deepEqual((await info(page)).training.fighters, []);
		offline = false;
		await retry.click();
		await page.waitForFunction(() => window.mobpit.firearms().training.fighters.length === 1);
		assert.equal(models.filter(f => f === AVATAR_BUNDLE).length, 2);
		assert.deepEqual(errors, []);
	} finally {
		await server.stop();
	}
});

async function leaveCover(page) {
	const { x } = await info(page);
	await aim(page, x, 12, 3.5);
	await page.keyboard.down('w');
	try {
		await page.waitForFunction(() => window.mobpit.pit.me().fields.y > 9.32, null, { timeout: 18000 });
	} finally {
		await page.keyboard.up('w');
	}
}

test(
	'the Warden can be left for a duel with another player, a death recap and a concession',
	{ timeout: 185000 },
	async () => {
		const server = await startBrowserPit();
		try {
			const scout = await open(server, 'Scout', 'yard');
			const a = scout.page;
			await a.keyboard.press('Shift+KeyJ');
			await a.waitForFunction(() => window.mobpit.firearms().training.warden?.shots[1] > 0, null, { timeout: 30000 });
			const drill = await info(a);
			assert.ok(drill.received > 0 && drill.gpu[6] > 0);
			assert.deepEqual(scout.models, [], 'the first-person training unit uses no character files');
			await a.keyboard.press('KeyJ');
			await a.waitForFunction(() => !window.mobpit.firearms().training.warden);
			const hunter = await open(server, 'Hunter', 'yard');
			const b = hunter.page;
			await capturePointer(a);
			await a.keyboard.press('KeyJ');
			await a
				.waitForFunction(() => window.mobpit.firearms().training.fighters.length === 1, null, { timeout: 15000 })
				.catch(async (err) => {
					throw new Error('Duel signup ' + JSON.stringify(await info(a)), { cause: err });
				});
			// Hunter still shares the starting mark with Scout. A name on
			// the waiting list must not take over Hunter's controls.
			await b.waitForFunction(() => window.mobpit.firearms().training.fighters.length === 1);
			const frame = (await info(b)).gpu[3];
			await b.waitForFunction(n => window.mobpit.renderer.firearmStats()[3] > n + 2, frame);
			assert.deepEqual(hunter.models, [], 'joining the queue should not force a spectator into character loading');
			await b.keyboard.press('KeyL');
			await b.locator('[data-kit="primary"]').selectOption('rifle');
			await b.locator('[data-kit="sidearm"]').selectOption('laser');
			await b.locator('[data-kit="grenade"]').selectOption('1');
			await b.locator('[data-kit="smoke"]').selectOption('2');
			await b.locator('[data-id="rifle"]').click();
			await b.locator('[data-fit="64"]').click();
			await b.keyboard.press('Escape');
			await b.keyboard.press('Digit3');
			await b.keyboard.press('KeyJ');
			for (const p of [a, b]) await p.waitForFunction((live) => window.mobpit.firearms().training.phase === live, LIVE);
			for (const peer of [scout, hunter]) assert.deepEqual(peer.models, [AVATAR_BUNDLE]);
			await b.waitForFunction(() => {
				const s = window.mobpit.firearms();
				return s.locked && s.weapon === 'rifle' && (s.arms & 15) === 3 && s.mag === 11 && s.smoke === 2;
			});
			await b.keyboard.press('Digit3');
			assert.equal((await info(b)).weapon, 'rifle');
			await b.keyboard.press('KeyG');
			await b.waitForFunction(() => (window.mobpit.firearms().arms & 15) === 8);
			await b.keyboard.press('KeyL');
			assert.equal(await b.locator('[data-kit="smoke"]').isDisabled(), true);
			assert.equal(await b.locator('[data-id="shotgun"]').isDisabled(), true);
			assert.equal(await b.locator('[data-id="rifle"]').isEnabled(), true);
			await b.keyboard.press('Escape');
			await Promise.all([leaveCover(a), leaveCover(b)]);
			// The firing line spans 30 m, beyond the usual 24 m exploration
			// radius. Verify both bodies and guns before shooting across it.
			const [shooter, { x, y, z }] = await Promise.all([info(a), info(b)]);
			assert.ok(Math.hypot(shooter.x - x, shooter.y - y) > 29);
			await Promise.all([aim(a, x, y, z + 1.26), aim(b, shooter.x, shooter.y, shooter.z + 1.26)]);
			for (const p of [a, b]) {
				await p.waitForFunction(() => {
					const { renderer } = window.mobpit;
					return renderer.avatarStats()[0] > 0 && renderer.firearmStats()[5] > 0;
				});
			}
			await a.mouse.down({ button: 'right' });
			await a.waitForFunction(() => window.mobpit.firearms().ads > 0.99);
			for (let i = 0; i < 10; i++) {
				await aim(a, x, y, z + 1.26);
				await fire(a, 210);
				await a.waitForTimeout(150);
				if ((await info(a)).training.phase !== LIVE) break;
			}
			await a.mouse.up({ button: 'right' });
			await b.waitForFunction(
				(round) => window.mobpit.firearms().training.phase === round && !!window.mobpit.firearms().training.recap,
				ROUND
			);
			const recap = (await info(b)).training.recap;
			assert.equal(recap.name, 'Scout');
			assert.equal(recap.taken, 100);
			assert.ok(recap.distance > 29 && recap.distance < 32);
			assert.deepEqual((await info(a)).training.score, [1, 0]);
			assert.equal((await info(a)).emphases, 1);
			assert.equal((await info(b)).emphases, 0);
			await a.keyboard.press('KeyJ');
			await b.waitForFunction((over) => window.mobpit.firearms().training.phase === over, OVER);
			assert.deepEqual((await info(b)).training.score, [1, 3]);
			assert.equal((await info(b)).locked, false);
			await b.locator('.fp-standings').waitFor({ state: 'visible' });
			const score = await b.locator('.fp-standings tbody tr').filter({ hasText: 'Scout' }).locator('td').allTextContents();
			assert.equal(score[4], '100');
			assert.ok(parseInt(score[2]) > 0 && parseInt(score[2]) <= 100);
			for (const p of [a, b]) await p.keyboard.press('KeyJ');
			for (const p of [a, b]) {
				await p.waitForFunction((live) => window.mobpit.firearms().training.phase === live, LIVE);
				const { training } = await info(p);
				assert.deepEqual(training.score, [0, 0]);
				assert.deepEqual(training.results, {});
			}
			assert.equal((await info(b)).weapon, 'rifle');
			assert.deepEqual([...scout.errors, ...hunter.errors], []);
		} finally {
			await server.stop();
		}
	}
);

test('workbench travels through both practice sites and resumes the actual field room', { timeout: 180_000 }, async () => {
	const server = await startBrowserPit();
	try {
		const field = 'pit.1.0';
		const { page, errors } = await openPit(server, 'Tour', field, {
			debug: '0',
			world: 'grid',
			fps: '1'
		});
		await page.waitForFunction(
			async (target) => {
				const { pitApi, api } = window.mobpit;
				return (await pitApi.startRoom(api.guest)) === target;
			},
			field,
			{ polling: 250 }
		);
		const principal = await page.evaluate(() => window.mobpit.api.last.principal);
		for (const [place, zone] of [
			['range', RANGE_ZONE],
			['yard', YARD_ZONE],
			['field', field]
		]) {
			await page.keyboard.press('KeyL');
			await page.locator('nav [data-act="travel"]').click();
			await page.locator('[data-place="' + place + '"]').click();
			await page.waitForFunction(
				(where) =>
					window.mobpit?.pit?.me()?.predicted &&
					window.mobpit?.firearms?.().training.place === where &&
					window.mobpit.renderer.firearmStats()[3] > 1,
				place,
				{ timeout: 36_000 }
			);
			assert.equal((await info(page)).zone, zone);
			assert.equal(new URL(page.url()).searchParams.has('zone'), false, 'no stale zone override');
			assert.equal(await page.evaluate(() => window.mobpit.api.last.principal), principal);
			await page.waitForFunction(
				async ([user, expected]) => {
					const r = await fetch('/dev/mobpit/presence?principal=' + encodeURIComponent(user));
					return (await r.json()).presence?.zone === expected;
				},
				[principal, zone],
				{ polling: 300 }
			);
		}
		assert.equal(await page.locator('dialog[open]').count(), 0, 'nobody who comes back is asked for a character');
		assert.deepEqual(errors, []);
	} finally {
		await server.stop();
	}
});
