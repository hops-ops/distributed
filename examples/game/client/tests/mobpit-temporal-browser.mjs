/** Exercise actual motion textures, presented poses and the display-sized resolve. */
import assert from 'node:assert/strict';
import test from 'node:test';
import { PIT_WORLD } from '../src/generated/mobpit/constants.ts';
import { evaluateRenderer } from './helpers/renderer-fixture.mjs';

test('temporal resolution follows presented poses through corrections, cuts and a room handoff',
	{ timeout: 360_000 }, async () => {
	const result = await evaluateRenderer(480, 320, async ({ defaultSeed: seed, roomSize }) => {
		const { default: init, PitRenderer, terrainSamples } = await import('/mobpit_renderer.js');
		await init();
		const canvas = document.querySelector('canvas');
		const body = async name => new Uint8Array(await (await fetch('/vesper/' + name + '.glb')).arrayBuffer());
		const r = await PitRenderer.mount(canvas, false, 0, false, undefined, 'upscale');
		r.setAvatars(await body('kael'), await body('lyra'));
		const hero = { k: 'hero', kind: 'player', mine: true, rx: 2, ry: -2, x: 3, y: 0, z: 0,
			hp: 100, avatar: 1, look: 818113699, gear: 26 };
		const focus = () => r.setFocus(seed, hero.rx, hero.ry);
		const point = () => [hero.rx * roomSize + hero.x, 1.2, hero.ry * roomSize + hero.y];
		const follow = () => r.setFollow(...point(), 3000);
		const sync = (elapsed = 16) => r.sync(JSON.stringify([hero]), elapsed);
		const stats = () => Array.from(r.temporalStats());
		const present = () => { r.render(0); return stats(); };
		const read = async (view = r, contrast = 35) => {
			await canvas.getContext('webgpu').getConfiguration().device.queue.onSubmittedWorkDone();
			const data = await view.readback();
			const header = new DataView(data.buffer, data.byteOffset);
			const size = [header.getUint32(0, true), header.getUint32(4, true)];
			let green = 0, blue = 0, red = 0;
			for (let i = 8; i < data.length; i += 4) {
				const r = data[i], g = data[i + 1], b = data[i + 2];
				if (g > r + contrast && g > b + contrast) green++;
				if (b > r + contrast && b > g + contrast) blue++;
				if (r > g + contrast && r > b + contrast) red++;
			}
			return { size, green, blue, red };
		};
		focus(); follow();
		r.setCamera(-Math.PI / 2, 1.34, 4.6);
		sync();
		const first = present();
		const projected = Array.from(r.project(...point()));
		const picture = await read();
		const afterRead = stats();
		r.setMotionDebug(true);
		// A prediction fully corrected before display should leave no trace.
		hero.x += 0.25; sync(0);
		hero.x -= 0.25; sync(0);
		present();
		const stable = Array.from(r.project(...point()));
		const quiet = await read();
		// Two prediction changes, only the last of which reaches the screen.
		hero.x += 0.25; sync();
		hero.x -= 0.05; sync();
		const before = stats(), moved = present();
		const object = await read();
		r.setCamera(-Math.PI / 2 + 0.04, 1.34, 4.6);
		present();
		const orbit = await read();

		// Dig one central post and restore it. A repeat is a no-op.
		const post = Math.floor(terrainSamples(seed, hero.rx, hero.ry).length / 2);
		const cut = new Uint8Array([post & 255, post >> 8, 1, 5]);
		const observe = cuts => { r.observeEarth(seed, hero.rx, hero.ry, cuts); return present(); };
		// The gallery loses its roof without changing its 24-layer floor.
		const tunnel = new Uint8Array([post & 255, post >> 8, 1, 0xd8, 5]);
		const open = new Uint8Array([post & 255, post >> 8, 1, 0x98]);
		const edits = [cut, cut, new Uint8Array(), tunnel, open, open, new Uint8Array()].map(observe);
		hero.dead = true; sync(); present();
		hero.dead = false; sync();
		const respawn = present(), rejected = await read();

		// Freeze the camera, skeleton and simulation while changing only
		// Vesper's face and nose morphs from 6 to 0 (neutral is 3).
		// Subpixel motion needs a lower contrast threshold than walking.
		const neutral = hero.look, shape = (3 << 22) + (3 << 28);
		hero.x = 6; hero.face = -Math.PI / 2; hero.look = neutral + shape;
		follow(); r.setCamera(-Math.PI / 2, 1.41, 6);
		sync(0); present();
		sync(0); present();
		const frozen = await read(r, 3);
		hero.look = neutral - shape; sync(0); present();
		const reshaped = await read(r, 3);
		hero.look = neutral; hero.face = 0;
		r.setMotionDebug(false);

		hero.x = roomSize / 2 - 0.1; follow(); sync();
		const near = present();
		hero.rx++; hero.x = -roomSize / 2 + 0.1; focus(); follow(); sync();
		const across = present();
		r.setView('first');
		const firstPerson = present();
		r.setFramePixels(240 * 160);
		const resized = present(), pixels = await read();
		hero.rx += 5; focus(); follow(); sync();
		const warp = present();
		r.dispose(); r.free();

		const native = await PitRenderer.mount(canvas, false, 0, false, undefined, 'native');
		native.setFocus(seed, 2, -2);
		native.setFollow(2 * roomSize, 1, -2 * roomSize, 2000);
		native.setCamera(-Math.PI / 2, 0.65, 6);
		native.setMotionDebug(true);
		// Only the joint moves. Both the mesh and its parent stay put.
		for (const x of [-1, 1]) {
			const loose = [{ id: 1, still: false, pieces: [0, 0], at: [x, 0, 1], turn: [0, 0, 0, 1] }];
			native.observePieces(JSON.stringify([{ rx: 2, ry: -2, damage: [], loose }]));
			native.render(0);
		}
		const stone = await read(native);
		const nativeStats = Array.from(native.temporalStats());
		// Live software WebGPU switches to compact shading after mount.
		// The custom displacement must stay registered on the new program.
		native.spareShaders();
		native.setAvatars(await body('kael'), await body('lyra'));
		native.sync(JSON.stringify([{ ...hero, rx: 2, ry: -2, x: 0 }]), 16);
		native.render(0);
		const compact = Array.from(native.temporalStats());
		native.dispose(); native.free();
		return { first, picture, afterRead, projected, stable, quiet, before, moved, object, orbit, edits,
			respawn, rejected, frozen, reshaped, near, across, firstPerson, resized, pixels, warp, stone, nativeStats, compact };
	}, PIT_WORLD);
	assert.deepEqual(result.nativeStats.slice(0, 7), [1, 480, 320, 480, 320, 2, 0]);
	assert.ok(result.nativeStats[9] > 0 && result.stone.green > 20, JSON.stringify(result.stone));
	assert.deepEqual(result.first.slice(0, 7), [2, 360, 240, 480, 320, 1, 0]);
	assert.deepEqual(result.picture.size, [480, 320]);
	assert.deepEqual(result.afterRead, result.first);
	assert.equal(result.projected.length, 2);
	assert.deepEqual(result.projected, result.stable, 'HUD projection must stay unjittered');
	assert.equal(result.before[5], 2);
	assert.equal(result.moved[5], 3);
	const [, , , , , , , instances, matched, deformed, , commands, bytes] = result.moved;
	assert.ok(instances >= matched && matched > 0 && deformed > 0);
	assert.ok(commands > 0 && commands <= instances && bytes > 0);
	assert.equal(result.quiet.green, 0, 'a corrected prediction must not create movement');
	assert.ok(result.object.green > 50, JSON.stringify(result.object));
	assert.ok(result.object.red > result.quiet.red + 50,
		'moving the hero must reject its old silhouette on newly exposed terrain');
	assert.ok(result.orbit.blue > 5000, JSON.stringify(result.orbit));
	assert.deepEqual(result.edits.map(s => s[10]), [1, 0, 1, 1, 1, 0, 1]);
	assert.ok(result.compact[13] > result.nativeStats[13], 'compact character still has its displacement shader');
	assert.ok(result.edits.every(s => s[6] === 0));
	assert.equal(result.respawn[5], 1);
	assert.ok(result.rejected.red > 0.9 * 480 * 320, 'a respawn discards the entire view');
	assert.equal(result.frozen.green, 0, 'a frozen rig has no facial motion');
	assert.ok(result.reshaped.green > 10, JSON.stringify(result.reshaped));
	assert.equal(result.across[5], result.near[5] + 1);
	assert.equal(result.across[6], result.near[6]);
	assert.ok(result.across[8] > 0, 'a rebased player must match its previous pose');
	let resets = result.across[6];
	for (const cut of [result.firstPerson, result.resized, result.warp]) {
		assert.equal(cut[5], 1);
		assert.equal(cut[6], ++resets);
	}
	assert.deepEqual(result.resized.slice(1, 5), [180, 120, 240, 160]);
	assert.deepEqual(result.pixels.size, [240, 160]);
});
