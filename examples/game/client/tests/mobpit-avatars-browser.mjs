import assert from 'node:assert/strict';
import test from 'node:test';
import { choose } from '../src/mobpit/outfit.ts';
import { openPit, startBrowserPit } from './helpers/webgpu-browser.mjs';

async function expectPlayers(page, kael, lyra) {
	await page.waitForFunction(([k, l]) => {
		const [total, visibleKael, visibleLyra] = window.mobpit.renderer.avatarStats();
		return total === k + l && visibleKael === k && visibleLyra === l;
	}, [kael, lyra]);
}

test('WebGPU waits for Vesper before joining and retries a failed or damaged download in place', { timeout: 90_000 }, async () => {
	const h = await startBrowserPit();
	const pending = Promise.withResolvers();
	try {
		const page = await h.browser.newPage();
		const errors = [];
		const zones = [];
		const downloads = [];
		page.on('pageerror', error => errors.push(error.message));
		page.on('websocket', socket => {
			const path = new URL(socket.url()).pathname;
			if (path.startsWith('/zones/')) zones.push(path);
		});
		let broken = { status: 503, body: 'Offline' };
		await page.route('**/mobpit-renderer/vesper/*', async route => {
			const asset = new URL(route.request().url()).pathname.split('/').pop();
			downloads.push(asset);
			if (!broken) return route.continue();
			await pending.promise;
			await route.fulfill(broken);
		});
		await page.goto(h.url + '/mobpit/?world=grid&name=Kael&zone=pit.0.0', { waitUntil: 'domcontentloaded' });
		await page.getByText('Loading your character…').waitFor();
		assert.deepEqual(zones, []);
		pending.resolve();
		const retry = page.getByRole('button', { name: 'Retry', exact: true });
		await retry.waitFor();
		assert.deepEqual(zones, []);
		assert.equal(await page.evaluate(() => !!window.mobpit?.pit), false);
		assert.deepEqual(downloads, ['vesper-v3.zst']);
		broken = { status: 200, body: 'Not a bundle' };
		await Promise.all([page.waitForRequest('**/vesper-v3.zst'), retry.click()]);
		await retry.waitFor();
		assert.deepEqual(zones, []);
		broken = undefined;
		await retry.click();
		await page.waitForFunction(() => window.mobpit?.pit.arrival.snapshot()?.status === 'playable');
		await expectPlayers(page, 1, 0);
		assert.equal(new URL(page.url()).pathname, '/mobpit/');
		assert.ok(zones.includes('/zones/pit.0.0'));
		assert.equal(await retry.count(), 0);
		assert.deepEqual(downloads, Array(3).fill('vesper-v3.zst'));
		assert.deepEqual(errors, []);
	} finally {
		pending.resolve();
		await h.stop();
	}
});

test('habitat hair retains its pigment between lightning flashes', { timeout: 90_000 }, async t => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await openPit(h, 'Kael', 'pit.0.0', {
			world: 'habitats', camera: 'close', hour: 16, weather: 'clear'
		});
		await expectPlayers(page, 1, 0);
		await page.waitForFunction(() => window.mobpit.pit.arrival.snapshot()?.status === 'playable');
		const catalog = await page.evaluate(() => JSON.parse(window.mobpit.renderer.wardrobeCatalog()));
		const hair = catalog.features.find(f => f.key === 'hairColor');
		const looks = [0, 5].map(color => choose(catalog.starters[0], hair, color));
		const changed = await page.evaluate(([dark, light]) => {
			// Face away so beard and brows cannot account for the difference.
			// The fitting room has no lightning source, so draw the real scene.
			const view = window.mobpit.renderer;
			const canvas = document.getElementById('stage');
			const ctx = new OffscreenCanvas(256, 256).getContext('2d', { willReadFrequently: true });
			const draw = look => {
				view.setCamera(Math.PI, 1.39, 2.9);
				view.setFollow(4.5, 1.2, 4.5, 10_000);
				view.shake(0, 0, 0);
				view.sync(JSON.stringify([{
					k: 'sample', kind: 'player', mine: true, look, hp: 100, rx: 0, ry: 0, x: 4.5, y: 4.5
				}]), 0);
				view.render(0);
				const size = canvas.height / 2;
				ctx.drawImage(canvas, (canvas.width - size) / 2, 0, size, size, 0, 0, 256, 256);
				return ctx.getImageData(0, 0, 256, 256).data;
			};
			// Count pixels that lighten and darken again in the same frame,
			// excluding changes in moving grass and the sky.
			draw(dark);
			const a = draw(dark), b = draw(light), c = draw(dark);
			let pixels = 0;
			for (let i = 0; i < b.length; i += 4) {
				if (b[i] - Math.max(a[i], c[i]) > 40 && b[i + 1] - Math.max(a[i + 1], c[i + 1]) > 25) pixels++;
			}
			return pixels;
		}, looks);
		t.diagnostic(`${changed} pixels responded to hair color`);
		assert.ok(changed > 120, 'Hair pigment must affect a visible area of the crown');
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});

