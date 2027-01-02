import assert from 'node:assert/strict';
import { existsSync } from 'node:fs';
import { readFile } from 'node:fs/promises';
import test from 'node:test';
import { gunzipSync } from 'node:zlib';
import { patiently, relink, withheld } from '../../renderer/fauna/bundle.mjs';
import { coarsen, readGlb, splitGlb, writeGlb } from '../../renderer/fauna/split.mjs';
import { bones, cast, centres, climate, dice, fur, mesh, palette, roomSeed, settle, site, terrain, upright, wildlife } from '../src/mobpit/wildlife.ts';

const attribute = (array, itemSize) => ({ array, itemSize });
const triangle = (extra = {}) => ({
	attributes: {
		position: attribute(new Float32Array([0, 0, 0, 1, 0, 0, 0, 1, 0]), 3),
		normal: attribute(new Float32Array([0, 0, 1, 0, 0, 1, 0, 0, 1]), 3),
		color: attribute(new Float32Array([1, 0, 0, 0, 1, 0, 0, 0, 1]), 3),
		...extra
	},
	index: { array: new Uint16Array([0, 1, 2]) }
});
const part = (name, pivot, geo = triangle(), more = {}) => ({ part: name, copies: 1, pivot: { x: pivot[0], y: pivot[1], z: pivot[2] }, geo, mat: { roughness: 0.7 }, ...more });
const bird = {
	key: 'bird', span: 0.2, foot: -0.05, anchors: {},
	parts: [
		part('body', [0, 0, 0]),
		part('membrane', [0, 0, 0], triangle(), { mat: { transparent: true } }),
		part('feet', [0.1, 0.2, 0.3], triangle({ color: attribute(new Float32Array([1, 0, 0, 1, 0, 1, 0, 1, 0, 0, 1, 1]), 4) }), { copies: 2 })
	]
};
const deer = {
	key: 'deer', span: 2, foot: -0.7, anchors: { skin: 3 },
	parts: [part('coat', [0, 0, 0], triangle({
		skinIndex: attribute(new Uint16Array([0, 1, 0, 0, 2, 0, 0, 0, 1, 2, 0, 0]), 4),
		skinWeight: attribute(new Float32Array([0.5, 0.5, 0, 0, 1, 0, 0, 0, 0.25, 0.75, 0, 0]), 4)
	}))]
};
const matrix = (x, y, z, s = 1) => ({ elements: [s, 0, 0, 0, 0, s, 0, 0, 0, 0, s, 0, x, y, z, 1] });
const axes = { forward: { x: 0, y: 0, z: -1 }, up: { x: 0, y: 1, z: 0 }, across: { x: 1, y: 0, z: 0 } };
const translation = (out, bone) => Array.from(out.subarray(bone * 16 + 12, bone * 16 + 15), (v) => +v.toFixed(5));

test('rigid parts become bones of one mesh and transparent parts are left out', () => {
	assert.equal(bones(bird), 4);
	const m = mesh(bird);
	assert.equal(m.bones, 4);
	assert.equal(m.positions.length, 27);
	assert.deepEqual(Array.from(m.indices), [0, 1, 2, 3, 4, 5, 6, 7, 8]);
	// The membrane keeps bone 1 so a palette is laid out the same for every level.
	assert.deepEqual(Array.from(m.joints).filter((_, i) => i % 4 === 0), [0, 0, 0, 2, 2, 2, 3, 3, 3]);
	assert.deepEqual(Array.from(m.weights).filter((_, i) => i % 4 === 0), Array(9).fill(1));
	assert.deepEqual(Array.from(m.colors.subarray(9, 18)), [1, 0, 0, 0, 1, 0, 0, 0, 1]);
	assert.deepEqual(Array.from(m.surface), [0.699999988079071, 0, 0]);
	assert.equal(m.tiles, undefined);
});

test('a skinned coat keeps its own joints and weights', () => {
	const m = mesh(deer);
	assert.equal(m.bones, 3);
	assert.deepEqual(Array.from(m.joints), [0, 1, 0, 0, 2, 0, 0, 0, 1, 2, 0, 0]);
	assert.deepEqual(Array.from(m.weights), [0.5, 0.5, 0, 0, 1, 0, 0, 0, 0.25, 0.75, 0, 0]);
	assert.throws(() => mesh({ ...deer, parts: [part('coat', [0, 0, 0])] }), /lacks an attribute/);
	assert.equal(m.uvs.length, 0);
});

test('a textured coat keeps where each vertex lies in its picture', () => {
	// glTF stores them in 16 bits.
	const uv = { ...attribute(new Uint16Array([0, 65535, 13107, 0, 65535, 32768]), 2), normalized: true };
	const m = mesh({ ...deer, parts: [part('coat', [0, 0, 0], { ...deer.parts[0].geo, attributes: { ...deer.parts[0].geo.attributes, uv } })] });
	assert.deepEqual(Array.from(m.uvs, (v) => +v.toFixed(4)), [0, 1, 0.2, 0, 1, 0.5]);
	const plain = mesh({ ...deer, parts: [part('coat', [0, 0, 0], { ...deer.parts[0].geo, attributes: { ...deer.parts[0].geo.attributes, uv: attribute(new Float32Array([0, 1, 0.25, 0, 1, 0.5]), 2) } })] });
	assert.deepEqual(Array.from(plain.uvs), [0, 1, 0.25, 0, 1, 0.5]);
	assert.equal(plain.tiles, undefined, 'a picture is no tile');
});

test('a groomed coat hands over its tiles and how far they tilt the light', () => {
	const uv = attribute(new Float32Array([-2, 1.5, 0.25, 0, 7, 0.5]), 2);
	const tile = (value) => ({ image: { data: new Uint8Array(16).fill(value) } });
	const mat = { name: 'fur coat', roughness: 0.79, map: tile(211), normalMap: tile(128), normalScale: { x: 0.582 } };
	const groomed = part('coat', [0, 0, 0], { ...deer.parts[0].geo, attributes: { ...deer.parts[0].geo.attributes, uv } }, { mat });
	const m = mesh({ ...deer, parts: [groomed] });
	assert.deepEqual(Array.from(m.uvs), [-2, 1.5, 0.25, 0, 7, 0.5]);
	assert.deepEqual(Array.from(m.surface, (v) => +v.toFixed(3)), [0.79, 0, 0.582]);
	assert.deepEqual([m.tiles.kind, m.tiles.pigment[0], m.tiles.relief[0]], ['fur coat', 211, 128]);
	// One material draws an animal, so tiles cover all of it or none.
	assert.throws(() => mesh({ ...deer, parts: [groomed, part('horn', [0, 0, 0])] }), /tiles on one part of 2/);
});

test('a palette places joints and parts in the world as animaJS does', () => {
	const out = new Float32Array(48);
	palette(out, deer, { position: { x: 10, y: 2, z: -5 }, skin: [matrix(1, 0, 0), matrix(0, 1, 0), matrix(0, 0, 1)], scale: 2, aspect: 1.5 }, axes);
	// Forward is -Z and three times as long, up twice, across is +X twice.
	assert.deepEqual(translation(out, 0), [10, 2, -8]);
	assert.deepEqual(translation(out, 1), [10, 4, -5]);
	assert.deepEqual(translation(out, 2), [12, 2, -5]);
	assert.deepEqual(Array.from(out.subarray(0, 12)), [0, 0, -3, 0, 0, 2, 0, 0, 2, 0, 0, 0]);
	assert.equal(out[15], 1);

	const rigid = new Float32Array(64);
	palette(rigid, bird, { position: { x: 0, y: 1, z: 0 }, contact: { x: 0, y: 0.5, z: 0 }, transforms: { membrane: null, feet: [matrix(1, 0, 0)] } }, axes);
	assert.deepEqual(translation(rigid, 0), [0, 0.5, 0]);
	assert.ok(rigid.subarray(16, 32).every((v) => v === 0), 'a hidden part collapses');
	assert.deepEqual(translation(rigid, 2), [0, 0.5, -1]);
	assert.ok(rigid.subarray(48, 64).every((v) => v === 0), 'an unused copy collapses');
	palette(rigid, bird, { position: { x: 0, y: 0, z: 0 } }, axes);
	assert.deepEqual(translation(rigid, 2), [0.3, 0.2, -0.1]);
	assert.deepEqual(translation(rigid, 3), [0.3, 0.2, -0.1]);
});

test('an animal stands upright across a slope and still tips along it', () => {
	const near = (actual, expected) => assert.ok(Object.keys(expected).every((k) => Math.abs(actual[k] - expected[k]) < 1e-6), JSON.stringify(actual));
	// The ground rises 0.3 m a metre to the animal's right. animaJS lays it against that.
	const tilt = Math.hypot(1, 0.3);
	const laid = () => ({ forward: { x: 1, y: 0, z: 0 }, up: { x: 0, y: 1 / tilt, z: -0.3 / tilt }, across: { x: 0, y: 0.3 / tilt, z: 1 / tilt } });
	const pose = { position: { x: 5, y: 2, z: 3 }, scale: 2 };
	const axes = laid();
	const stood = upright(axes, pose, -0.5);
	near(axes.up, { x: 0, y: 1, z: 0 });
	near(axes.across, { x: 0, y: 0, z: 1 });
	// It turned about the middle of its soles, a metre under the body.
	near(stood.sole, { x: 5, y: 2 - 1 / tilt, z: 3 + 0.3 / tilt });
	near(stood.position, { x: 5, y: 3 - 1 / tilt, z: 3 + 0.3 / tilt });
	near(stood, { rise: 0.3, legs: 0.75 });
	// Heading up a slope of 3 in 4 it tips back with the ground.
	const climbing = { forward: { x: 0.8, y: 0.6, z: 0 }, up: { x: -0.6, y: 0.8, z: 0 }, across: { x: 0, y: 0, z: 1 } };
	near(upright(climbing, pose, -0.5), { rise: 0 });
	near(climbing.up, { x: -0.6, y: 0.8, z: 0 });
	near(climbing.across, { x: 0, y: 0, z: 1 });
	// A bird in a turn over that slope rolls by its bank alone, about its own middle.
	const banked = laid();
	near(upright(banked, { ...pose, bank: 0.2 }, -0.5), { rise: 0.3 });
	near(banked.up, { x: 0, y: Math.cos(0.2), z: Math.sin(0.2) });
	near(banked.across, { x: 0, y: -Math.sin(0.2), z: Math.cos(0.2) });
	// A squirrel on a trunk keeps its pose.
	const trunk = { forward: { x: 0, y: 1, z: 0 }, up: { x: -1, y: 0, z: 0 }, across: { x: 0, y: 0, z: 1 } };
	const before = structuredClone(trunk);
	const same = upright(trunk, pose, -0.5);
	assert.deepEqual(trunk, before);
	near(same.position, pose.position);
	assert.equal(same.rise, 0);
});

test('the legs take up the slope and the body does not', () => {
	// A vertex on the first bone, one shared by two and one on the second. None on the third.
	assert.deepEqual(Array.from(centres({ bones: 3, positions: new Float32Array([0, 0, 0, 2, 4, 6, 1, 1, 1]), joints: new Uint16Array([0, 0, 0, 0, 0, 1, 0, 0, 1, 0, 0, 0]), weights: new Float32Array([0.5, 0, 0, 0, 0.5, 0.5, 0, 0, 0.5, 0, 0, 0]) })),
		[1, 2, 3, 1.5, 2.5, 3.5, NaN, NaN, NaN]);
	const axes = { forward: { x: 1, y: 0, z: 0 }, up: { x: 0, y: 1, z: 0 }, across: { x: 0, y: 0, z: 1 } };
	const stance = { position: { x: 0, y: 1, z: 0 }, sole: { x: 0, y: 0, z: 0 }, rise: 0.3, legs: 0.8 };
	// A hoof to the right, a knee and an elbow above it, a hoof and an elbow on the left, the body, a hidden part and a bone without vertices.
	const at = [[0, 0, 0.2], [0, 0.4, 0.2], [0, 0.6, 0.2], [0, 0, -0.2], [0, 0.6, -0.2], [0, 1, 0.3], undefined, [0, 0, 0.2]];
	const out = new Float32Array(at.length * 16);
	at.forEach((p, bone) => p && out.set(matrix(...p).elements, bone * 16));
	const rest = new Float32Array(at.length * 3);
	rest.fill(NaN, 21);
	settle(out, rest, axes, stance);
	const lifted = at.map((p, bone) => (p ? +(out[bone * 16 + 13] - p[1]).toFixed(6) : out[bone * 16 + 13]));
	assert.deepEqual(lifted, [0.06, 0.06, 0.03, -0.06, -0.03, 0, 0, 0]);
	assert.ok(at.every((p, bone) => !p || (out[bone * 16 + 12] === p[0] && out[bone * 16 + 14] === Math.fround(p[2]))), 'nothing moves sideways');
	// Level ground moves nothing.
	const before = out.slice();
	settle(out, rest, axes, { ...stance, rise: 0 });
	assert.deepEqual(out, before);
});

test('a refused download is tried again, but not for ever', async () => {
	let asked = 0;
	const refuses = (times) => async () => {
		if (asked++ < times) throw new Error('403');
		return 'here';
	};
	assert.equal(await patiently(refuses(2), [0, 0]), 'here');
	assert.equal(asked, 3);
	asked = 0;
	await assert.rejects(patiently(refuses(9), [0, 0]), /403/);
	assert.equal(asked, 3);
});

test('a room maps to an animaJS site', () => {
	const room = { biome: 2, city: false, wet: 0, pick: 0 };
	const at = (hour, year, weather) => ({ hour, year, weather });
	const noon = at(12, 0, 'clear');
	assert.deepEqual(site(room, at(26, 0, 'clear')), { biome: 'woodland', hour: 2, month: 3, weather: 'sun', nearWater: false });
	assert.equal(site({ ...room, city: true }, noon).biome, 'town');
	assert.equal(site({ ...room, wet: 0.5 }, noon).biome, 'pond');
	assert.equal(site({ ...room, biome: 0 }, noon).biome, 'alpine');
	assert.deepEqual([0, 0.3, 0.6, 0.99].map((pick) => site({ ...room, biome: 3, pick }, noon).biome), ['meadow', 'hedgerow', 'farmland', 'garden']);
	assert.deepEqual([0, 0.5].map((pick) => site({ ...room, biome: 1, pick }, noon).biome), ['farmland', 'meadow']);
	assert.deepEqual([0, 0.25, 0.5, 0.75, 0.999, 1.25].map((year) => climate(at(12, year, 'clear')).month), [3, 6, 9, 12, 2, 6]);
	assert.deepEqual(['storm', 'drizzle', 'cloudy', 'fog', 'fair', 'clearing'].map((w) => climate(at(12, 0, w)).weather), ['rain', 'rain', 'cloud', 'cloud', 'sun', 'sun']);
	assert.equal(site({ ...room, wet: 0.1 }, noon).nearWater, true);
});