// With the sun behind the eye there were white flecks on black hair, 121 to 130 of 255.
// The neck below is some 160. A third of its light is a shine, and is 100.
// Slow frames lower the detail on automatic quality. Of two figures the player's own has single
// hairs even then, and the other has locks. A software renderer draws nobody with single hairs.
test('black hair stays black with the sun behind the eye', {
	timeout: 120_000, skip: process.env.MOBPIT_WEBGPU_SWIFTSHADER === '1'
}, async t => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await openPit(h, 'Kael', 'pit.0.0', {
			world: 'habitats', camera: 'close', hour: 15.4, weather: 'clear', season: 'summer', wildlife: 0, quality: 'medium'
		});
		await page.waitForFunction(() => window.mobpit.pit.arrival.snapshot()?.status === 'playable');
		const catalog = await page.evaluate(() => JSON.parse(window.mobpit.renderer.wardrobeCatalog()));
		const hair = catalog.features.find(f => f.key === 'hairColor');
		const looks = [0, 5].map(color => choose(catalog.starters[0], hair, color));
		const curls = choose(looks[0], catalog.features.find(f => f.key === 'hair'), 7);
		const gear = catalog.everyday;
		const heads = await page.evaluate(async ({ looks, gear, other, curls }) => {
			const view = window.mobpit.renderer;
			const canvas = document.getElementById('stage');
			const [sync, render] = [view.sync.bind(view), view.render.bind(view)];
			view.sync = view.render = () => {};
			const ctx = new OffscreenCanvas(canvas.width, canvas.height).getContext('2d', { willReadFrequently: true });
			// Both look away from the eye, and so does the sun.
			const alpha = .75 * Math.PI, right = [-Math.sin(alpha), Math.cos(alpha)];
			const show = async (frames, players) => {
				for (let i = 0; i < frames; i++) {
					view.setCamera(alpha, 1.436, 2.85);
					view.setFollow(4.5, 1.75, 4.5, 10_000);
					view.shake(0, 0, 0);
					sync(JSON.stringify(players.map(player => ({ kind: 'player', gear, hp: 100, rx: 0, ry: 0, ...player }))), 1000 / 60);
					// The canvas has its picture only until the browser shows it.
					if (i % 4 === 0) await new Promise(requestAnimationFrame);
					render(1000 / 60);
				}
			};
			const heads = (frames, look, second = look) => show(frames, [-.45, .45].map((aside, k) => ({
				k: 'head-' + k, mine: k === 0, avatar: 0, look: k ? second : look,
				x: 4.5 + right[0] * aside, y: 4.5 + right[1] * aside, face: alpha + Math.PI
			})));
			const draw = async look => {
				await heads(12, look);
				ctx.drawImage(canvas, 0, 0);
				return ctx.getImageData(0, 0, canvas.width, canvas.height).data;
			};
			const [black, fair] = looks;
			view.setGeometryBudget(0);
			// The hair of the nearest figure grows in a worker.
			for (let i = 0; i < 200 && !view.avatarStats()[12]; i++) await draw(black);
			const grown = view.avatarStats()[12];
			const a = await draw(black), b = await draw(fair), c = await draw(black);
			// The back of each head is some 45 cm beside the middle of the picture, and sways. It is
			// where a circle as wide as a head holds most of what got fairer: flames behind it do too.
			// Look at 10 cm in the middle of it.
			const { width, height } = canvas;
			const light = (of, i) => .2126 * of[i] + .7152 * of[i + 1] + .0722 * of[i + 2];
			const around = (mx, my, r) => {
				const all = [];
				for (let y = Math.ceil(my - r); y < my + r; y++) for (let x = Math.ceil(mx - r); x < mx + r; x++) {
					const i = 4 * (y * width + x), dark = Math.max(light(a, i), light(c, i));
					if (Math.hypot(x - mx, y - my) < r) all.push({ x, y, black: light(a, i), hair: light(b, i) > dark + 20 });
				}
				return all;
			};
			const backs = [-1, 1].map(side => {
				const hair = around(width / 2 + .18 * height * side, .345 * height, .1 * height).filter(at => at.hair);
				const held = at => hair.filter(({ x, y }) => Math.hypot(x - at.x, y - at.y) < .027 * height).length;
				const { x, y } = hair.filter(at => at.x % 3 === 0 && at.y % 3 === 0)
					.map(at => ({ ...at, held: held(at) })).reduce((best, at) => at.held > best.held ? at : best);
				const back = around(x, y, .02 * height);
				return { at: [x, y], share: back.filter(at => at.hair).length / back.length, black: back.map(at => at.black).sort((p, q) => p - q) };
			});
			// The second one gets single hairs as well, and loses them. From now on no worker answers.
			// It gets them again, and a new haircut in the same frame.
			view.setGeometryBudget(2);
			for (let i = 0; i < 200 && view.avatarStats()[12] < 2; i++) await heads(12, black);
			view.setGeometryBudget(0);
			await heads(12, black);
			let asked = [];
			view.setHairGrower(([name]) => { asked.push(name); return new Promise(() => {}); });
			view.setGeometryBudget(2);
			await heads(12, black, curls);
			const changed = { asked, portraits: view.avatarStats()[12] };
			// Somebody with other hair walks up from afar.
			asked = [];
			for (const behind of [11, 6]) await show(24, [{
				k: 'walker', avatar: 1, look: other, x: 4.5 - Math.cos(alpha) * behind, y: 4.5 - Math.sin(alpha) * behind, face: alpha
			}]);
			const unanswered = { asked, portraits: view.avatarStats()[12] };
			view.setQuality(0);
			await draw(black);
			const chosenLow = view.avatarStats()[12];
			// The player looks through the own eyes in the very frame that would bring the single
			// hairs, and back when they are gone.
			view.setQuality(2);
			view.setView('first');
			await heads(1, black);
			view.setQuality(0);
			await heads(1, black);
			view.setView('third');
			await heads(2, black);
			return { grown, changed, unanswered, chosenLow, backs, back: view.avatarStats()[0] };
		}, { looks, gear, other: catalog.starters[1], curls });
		assert.equal(heads.grown, 1);
		assert.equal(heads.chosenLow, 0);
		assert.equal(heads.back, 2);
		// It asks a worker for the hair, and keeps its locks. It does not grow it itself, which
		// takes half a second.
		assert.deepEqual(heads.changed, { asked: ['Flyaways_7'], portraits: 2 });
		assert.ok(heads.unanswered.asked.length > 0, 'Nobody asked for hair');
		assert.equal(heads.unanswered.portraits, 0);
		for (const [k, { share, black }] of heads.backs.entries()) {
			const [middle, bright] = [.5, .98].map(part => black[Math.floor(part * black.length)]);
			t.diagnostic(`head ${k}: ${(100 * share).toFixed()}% of ${black.length} pixels are hair, median ${middle.toFixed()}, brightest 2% from ${bright.toFixed()}`);
			assert.ok(share > .75, 'This is not hair');
			assert.ok(bright < 100, `The highlight on black hair is ${bright.toFixed()} of 255`);
		}
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});