test('a room casts the same animals for everyone', () => {
	const species = {
		cow: { kind: 'mammal', motion: 'hoof' }, deer: { kind: 'mammal', motion: 'hoof' }, fox: { kind: 'mammal', motion: 'prowl' },
		mouse: { kind: 'mammal', motion: 'bound' }, robin: { kind: 'bird', motion: 'fly' }, jay: { kind: 'bird', motion: 'fly' },
		lizard: { kind: 'reptile', motion: 'crawl' }, bee: { kind: 'insect', motion: 'fly' }
	};
	const keys = Object.keys(species);
	const seed = roomSeed(7, 3, -2);
	assert.deepEqual(cast(seed, keys, species), cast(seed, keys, species));
	assert.notEqual(roomSeed(7, 3, -2), roomSeed(7, -2, 3));
	const seen = new Set();
	for (let n = 0; n < 200; n++) {
		const chosen = cast(roomSeed(n, n * 3, -n), keys, species);
		assert.equal(new Set(chosen.map((c) => c.key)).size, chosen.length, 'no species twice');
		assert.ok(chosen.every((c) => c.count >= 1 && c.count <= 4 && c.key !== 'bee' && c.key !== 'ghost'));
		assert.ok(chosen.filter((c) => c.key === 'fox').every((c) => c.count === 1));
		for (const c of chosen) seen.add(c.key);
	}
	assert.deepEqual([...seen].sort(), keys.filter((k) => k !== 'bee').sort());
	assert.deepEqual(cast(seed, ['unknown'], species), []);
	// Young come only with their mother.
	const families = Array.from({ length: 200 }, (_, n) => cast(n, keys, species, { cow: 'mouse' })).flat();
	assert.ok(families.every((c) => c.key !== 'mouse' && (c.young === undefined || (c.key === 'cow' && c.young === 'mouse'))));
	const cows = families.filter((c) => c.key === 'cow');
	assert.ok(cows.some((c) => c.young) && cows.some((c) => !c.young));
	const roll = dice(1);
	assert.ok(Array.from({ length: 1000 }, roll).every((v) => v >= 0 && v < 1));
	// A favoured species comes before the others of its guild.
	for (let n = 0; n < 200; n++) {
		const chosen = cast(n, keys, species, {}, (key) => key === 'deer' || key === 'jay').map((c) => c.key);
		assert.ok(chosen.includes('deer') && chosen.includes('jay'), chosen.join());
		assert.equal(new Set(chosen).size, chosen.length);
	}
	assert.ok(Array.from({ length: 200 }, (_, n) => cast(n, keys, species, {}, (key) => key === 'deer')).some((chosen) => chosen.some((c) => c.key === 'cow')));
});

test('terrain is sampled once and read between the samples', () => {
	let samples = 0;
	// A slope in x with a pond 1 m deep where x < -1.
	const land = terrain(4, (x, y) => (samples++, [x, x < -1 ? x + 1 : NaN]));
	assert.equal(samples, 81);
	assert.equal(land.floor(0.25, 1.3), 0.25);
	assert.equal(land.floor(9, 0), 2, 'outside the room the edge continues');
	assert.equal(land.water(1, 0), 1, 'dry ground is its own water level');
	assert.ok(Math.abs(land.depth(-1.5, 0) - 1) < 1e-6);
	assert.equal(land.depth(1.5, 0), 0);
	assert.equal(land.wet, 18 / 81);
	assert.ok(land.solid(0, 0));
	const empty = terrain(4, () => [NaN, NaN]);
	assert.deepEqual([empty.floor(0, 0), empty.solid(0, 0), empty.wet], [0, false, 0]);
	// A hole has no floor. Its rim keeps the height beside it.
	const holed = terrain(4, (x, y) => [Math.hypot(x, y) < 0.6 ? NaN : 3, NaN]);
	assert.deepEqual([holed.solid(0, 0), holed.solid(0.4, 0), holed.solid(1, 0), holed.floor(0, 0)], [false, false, true, 3]);
	// Somebody digs. A row sampled again follows the room.
	let dug = false;
	const worked = terrain(4, (x, y) => [dug && Math.hypot(x, y) < 0.6 ? NaN : 3, NaN]);
	dug = true;
	assert.ok(worked.solid(0, 0));
	for (let j = 0; j < worked.rows; j++) worked.row(j);
	assert.deepEqual([worked.rows, worked.solid(0, 0), worked.solid(1, 0)], [9, false, true]);
	// A hillside of 3 in 4 whichever way it faces, and a wall 2 m high at x = 0.
	for (const [dx, dy] of [[0.75, 0], [0, 0.75], [0.6, 0.45]]) {
		assert.ok(Math.abs(terrain(4, (x, y) => [x * dx + y * dy, NaN]).steep(0.3, -0.7, 0) - 0.75) < 1e-6);
	}
	const walled = terrain(8, (x) => [x < 0 ? 0 : 2, NaN]);
	assert.deepEqual([walled.steep(-0.25, 0, 0), walled.steep(-1.2, 0, 0.5), walled.steep(-1.2, 0, 1), walled.steep(3, 3, 1.5)], [4, 0, 4, 0]);
	// Two corners up and two down are steep, though they are level on average.
	assert.equal(terrain(1, (x, y) => [Math.abs(Math.round(x * 2) + Math.round(y * 2)) % 2, NaN]).steep(0.25, -0.25, 0), 2 * Math.SQRT2);
});

const glb = (scenes) => {
	const floats = new Float32Array([0, 0, 0, 1, 0, 0, 0, 1, 0]);
	return writeGlb({
		asset: { version: '2.0', extras: { license: 'MIT' } },
		scenes: scenes.map((key, i) => ({ nodes: [i], extras: { key } })),
		nodes: scenes.map((key, i) => ({ mesh: i, name: key })),
		meshes: scenes.map(() => ({ primitives: [{ attributes: { POSITION: 0 }, material: 0 }] })),
		materials: [{ name: 'coat' }],
		accessors: [{ bufferView: 0, componentType: 5126, count: 3, type: 'VEC3', min: [0, 0, 0], max: [1, 1, 0] }],
		bufferViews: [{ buffer: 0, byteOffset: 0, byteLength: floats.byteLength }],
		buffers: [{ byteLength: floats.byteLength }]
	}, new Uint8Array(floats.buffer));
};

test('a pack splits into one file per species and keeps its licence', () => {
	const files = splitGlb(glb(['red-fox', 'badger']));
	assert.deepEqual(files.map(([key]) => key), ['red-fox', 'badger']);
	for (const [key, bytes] of files) {
		const { gltf, bin } = readGlb(bytes);
		assert.deepEqual(gltf.scenes, [{ nodes: [0], extras: { key } }]);
		assert.equal(gltf.asset.extras.license, 'MIT');
		assert.equal(gltf.nodes.length, 1);
		assert.equal(gltf.meshes.length, 1);
		assert.deepEqual(Array.from(new Float32Array(bin.buffer, bin.byteOffset + gltf.bufferViews[0].byteOffset, 9)), [0, 0, 0, 1, 0, 0, 0, 1, 0]);
	}
	assert.throws(() => splitGlb(glb(['../escape'])), /key/i);
	assert.throws(() => splitGlb(new Uint8Array(40)), /glTF/);
	assert.deepEqual(files.map(([, , more]) => more), [{ far: false, picture: undefined }, { far: false, picture: undefined }]);
});

test('a textured model gives up its picture and keeps its place in it', () => {
	const floats = new Uint8Array(new Float32Array([0, 0, 0, 1, 0, 0, 0, 1, 0]).buffer);
	const uvs = new Uint8Array(new Uint16Array([0, 0, 65535, 0, 0, 65535]).buffer);
	const jpeg = new Uint8Array([0xff, 0xd8, 0xff, 0xe0, 1, 2, 3]);
	const bin = new Uint8Array(36 + 12 + 8);
	bin.set(floats, 0);
	bin.set(uvs, 36);
	bin.set(jpeg, 48);
	const source = {
		asset: { version: '2.0' },
		scenes: [{ nodes: [0], extras: { key: 'horse', lod: 0 } }, { nodes: [1], extras: { key: 'horse', lod: 1 } }],
		nodes: [{ mesh: 0 }, { mesh: 1 }],
		meshes: [{ primitives: [{ attributes: { POSITION: 0, TEXCOORD_0: 1 }, material: 0 }] }, { primitives: [{ attributes: { POSITION: 0 }, material: 1 }] }],
		materials: [{ name: 'coat', doubleSided: true, pbrMetallicRoughness: { roughnessFactor: 0.79, baseColorTexture: { index: 0 } } }, { name: 'coat' }],
		textures: [{ source: 0 }],
		images: [{ bufferView: 2, mimeType: 'image/jpeg' }],
		accessors: [{ bufferView: 0, componentType: 5126, count: 3, type: 'VEC3' }, { bufferView: 1, componentType: 5123, normalized: true, count: 3, type: 'VEC2' }],
		bufferViews: [{ buffer: 0, byteLength: 36 }, { buffer: 0, byteOffset: 36, byteLength: 12 }, { buffer: 0, byteOffset: 48, byteLength: 7 }],
		buffers: [{ byteLength: bin.length }]
	};
	const [[, near, fine], [, far, coarse]] = splitGlb(writeGlb(source, bin));
	assert.deepEqual([fine.far, coarse.far, coarse.picture], [false, true, undefined]);
	assert.deepEqual(Array.from(fine.picture), Array.from(jpeg));
	const { gltf, bin: kept } = readGlb(near);
	assert.deepEqual(gltf.materials, [{ name: 'coat', doubleSided: true, pbrMetallicRoughness: { roughnessFactor: 0.79 } }]);
	assert.deepEqual([gltf.textures, gltf.images, gltf.bufferViews.length], [undefined, undefined, 2]);
	const at = gltf.bufferViews[gltf.accessors[gltf.meshes[0].primitives[0].attributes.TEXCOORD_0].bufferView].byteOffset;
	assert.deepEqual(Array.from(kept.subarray(at, at + 12)), Array.from(uvs));
	assert.equal(readGlb(far).gltf.bufferViews.length, 1);
	// Only a base colour is understood, and only as a JPEG.
	const other = (change) => writeGlb(change(structuredClone(source)), bin);
	assert.throws(() => splitGlb(other((g) => ((g.materials[0].normalTexture = { index: 0 }), g))), /not a base colour/);
	assert.throws(() => splitGlb(other((g) => ((g.images[0].mimeType = 'image/webp'), g))), /unusable/);
});

test('positions and normals are rounded to a grid and everything else is kept', () => {
	const floats = new Float32Array([0.1, -2.00001, 3.3, 1, 0, 0, 0.7071, 0.7071, 0, 0.5, 0.25, 0.125]);
	const accessor = (byteOffset) => ({ bufferView: 0, byteOffset, componentType: 5126, count: 2, type: 'VEC3' });
	const source = writeGlb({
		asset: { version: '2.0' },
		meshes: [{ primitives: [{ attributes: { POSITION: 0, NORMAL: 0, COLOR_0: 1 } }] }],
		accessors: [{ ...accessor(0), min: [0.1, -2.00001, 0], max: [1, 0, 3.3] }, accessor(24)],
		bufferViews: [{ buffer: 0, byteLength: 48 }],
		buffers: [{ byteLength: 48 }]
	}, new Uint8Array(floats.buffer));
	const kept = source.slice();
	const { gltf, bin } = readGlb(coarsen(source));
	assert.deepEqual(source, kept, 'the source is not changed');
	const out = new Float32Array(bin.buffer, bin.byteOffset, 12);
	// A position shared with a normal is rounded once, to the finer grid.
	assert.deepEqual(Array.from(out.subarray(0, 6)), [410 / 4096, -2, 13517 / 4096, 1, 0, 0]);
	assert.deepEqual(Array.from(out.subarray(6)), [floats[6], floats[7], 0, 0.5, 0.25, 0.125], 'colours are untouched');
	assert.deepEqual([gltf.accessors[0].min, gltf.accessors[0].max], [[410 / 4096, -2, 0], [1, 0, 13517 / 4096]]);
	assert.equal(gltf.accessors[1].min, undefined);
	assert.throws(() => coarsen(writeGlb({ ...gltf, accessors: [{ ...gltf.accessors[0], componentType: 5123 }] }, bin)), /POSITION/);
});

test('only the three.js imports are rewritten and unsupported packs stay behind', () => {
	const source = `import { Vector3 } from 'three'\nimport {a} from "three/addons/utils/x.js"\nimport './three.js'\nconst from = 'three'`;
	assert.equal(relink(source, '../three/core.js', '../three/'), `import { Vector3 } from '../three/core.js'\nimport {a} from "../three/utils/x.js"\nimport './three.js'\nconst from = 'three'`);
	assert.deepEqual(['insects-flies.glb', 'animals-marine-far.glb', 'animals-freshwater.glb', 'animals-coast.glb', 'animals-hedges.glb', 'animals-farm-far.glb'].map(withheld), [true, true, true, true, false, false]);
});

const fauna = new URL('../public/mobpit-renderer/fauna/', import.meta.url);
const built = existsSync(new URL('index.json', fauna));