// The film adds the light that the world throws back, and a figure has it already: with both, skin
// was pale. And what is baked for the inside of black hair was black holes in grey curls, beside
// those that the sky was seen through.
test('skin keeps its colour in the pit, and grey curls have no holes', {
	timeout: 120_000, skip: process.env.MOBPIT_WEBGPU_SWIFTSHADER === '1'
}, async t => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await openPit(h, 'Kael', 'pit.0.0', {
			world: 'habitats', camera: 'close', hour: 15.4, weather: 'clear', season: 'summer', wildlife: 0, quality: 'medium'
		}, undefined, { deviceScaleFactor: 2 });
		await page.waitForFunction(() => window.mobpit.pit.arrival.snapshot()?.status === 'playable');
		const catalog = await page.evaluate(() => JSON.parse(window.mobpit.renderer.wardrobeCatalog()));
		const feature = key => catalog.features.find(f => f.key === key);
		const curls = choose(catalog.starters[1], feature('hair'), 7);
		const looks = [0, 6].map(color => choose(curls, feature('hairColor'), color));
		const head = await page.evaluate(async ([looks, gear]) => {
			const view = window.mobpit.renderer;
			const canvas = document.getElementById('stage');
			const [sync, render] = [view.sync.bind(view), view.render.bind(view)];
			view.sync = view.render = () => {};
			const alpha = .5 * Math.PI;
			const draw = async (frames, look) => {
				for (let i = 0; i < frames; i++) {
					view.setCamera(alpha, 1.5, 1.95);
					view.setFollow(4.5, 1.55, 4.5, 10_000);
					view.shake(0, 0, 0);
					view.setFramePixels(2_304_000);
					// Who has fired does not look around.
					sync(JSON.stringify([{
						k: 'curls', kind: 'player', mine: true, avatar: 1, look, gear, hp: 100, shot: 1,
						rx: 0, ry: 0, x: 4.5, y: 4.5, face: alpha
					}]), 1000 / 60);
					// The canvas has its picture only until the browser shows it.
					if (i % 4 === 0) await new Promise(requestAnimationFrame);
					render(1000 / 60);
				}
			};
			for (let i = 0; i < 200 && !view.avatarStats()[12]; i++) await draw(4, looks[0]);
			await draw(300, looks[0]);
			const { width, height } = canvas;
			const ctx = new OffscreenCanvas(width, height).getContext('2d', { willReadFrequently: true });
			const picture = async look => {
				await draw(40, look);
				ctx.drawImage(canvas, 0, 0);
				return ctx.getImageData(0, 0, width, height).data;
			};
			const [black, grey] = [await picture(looks[0]), await picture(looks[1])];
			const light = (of, i) => .2126 * of[i] + .7152 * of[i + 1] + .0722 * of[i + 2];
			const [[middle, top], [, chin]] = [1.75, 1.5].map(up =>
				[...view.project(4.5, up, 4.5)].map(v => Math.round(v * width / canvas.clientWidth)));
			const head = chin - top, half = Math.round(.9 * head);
			// Between the first and the last dark place of a row above the face all is hair.
			let hair = 0, sky = 0, dark = 0;
			for (let y = top - Math.round(.1 * head); y < top + Math.round(.3 * head); y++) {
				const row = [];
				for (let x = middle - half; x < middle + half; x++) if (light(black, 4 * (y * width + x)) < 50) row.push(x);
				if (row.length < .3 * head) continue;
				for (let x = row[0] + 3; x < row.at(-1) - 2; x++) {
					const i = 4 * (y * width + x);
					hair++;
					if (light(black, i) > 100) sky++;
					if (light(grey, i) < 70) dark++;
				}
			}
			// The cheeks, and the nose between them.
			const skin = [0, 0, 0];
			for (let y = top + Math.round(.68 * head); y < top + Math.round(.8 * head); y++)
				for (let x = middle - Math.round(.15 * head); x < middle + Math.round(.15 * head); x++)
					for (let k = 0; k < 3; k++) skin[k] += grey[4 * (y * width + x) + k];
			return { portraits: view.avatarStats()[12], hair, sky: sky / hair, dark: dark / hair, blue: skin[2] / skin[0] };
		}, [looks, catalog.everyday]);
		// Once 1.2%, 2.4% and .69. Now none, .5% and .62.
		t.diagnostic(`Of ${head.hair} pixels ${(100 * head.sky).toFixed(1)}% are holes and ${(100 * head.dark).toFixed(1)}% dark in grey, and skin has ${head.blue.toFixed(2)} times as much blue as red`);
		assert.equal(head.portraits, 1);
		assert.ok(head.hair > 2000, 'These are no curls');
		assert.ok(head.sky < .003, 'The sky is seen through the curls');
		assert.ok(head.dark < .012, 'Grey curls have black in them');
		assert.ok(head.blue < .655, 'The skin is pale');
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});