// The real animals, simulation and loader against a renderer that only
// counts. A flat floor at 1 m, with 15 cm of water over its western part.
test('a woodland room fills with posed animals that react to a player', { skip: !built && 'run `npm run build:renderer`', timeout: 120_000 }, async () => {
	const read = async (url) => {
		const bytes = await readFile(new URL(url));
		return bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength);
	};
	const models = new Map();
	const coats = new Set();
	const posed = new Map();
	let cleared = 0;
	const view = {
		faunaCoat: (kind) => void coats.add(kind),
		faunaModel(key, level, count, positions, normals, colors, indices, joints, weights, surface, uvs, coat, tiles) {
			assert.equal(uvs.length, coat || tiles ? (positions.length / 3) * 2 : 0);
			// A picture is laid out once. Tiles repeat.
			assert.ok(tiles ? uvs.every(Number.isFinite) : uvs.every((v) => v >= 0 && v <= 1));
			assert.ok(!tiles || (coats.has(tiles) && !coat), `${key} names tiles the renderer has`);
			assert.equal(surface[2] > 0, !!tiles);
			assert.equal(positions.length, normals.length);
			assert.equal(positions.length, colors.length);
			assert.equal(joints.length / 4, positions.length / 3);
			assert.equal(weights.length, joints.length);
			assert.ok(joints.every((j) => j < count));
			assert.ok(indices.every((i) => i < positions.length / 3));
			assert.ok(colors.every((c) => c >= 0 && c <= 1));
			assert.equal(surface.length, 3);
			models.set(`${key}/${level}`, { bones: count, triangles: indices.length / 3, coat });
		},
		faunaSpawn: (key) => (posed.set(posed.size + 1, { key, frames: 0 }), posed.size),
		faunaPose(id, level, palette) {
			const animal = posed.get(id);
			if (!palette.length) return false;
			assert.equal(palette.length, models.get(`${animal.key}/${level}`).bones * 16);
			assert.ok(palette.every(Number.isFinite), `${animal.key} has a finite palette`);
			Object.assign(animal, { level, frames: animal.frames + 1, x: palette[12], up: palette[13], y: -palette[14] });
			return true;
		},
		faunaClear: () => (cleared++, posed.clear()),
		faunaGround: (x) => new Float32Array([1, x < -6 ? 1.15 : NaN])
	};
	const room = { seed: 11, x: 4, y: -9, size: 40, biome: 2, city: false, obstacles: [{ x: 0, y: 0, r: 3 }] };
	const noon = { hour: 13, year: 0.3, weather: 'fair' };
	const life = wildlife(fauna.href, { read, picture: async (jpeg) => ({ jpeg }) });
	const far = { id: 'me', x: 18, y: 18 };
	// Nothing enters before the renderer has a floor.
	const unbuilt = { ...view, faunaGround: () => new Float32Array([NaN, NaN]) };
	for (const deadline = Date.now() + 1500; Date.now() < deadline;) {
		life.frame(unbuilt, room, noon, 1 / 60, far, [far]);
		await new Promise((resolve) => setTimeout(resolve, 50));
	}
	assert.equal(life.animals().length, 0);
	const deadline = Date.now() + 60_000;
	while (!life.animals().length && Date.now() < deadline) {
		life.frame(view, room, noon, 1 / 60, far, [far]);
		await new Promise((resolve) => setTimeout(resolve, 20));
	}
	assert.ok(life.animals().length >= 4, `${life.animals().length} animals`);
	const species = new Set(life.animals().map((animal) => animal.key));
	assert.ok(species.size >= 3, [...species].join());
	for (let n = 0; n < 600; n++) life.frame(view, room, noon, 1 / 60, far, [far]);
	const animals = [...posed.values()];
	assert.ok(animals.filter((a) => a.frames > 100).length >= life.animals().length - 2, 'nearly every animal is drawn');
	for (const a of animals.filter((a) => a.frames)) {
		assert.ok(Math.abs(a.x) < 20 && Math.abs(a.y) < 20, `${a.key} stays in the room`);
		assert.ok(a.up > 0.9 && a.up < 14, `${a.key} is at ${a.up}`);
		assert.ok(Math.hypot(a.x, a.y) > 2.5, `${a.key} keeps out of the rock`);
	}
	// Only long legs wade. A blackbird stays on the bank or flies over.
	for (const a of life.animals().filter((a) => a.x < -6.5)) assert.ok(a.up - 1 > 0.3, `${a.key} stands in the water`);
	// A woodland shows its textured species. Walk up to a bison: it is drawn
	// in detail, with its picture, and moves off. (A mole would dig in.)
	const target = animals.find((a) => a.frames && a.key === 'european-bison');
	assert.ok(target, [...species].join());
	const before = { x: target.x, y: target.y };
	const close = { id: 'me', x: before.x + 0.6, y: before.y };
	for (let n = 0; n < 900; n++) {
		life.frame(view, room, noon, 1 / 60, close, [close]);
		// Let the near meshes arrive, as they would between frames.
		if (n % 30 === 0) await new Promise((resolve) => setTimeout(resolve, 20));
	}
	assert.ok(models.get('european-bison/0')?.coat, 'the near mesh was registered with its picture');
	assert.ok(Math.hypot(target.x - before.x, target.y - before.y) > 0.5, `${target.key} moved away`);
	// Another room replaces the stage.
	const clears = cleared;
	life.frame(view, { ...room, x: 5 }, noon, 1 / 60, far, [far]);
	assert.ok(cleared > clears);
	assert.equal(life.animals().length, 0);
});

// A renderer with a flat dry floor that keeps nothing.
const plain = () => {
	let spawned = 0;
	return { faunaModel() {}, faunaCoat() {}, faunaSpawn: () => ++spawned, faunaPose: (id, level, palette) => palette.length > 0, faunaRemove() {}, faunaClear() {}, faunaGround: () => new Float32Array([0, NaN]) };
};
const file = async (url) => {
	const bytes = await readFile(new URL(url));
	return bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength);
};
/** Frames without time until the room has its animals. */
async function arrive(life, view, room, conditions, observers) {
	for (const deadline = Date.now() + 60_000; !life.animals().length && Date.now() < deadline;) {
		life.frame(view, room, conditions, 0, undefined, observers);
		await new Promise((resolve) => setTimeout(resolve, 20));
	}
	return life.animals();
}
/** Stand beside the first animal until `done`. */
async function approach(life, view, room, conditions, done) {
	await arrive(life, view, room, conditions, []);
	for (let n = 0; n < 400 && !done(); n++) {
		const [{ x, y }] = life.animals();
		life.frame(view, room, conditions, 1 / 60, { id: 'me', x: x + 1, y }, []);
		await new Promise((resolve) => setTimeout(resolve, 10));
	}
}

test('a herd makes room for a player without moving the other herds', { skip: !built && 'run `npm run build:renderer`', timeout: 120_000 }, async () => {
	const room = { seed: 11, x: 4, y: -9, size: 40, biome: 2, city: false, obstacles: [] };
	const noon = { hour: 13, year: 0.3, weather: 'fair' };
	const alone = await arrive(wildlife(fauna.href, { read: file }), plain(), room, noon, []);
	assert.ok(new Set(alone.map((a) => a.key)).size >= 3);
	const again = await arrive(wildlife(fauna.href, { read: file }), plain(), room, noon, []);
	assert.deepEqual(again, alone, 'the same room starts the same');
	// Somebody stands where the first herd would start.
	const first = alone[0];
	const crowded = await arrive(wildlife(fauna.href, { read: file }), plain(), room, noon, [{ id: 'p', x: first.x, y: first.y }]);
	// A herd spreads 3.5 m from its centre, and a centre keeps 7 m from a player.
	const near = new Set(alone.filter((a) => Math.hypot(a.x - first.x, a.y - first.y) < 11).map((a) => a.key));
	const others = (animals) => animals.filter((a) => !near.has(a.key));
	assert.ok(new Set(others(alone).map((a) => a.key)).size >= 2);
	assert.deepEqual(others(crowded), others(alone));
	const moved = crowded.find((a) => a.key === first.key);
	assert.ok(Math.hypot(moved.x - first.x, moved.y - first.y) > 2, `${first.key} started ${Math.hypot(moved.x - first.x, moved.y - first.y)} m away`);
});