// The temporal pass adds up frames only where it knows how a place moves. It did not for the
// beard of somebody who speaks, and that broke up into single pixels: of them 2.8 to 4.1% were far
// lighter than those around them. Now it is .8%.
test('a beard does not break up into pixels while its mouth moves', {
	timeout: 120_000, skip: process.env.MOBPIT_WEBGPU_SWIFTSHADER === '1'
}, async t => {
	const h = await startBrowserPit();
	try {
		const { page, errors } = await openPit(h, 'Kael', 'pit.0.0', {
			world: 'habitats', camera: 'close', hour: 15.4, weather: 'clear', season: 'summer', wildlife: 0, quality: 'medium'
		}, undefined, { deviceScaleFactor: 2 });
		await page.waitForFunction(() => window.mobpit.pit.arrival.snapshot()?.status === 'playable');
		const grain = await page.evaluate(async () => {
			const view = window.mobpit.renderer;
			const canvas = document.getElementById('stage');
			const catalog = JSON.parse(view.wardrobeCatalog());
			const [sync, render] = [view.sync.bind(view), view.render.bind(view)];
			view.sync = view.render = () => {};
			const alpha = .75 * Math.PI;
			const draw = async (frames, say) => {
				for (let i = 0; i < frames; i++) {
					view.setCamera(alpha, 1.5, .5);
					view.setFollow(4.5, 1.6, 4.5, 10_000);
					view.shake(0, 0, 0);
					view.setFramePixels(2_304_000);
					sync(JSON.stringify([{
						k: 'speaker', kind: 'player', mine: true, avatar: 0, look: catalog.starters[0], gear: catalog.everyday,
						// Who has fired does not look around, and the head stays straight.
						hp: 100, shot: 1, rx: 0, ry: 0, x: 4.5, y: 4.5, face: alpha, ...(say && i === 0 ? { say } : {})
					}]), 1000 / 60);
					// The canvas has its picture only until the browser shows it.
					if (i % 4 === 0) await new Promise(requestAnimationFrame);
					render(1000 / 60);
				}
			};
			for (let i = 0; i < 200 && !view.avatarStats()[12]; i++) await draw(4);
			// By then it has lowered its fists.
			await draw(300);
			const { width, height } = canvas;
			const ctx = new OffscreenCanvas(width, height).getContext('2d', { willReadFrequently: true });
			const [[middle, chin], [, above]] = [1.6, 1.7].map(up =>
				[...view.project(4.5, up, 4.5)].map(v => v * width / canvas.clientWidth));
			const metre = 10 * (chin - above);
			const box = (x, y, w, h) => [x, y, w, h].map(Math.round);
			/** How light it is in a place `down` from the chin, all in metres. The head sways: its
			 * cheeks have a colour that nothing behind them has. */
			const look = (down, wide, high) => {
				const [x, y, w, h] = box(middle - .25 * metre, chin - .1 * metre, .5 * metre, .03 * metre);
				const cheeks = [];
				ctx.getImageData(x, y, w, h).data.forEach((red, i, of) => {
					if (i % 4 === 0 && red > 120 && red > of[i + 1] + 15 && red > of[i + 2] + 45) cheeks.push(i / 4 % w);
				});
				const face = x + cheeks.reduce((sum, at) => sum + at, 0) / cheeks.length;
				const place = box(face - wide / 2 * metre, chin + down * metre, wide * metre, high * metre);
				const { data } = ctx.getImageData(...place);
				return { w: place[2], light: Array.from({ length: data.length / 4 }, (_, i) => .2126 * data[4 * i] + .7152 * data[4 * i + 1] + .0722 * data[4 * i + 2]) };
			};
			const mean = all => all.reduce((sum, v) => sum + v, 0) / all.length;
			/** How many in a hundred pixels of the beard are a lot lighter than the four around each,
			 * and how light it is where the lips meet. */
			const measure = async say => {
				await draw(4, say);
				ctx.drawImage(canvas, 0, 0);
				const { w, light } = look(-.022, .1, .045);
				const specks = light.map((v, i) => light[i - w] && light[i + w] && i % w && (i + 1) % w
					? 100 * (v - (light[i - 1] + light[i + 1] + light[i - w] + light[i + w]) / 4 > 40) : 0);
				return [mean(specks), mean(look(-.055, .03, .02).light)];
			};
			const rest = [], spoken = [];
			for (let round = 0; round < 2; round++) {
				for (let i = 0; i < 20; i++) rest.push(await measure());
				// So long it speaks.
				for (let i = 0; i < 36; i++) spoken.push(await measure(i ? '' : 'Hey, over here. Watch my back.'));
				await draw(60);
			}
			// Of the mouth, how far most of the pictures lie apart.
			const sum = all => {
				const [specks, mouth] = [0, 1].map(k => all.map(v => v[k]).sort((p, q) => p - q));
				return [specks[all.length >> 1], mouth[Math.floor(.9 * all.length)] - mouth[Math.floor(.1 * all.length)]];
			};
			return { portraits: view.avatarStats()[12], rest: sum(rest), spoken: sum(spoken) };
		});
		const { portraits, rest: [rest, still], spoken: [spoken, moving] } = grain;
		assert.equal(portraits, 1);
		t.diagnostic(`${rest.toFixed(1)}% of the beard are specks at rest and ${spoken.toFixed(1)}% while it speaks, and the mouth changes by ${still.toFixed(1)} and ${moving.toFixed(1)}`);
		// At rest these are the hairs, which the frames add up to, and movement blurs.
		assert.ok(rest > 1, 'This is no beard');
		assert.ok(moving > 2 * still, 'It does not speak');
		// 0.5 to 1.0 with the motion of the skin under it, and 1.9 to 2.3 without.
		assert.ok(spoken < 1.4, 'The beard breaks up');
		assert.deepEqual(errors, []);
	} finally {
		await h.stop();
	}
});