test('animals keep off a cliff, however a player drives them', { skip: !built && 'run `npm run build:renderer`', timeout: 120_000 }, async () => {
	const room = { seed: 3, x: 0, y: 0, size: 40, biome: 2, city: false, obstacles: [] };
	const noon = { hour: 13, year: 0.3, weather: 'fair' };
	// Terraces 7 m wide, each 4 m above the last across one metre.
	const along = (x) => (x + 20) % 8;
	const view = { ...plain(), faunaGround: (x) => new Float32Array([4 * Math.floor((x + 20) / 8) + 4 * Math.max(along(x) - 7, 0), NaN]) };
	const life = wildlife(fauna.href, { read: file, only: ['european-bison', 'red-deer', 'red-fox'] });
	const start = (await arrive(life, view, room, noon, [])).map((a) => ({ ...a }));
	assert.equal(start.length, 6);
	let farthest = 0;
	for (let n = 0; n < 3600; n++) {
		// Somebody walks up to each animal in turn, from the lower side.
		const chased = life.animals()[Math.floor(n / 600)];
		const player = { id: 'me', x: chased.x - 1, y: chased.y };
		life.frame(view, room, noon, 1 / 30, player, [player]);
		for (const [i, a] of life.animals().entries()) {
			assert.ok(along(a.x) <= 7, `${a.key} stands on the cliff at ${a.x}`);
			farthest = Math.max(farthest, Math.hypot(a.x - start[i].x, a.y - start[i].y));
		}
	}
	assert.ok(farthest > 5, `the farthest went ${farthest} m`);
});

test('a bird that fled lands, and does not watch from the air', { skip: !built && 'run `npm run build:renderer`', timeout: 120_000 }, async () => {
	const room = { seed: 3, x: 0, y: 0, size: 40, biome: 2, city: false, obstacles: [] };
	const noon = { hour: 13, year: 0.3, weather: 'fair' };
	const life = wildlife(fauna.href, { read: file, only: ['black-grouse', 'wood-pigeon', 'grey-partridge'] });
	const view = plain();
	await arrive(life, view, room, noon, []);
	const player = { id: 'me', x: 0, y: 0 };
	// How high each is when it stands, and where it was a second ago.
	const stands = life.animals().map((a) => a.up);
	const before = [];
	let [flown, hung] = [0, 0];
	for (let n = 0; n < 3600; n++) {
		// Somebody follows the first bird to 3 m from it, as one does to look at it.
		const [first] = life.animals();
		const far = Math.hypot(first.x - player.x, first.y - player.y);
		if (far > 3) [player.x, player.y] = [player.x + (first.x - player.x) / far / 10, player.y + (first.y - player.y) / far / 10];
		life.frame(view, room, noon, 1 / 30, player, [player]);
		if (n % 30) continue;
		for (const [i, a] of life.animals().entries()) {
			stands[i] = Math.min(stands[i], a.up);
			const was = before[i];
			before[i] = { ...a };
			if (!was || a.up - stands[i] < 0.3) continue;
			flown++;
			if (Math.hypot(a.x - was.x, a.y - was.y, a.up - was.up) < 0.01) hung++;
		}
	}
	assert.ok(flown > 10, `birds were in the air ${flown} times`);
	assert.equal(hung, 0, `a bird kept still in the air ${hung} times of ${flown}`);
});

test('animals move a little every frame, also far from the player', { skip: !built && 'run `npm run build:renderer`', timeout: 120_000 }, async () => {
	const room = { seed: 11, x: 4, y: -9, size: 40, biome: 2, city: false, obstacles: [] };
	const noon = { hour: 13, year: 0.3, weather: 'fair' };
	// Where the renderer is told each animal's first bone is, frame by frame.
	const tracks = new Map();
	const view = { ...plain(), faunaPose: (id, level, bones) => (bones.length && (tracks.get(id) ?? tracks.set(id, []).get(id)).push([bones[12], bones[14]]), true) };
	const life = wildlife(fauna.href, { read: file });
	// The player stands in a corner, far from most of them. Four frames to a step of animaJS.
	const corner = { id: 'me', x: 19, y: 19 };
	await arrive(life, view, room, noon, [corner]);
	for (let n = 0; n < 2400; n++) life.frame(view, room, noon, 1 / 120, corner, [corner]);
	let [longest, underWay, still] = [0, 0, 0];
	for (const track of tracks.values()) {
		const steps = track.slice(1).map(([x, z], i) => Math.hypot(x - track[i][0], z - track[i][1]));
		longest = Math.max(longest, ...steps);
		for (let i = 4; i + 4 < track.length; i++) {
			// Under way: 2 cm in eight frames is a slow walk.
			if (Math.hypot(track[i + 4][0] - track[i - 4][0], track[i + 4][1] - track[i - 4][1]) < 0.02) continue;
			underWay++;
			if (steps[i] < 1e-7) still++;
		}
	}
	assert.ok(underWay > 2000, `${underWay} frames under way`);
	// Drawn at its last step an animal stands still three frames in four.
	assert.ok(still < underWay / 20, `${still} of ${underWay} frames under way moved nothing`);
	// The fastest runs 14 m/s, 12 cm a frame. A step of a far animal undrawn is 0.3 m and more.
	assert.ok(longest < 0.15, `an animal moved ${longest.toFixed(2)} m in one frame`);
});

test('a fawn that grows up gets the body of a deer', { skip: !built && 'run `npm run build:renderer`', timeout: 120_000 }, async () => {
	const room = { seed: 11, x: 4, y: -9, size: 40, biome: 2, city: false, obstacles: [] };
	const noon = { hour: 13, year: 0.5, weather: 'fair' };
	const [count, species] = [new Map(), new Map()];
	const view = {
		...plain(),
		faunaModel: (key, level, bones) => void count.set(`${key}/${level}`, bones),
		faunaSpawn: (key) => (species.set(species.size + 1, key), species.size),
		faunaRemove: (id) => void species.set(id, undefined),
		// The renderer refuses a palette that is not for the model of the animal.
		faunaPose(id, level, palette) {
			if (palette.length) assert.equal(palette.length / 16, count.get(`${species.get(id)}/${level}`), `${species.get(id)}`);
			return palette.length > 0;
		}
	};
	const life = wildlife(fauna.href, { read: file, only: ['roe-fawn'] });
	const keys = () => life.animals().map((animal) => animal.key);
	await arrive(life, view, room, noon, []);
	assert.deepEqual(keys(), ['roe-fawn', 'roe-fawn']);
	for (let n = 0; n < 12_000 && keys().includes('roe-fawn'); n++) life.frame(view, room, noon, 0.1, undefined, []);
	assert.ok(keys().every((key) => ['roe-deer', 'roe-doe'].includes(key)), `${keys()}`);
	life.frame(view, room, noon, 0.1, undefined, []);
	assert.deepEqual([...species.values()].filter(Boolean).sort(), keys().sort());
});