test('WebGPU peers agree on player models, camera visibility and replicated actions', { timeout: 180_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const requests = [];
		const tabs = await Promise.all([
			openPit(h, 'Kael', 'pit.0.0', { world: 'habitats', camera: 'close' }, page => {
				page.on('request', request => {
					const path = new URL(request.url()).pathname;
					if (path.startsWith('/mobpit-renderer/vesper/')) requests.push(path.split('/').pop());
				});
			}),
			openPit(h, 'Lyra', 'pit.0.0')
		]);
		const [kael, lyra] = tabs;
		await Promise.all(tabs.map(async ({ page }) => {
			// Facing away from the other spawn should not remove it from the test.
			await page.keyboard.press('KeyK');
			await expectPlayers(page, 1, 1);
		}));

		// Cross the old 45 m mesh switch with LOD enabled. Feed the same
		// replicated peer to the renderer on both sides of the boundary.
		const models = await kael.page.evaluate(() => {
			const view = window.mobpit.renderer;
			view.setLod(true);
			const peer = { k: 'peer', kind: 'player', avatar: 1, hp: 100, ry: 0, x: 0, y: 0 };
			return [0, 2, 0].map(rx => {
				view.sync(JSON.stringify([{ ...peer, rx }]), 16);
				return Array.from(view.avatarStats().slice(0, 3));
			});
		});
		assert.deepEqual(models, [[1, 0, 1], [1, 0, 1], [1, 0, 1]]);

		const creditPath = await kael.page.getByText('Animation credits', { exact: true }).getAttribute('href');
		const notices = await kael.page.request.get(new URL(creditPath, h.url).href);
		assert.ok(notices.ok());
		assert.match(await notices.text(), /100STYLE Dataset/);

		// Each first-person view must keep the other player's model.
		for (const [{ page }, visibleKael, visibleLyra] of [[kael, 0, 1], [lyra, 1, 0]]) {
			await page.keyboard.press('KeyV');
			await expectPlayers(page, visibleKael, visibleLyra);
			await page.keyboard.press('KeyV');
			await expectPlayers(page, 1, 1);
		}

		// Wait for both prediction and replication, without assuming a frame rate.
		const observe = counter => Promise.all(tabs.map(({ page }) =>
			page.waitForFunction(index => window.mobpit.renderer.avatarStats()[index] === 1, counter)
		));
		await Promise.all(tabs.map(({ page }) =>
			page.waitForFunction(() => window.mobpit.pit.arrival.snapshot()?.status === 'playable')
		));
		await kael.page.keyboard.down('ShiftLeft');
		try {
			await observe(11);
			await kael.page.waitForFunction(() => document.querySelector('.pit-combat span')?.textContent === 'Guard');
			for (const { page } of tabs) assert.equal(await page.evaluate(() => window.mobpit.renderer.avatarStats()[4]), 0);
		} finally {
			await kael.page.keyboard.up('ShiftLeft');
		}
		await Promise.all(tabs.map(({ page }) => page.waitForFunction(() => window.mobpit.renderer.avatarStats()[11] === 0)));
		await lyra.page.keyboard.down('Space');
		try {
			await Promise.all([4, 8, 9, 10].map(observe));
		} finally {
			await lyra.page.keyboard.up('Space');
		}
		for (const [key, counter] of [['KeyQ', 5], ['KeyR', 7]]) {
			// The mobs may have her down for a moment, and a shot has to cool before
			// the next. A press is lost then, so press again until both have seen it.
			let waiting = true;
			const seen = observe(counter).finally(() => { waiting = false; });
			while (waiting) await lyra.page.keyboard.press(key, { delay: 100 });
			await seen;
		}
		// The run comes last. It goes on until the slower tab has seen it, and the room
		// does not replicate a player who is more than 24 m away.
		await kael.page.keyboard.down('KeyD');
		try {
			await observe(3);
			await kael.page.keyboard.down('KeyE');
			await observe(6);
		} finally {
			await kael.page.keyboard.up('KeyE');
			await kael.page.keyboard.up('KeyD');
		}
		await kael.page.evaluate(() => window.mobpit.remountRenderer());
		await expectPlayers(kael.page, 1, 1);
		assert.deepEqual(requests, ['vesper-v3.zst']);
		for (const tab of tabs) assert.deepEqual(tab.errors, []);
	} finally {
		await h.stop();
	}
});