test('horses across a hillside stand upright with their hooves on it', { skip: !built && 'run `npm run build:renderer`', timeout: 120_000 }, async () => {
	const room = { seed: 3, x: 0, y: 0, size: 40, biome: 2, city: false, obstacles: [] };
	const noon = { hour: 13, year: 0.3, weather: 'fair' };
	/** Two horses after 1.5 s on ground that rises `rise` metres a metre to the north: how
	 * far each leans, and its lowest vertex on its uphill and its downhill side, over the ground. */
	async function standing(rise) {
		const meshes = new Map();
		const drawn = new Map();
		const view = {
			...plain(),
			faunaGround: (x, y) => new Float32Array([rise * y, NaN]),
			faunaModel: (key, level, count, positions, normals, colors, indices, joints, weights) => void meshes.set(`${key}/${level}`, { positions: positions.slice(), joints: joints.slice(), weights: weights.slice() }),
			faunaPose: (id, level, bones) => (drawn.set(id, { level, bones: bones.slice() }), true)
		};
		const life = wildlife(fauna.href, { read: file, only: ['horse'] });
		await arrive(life, view, room, noon, []);
		// They start asleep on their feet.
		for (let n = 0; n < 45; n++) life.frame(view, room, noon, 1 / 30, undefined, []);
		assert.deepEqual(life.animals().map((animal) => animal.key), ['horse', 'horse']);
		assert.equal(drawn.size, 2, 'both horses are drawn');
		return [...drawn.values()].map(({ level, bones: m }, i) => {
			const { positions, joints, weights } = meshes.get(`horse/${level}`);
			// Every vertex where the renderer draws it.
			const over = [];
			for (let v = 0; v < positions.length / 3; v++) {
				const p = [0, 0, 0];
				for (let k = 0; k < 4; k++) {
					const [w, at] = [weights[v * 4 + k], joints[v * 4 + k] * 16];
					for (let r = 0; r < 3; r++) p[r] += w * (m[at + r] * positions[v * 3] + m[at + 4 + r] * positions[v * 3 + 1] + m[at + 8 + r] * positions[v * 3 + 2] + m[at + 12 + r]);
				}
				over.push({ north: -p[2], height: p[1] - rise * -p[2] });
			}
			const middle = over.reduce((sum, { north }) => sum + north, 0) / over.length;
			const lowest = (sign) => Math.min(...over.filter(({ north }) => (north - middle) * sign > 0.05).map(({ height }) => height));
			return { lean: life.animals()[i].lean, uphill: lowest(1), downhill: lowest(-1) };
		});
	}
	const [level, sloped] = [await standing(0), await standing(0.3)];
	for (const [i, horse] of sloped.entries()) {
		assert.ok(Math.abs(horse.lean) < 1e-6, `horse ${i} leans ${horse.lean}`);
		// animaJS rests a hind hoof on its toe, a little into the ground. No more than on the level.
		for (const side of ['uphill', 'downhill']) {
			assert.ok(Math.abs(level[i][side]) < 0.1, `horse ${i} on the level: ${level[i][side]}`);
			assert.ok(Math.abs(horse[side] - level[i][side]) < 0.03, `horse ${i}: the ${side} hooves are ${(horse[side] * 100).toFixed(1)} cm over the hillside and ${(level[i][side] * 100).toFixed(1)} cm over level ground`);
		}
	}
});

test('a species that arrives in detail goes on standing on a hillside', { skip: !built && 'run `npm run build:renderer`', timeout: 120_000 }, async () => {
	const room = { seed: 3, x: 0, y: 0, size: 40, biome: 2, city: false, obstacles: [] };
	const noon = { hour: 13, year: 0.3, weather: 'fair' };
	const levels = [];
	const view = { ...plain(), faunaGround: (x, y) => new Float32Array([0.3 * y, NaN]), faunaModel: (key, level) => void levels.push(level), faunaPose: (id, level, bones) => (levels.push(level), bones.length > 0) };
	const life = wildlife(fauna.href, { read: file, picture: async () => ({}), only: ['horse'] });
	// The near level brings a far level of its own, which the renderer has under the
	// same name. That one is drawn until the picture of the near level is decoded.
	await approach(life, view, room, noon, () => levels.includes(0));
	const [{ x, y }] = life.animals();
	for (let n = 0; n < 30; n++) life.frame(view, room, noon, 1 / 30, { id: 'me', x: x + 1, y }, []);
	assert.equal(levels.at(-1), 0, 'a horse is drawn in detail');
	for (const horse of life.animals()) assert.ok(Math.abs(horse.lean) < 1e-6, `a horse leans ${horse.lean}`);
});

test('a standing animal takes the slope between its feet, not of the furrow under it', { skip: !built && 'run `npm run build:renderer`', timeout: 120_000 }, async () => {
	const room = { seed: 5, x: 0, y: 0, size: 40, biome: 2, city: false, obstacles: [] };
	const noon = { hour: 13, year: 0.3, weather: 'fair' };
	// Furrows a metre apart and 15 cm deep: every half metre slopes 17 degrees, north or south.
	// One of these horses stands with its middle on such a slope, and by it alone would pitch 13 degrees.
	const drawn = new Set();
	const view = { ...plain(), faunaGround: (x, y) => new Float32Array([0.15 * (Math.round(y * 2) & 1), NaN]), faunaPose: (id, level, bones) => (bones.length && drawn.add(id), bones.length > 0) };
	const life = wildlife(fauna.href, { read: file, only: ['horse'] });
	await arrive(life, view, room, noon, []);
	for (let n = 0; n < 45; n++) life.frame(view, room, noon, 1 / 30, undefined, []);
	assert.deepEqual([life.animals().length, drawn.size], [2, 2], 'both horses are there and drawn');
	for (const horse of life.animals()) assert.ok(Math.abs(horse.lean) < 1e-6 && Math.abs(horse.pitch) < 0.1, `a horse leans ${horse.lean} and pitches ${horse.pitch}`);
});

test('a model that failed to download is asked for again on the next visit', { skip: !built && 'run `npm run build:renderer`', timeout: 120_000 }, async (t) => {
	t.mock.method(console, 'warn', () => {});
	const room = { seed: 11, x: 4, y: -9, size: 40, biome: 2, city: false, obstacles: [] };
	const noon = { hour: 13, year: 0.3, weather: 'fair' };
	const view = plain();
	const wanted = (await arrive(wildlife(fauna.href, { read: file }), view, room, noon, []))[0].key;
	let failures = 0;
	const life = wildlife(fauna.href, { read: (url) => (url.endsWith(`/${wanted}-far.glbz`) && !failures++ ? Promise.reject(new Error('offline')) : file(url)) });
	const keys = async () => new Set((await arrive(life, view, room, noon, [])).map((a) => a.key));
	assert.ok(!(await keys()).has(wanted));
	life.frame(view, undefined, noon, 0, undefined, []);
	assert.equal(life.animals().length, 0);
	assert.ok((await keys()).has(wanted));
	assert.equal(failures, 2);
});

test('a textured species is drawn in detail once its picture is decoded', { skip: !built && 'run `npm run build:renderer`', timeout: 120_000 }, async (t) => {
	const warn = t.mock.method(console, 'warn', () => {});
	const room = { seed: 3, x: 0, y: 0, size: 40, biome: 3, city: false, obstacles: [] };
	const noon = { hour: 13, year: 0.3, weather: 'fair' };
	const renderer = () => {
		const models = [];
		return { ...plain(), models, faunaModel: (key, level, ...rest) => void models.push({ key, level, uvs: rest.at(-3), coat: rest.at(-2), tiles: rest.at(-1) }) };
	};
	const pictures = [];
	const picture = async (jpeg) => (pictures.push(new Uint8Array(jpeg).subarray(0, 2).join()), { picture: pictures.length });
	const life = wildlife(fauna.href, { read: file, picture, only: ['horse', 'nothing'] });
	const first = renderer();
	const near = (view) => view.models.find((m) => m.level === 0);
	await approach(life, first, room, noon, () => near(first));
	assert.deepEqual(life.animals().map((a) => a.key), ['horse', 'horse']);
	assert.deepEqual(first.models.find((m) => m.level === 1).uvs.length, 0, 'the far level has vertex colours only');
	assert.ok(near(first).uvs.length > 50_000);
	assert.deepEqual(near(first).coat, { picture: 1 });
	assert.equal(near(first).tiles, '', 'a picture is all the coat it has');
	// A JPEG, as it was downloaded.
	assert.deepEqual(pictures, ['255,216']);
	// A renderer closes its pictures, so the next one gets its own.
	const second = renderer();
	await approach(life, second, room, noon, () => near(second));
	assert.deepEqual(near(second).coat, { picture: 2 });
	// Without a picture the animal keeps its far level.
	const blind = wildlife(fauna.href, { read: file, picture: () => Promise.reject(new Error('no decoder')), only: ['horse'] });
	const third = renderer();
	await approach(blind, third, room, noon, () => warn.mock.callCount() > 0);
	for (let n = 0; n < 30; n++) await approach(blind, third, room, noon, () => true);
	assert.equal(near(third), undefined);
	assert.ok(third.models.some((m) => m.level === 1));
	assert.match(String(warn.mock.calls[0].arguments[0]), /No coat for horse/);
});

// The renderer refuses a model with a wrong joint or number, and one
// material draws an animal, so every species is tried.
test('every shipped species becomes one mesh with its close detail', { skip: !built && 'run `npm run build:renderer`', timeout: 240_000 }, async () => {
	const [{ animalLibrary }, { addCloseDetail }, { GLTFLoader }] = await Promise.all(
		['anima/index.js', 'anima/detail.js', 'three/loaders/GLTFLoader.js'].map((path) => import(new URL(path, fauna).href)));
	const parse = async (name) => {
		const glb = gunzipSync(await readFile(new URL(`glb/${name}.glbz`, fauna)));
		return new GLTFLoader().parseAsync(glb.buffer.slice(glb.byteOffset, glb.byteOffset + glb.byteLength), '');
	};
	const { species } = JSON.parse(await readFile(new URL('index.json', fauna), 'utf8'));
	const tally = { strands: 0, tiles: 0 };
	const kinds = new Set();
	for (const [key, shipped] of Object.entries(species)) {
		const level = animalLibrary(await parse(key), await parse(`${key}-far`)).get(key);
		const [plainer, m] = [mesh(level), mesh(fur(addCloseDetail, level))];
		const vertices = m.positions.length / 3;
		assert.ok(m.positions.every(Number.isFinite) && m.normals.every(Number.isFinite) && m.uvs.every(Number.isFinite), `${key} is finite`);
		assert.ok(m.colors.every((c) => c >= 0 && c <= 1), `${key} keeps its colours in range`);
		assert.ok(m.joints.every((j) => j < m.bones) && m.indices.every((i) => i < vertices), `${key} points at its own bones and vertices`);
		assert.equal(m.bones, plainer.bones, key);
		assert.deepEqual(Array.from(m.surface.subarray(0, 2)), Array.from(plainer.surface.subarray(0, 2)), `${key} keeps its roughness`);
		assert.ok(m.indices.length >= plainer.indices.length, key);
		assert.equal(m.uvs.length, m.tiles || shipped.coat ? vertices * 2 : 0, `${key} has uvs for a picture or tiles only`);
		assert.ok(!(m.tiles && shipped.coat), `${key} has a picture or tiles`);
		assert.equal(m.surface[2] > 0 && m.surface[2] <= 2, !!m.tiles, `${key} has a relief of ${m.surface[2]}`);
		if (m.tiles) assert.deepEqual([m.tiles.pigment.length, m.tiles.relief.length], [256 * 256 * 4, 256 * 256 * 4], key);
		if (m.tiles) kinds.add(m.tiles.kind);
		tally.strands += m.indices.length > plainer.indices.length;
		tally.tiles += !!m.tiles;
	}
	assert.deepEqual(tally, { strands: 202, tiles: 119 });
	assert.deepEqual([...kinds].sort(), ['fleece coat', 'fur coat', 'hide coat', 'short coat']);
});

test('a plain mammal near by wears strands and a tiled coat, and a bird wears strands', { skip: !built && 'run `npm run build:renderer`', timeout: 120_000 }, async () => {
	const room = { seed: 3, x: 0, y: 0, size: 40, biome: 2, city: false, obstacles: [] };
	const noon = { hour: 13, year: 0.3, weather: 'fair' };
	const [{ animalLibrary }, { GLTFLoader }] = await Promise.all([import(new URL('anima/index.js', fauna).href), import(new URL('three/loaders/GLTFLoader.js', fauna).href)]);
	const parse = async (name) => {
		const glb = gunzipSync(await readFile(new URL(`glb/${name}.glbz`, fauna)));
		return new GLTFLoader().parseAsync(glb.buffer.slice(glb.byteOffset, glb.byteOffset + glb.byteLength), '');
	};
	/** A near level as its file holds it. */
	const stored = async (key) => mesh(animalLibrary(await parse(key), await parse(`${key}-far`)).get(key));
	// animaJS grows 11,540 strands on a skinned coat, and 3,740, 1,460 and
	// 2,190 on the body, head and mantle of a bird. A strand is a triangle.
	for (const [key, strands, kind] of [['red-deer', 11_540, 'fur coat'], ['sheep', 11_540, 'fleece coat'], ['blackbird', 7_390, '']]) {
		const levels = new Map();
		const coats = [];
		const view = {
			...plain(),
			faunaCoat: (name, pigment, relief) => void coats.push({ name, pigment, relief }),
			faunaModel(name, level, count, positions, normals, colors, indices, joints, weights, surface, uvs, coat, tiles) {
				assert.ok(positions.every(Number.isFinite) && normals.every(Number.isFinite), `${name} is finite`);
				assert.ok(colors.every((c) => c >= 0 && c <= 1), `${name} keeps its colours in range`);
				assert.ok(joints.every((j) => j < count), `${name} hangs on its own bones`);
				for (let v = 0; v < weights.length; v += 4) assert.ok(Math.abs(weights[v] + weights[v + 1] + weights[v + 2] + weights[v + 3] - 1) < 1e-3, `${name} is fully weighted`);
				assert.equal(coat, undefined);
				levels.set(level, { triangles: indices.length / 3, vertices: positions.length / 3, uvs, surface: Array.from(surface), tiles, coats: coats.length });
			}
		};
		const life = wildlife(fauna.href, { read: file, only: [key] });
		await approach(life, view, room, noon, () => levels.has(0));
		const [near, far, plainer] = [levels.get(0), levels.get(1), await stored(key)];
		assert.equal(near.triangles, plainer.indices.length / 3 + strands, key);
		assert.ok(far.triangles < 3_000, `${key} keeps a far level without strands`);
		assert.deepEqual([far.tiles, far.uvs.length, far.surface[2]], ['', 0, 0]);
		assert.equal(near.tiles, kind);
		// The skin's own roughness, not the 1 of animaJS's groomed material.
		assert.deepEqual(near.surface.slice(0, 2), Array.from(plainer.surface.slice(0, 2)));
		if (!kind) {
			assert.deepEqual([near.uvs.length, near.surface[2], coats.length], [0, 0, 0]);
			continue;
		}
		// The renderer had the tiles before the model that names them.
		assert.equal(near.coats, 1);
		assert.deepEqual(coats.map((c) => [c.name, c.pigment.length, c.relief.length]), [[kind, 256 * 256 * 4, 256 * 256 * 4]]);
		assert.equal(near.uvs.length, near.vertices * 2);
		assert.ok(near.uvs.every(Number.isFinite));
		// They repeat: a coat spans many tiles.
		assert.ok(near.uvs.reduce((a, b) => Math.max(a, b)) - near.uvs.reduce((a, b) => Math.min(a, b)) > 3);
		assert.ok(near.surface[2] > 0.3 && near.surface[2] < 0.7, `relief of ${near.surface[2]}`);
		// A renderer keeps its own tiles, so the next one is sent them too.
		levels.clear();
		await approach(life, { ...view }, room, noon, () => levels.has(0));
		assert.equal(coats.length, 2);
	}
});
