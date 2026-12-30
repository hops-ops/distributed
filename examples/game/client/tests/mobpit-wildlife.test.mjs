import assert from 'node:assert/strict';
import { existsSync } from 'node:fs';
import { readFile } from 'node:fs/promises';
import test from 'node:test';
import { relink, withheld } from '../../renderer/fauna/bundle.mjs';
import { readGlb, splitGlb, writeGlb } from '../../renderer/fauna/split.mjs';
import { bones, cast, climate, dice, mesh, palette, roomSeed, site, terrain, wildlife } from '../src/mobpit/wildlife.ts';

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
	assert.deepEqual(Array.from(m.surface), [0.699999988079071, 0]);
});

test('a skinned coat keeps its own joints and weights', () => {
	const m = mesh(deer);
	assert.equal(m.bones, 3);
	assert.deepEqual(Array.from(m.joints), [0, 1, 0, 0, 2, 0, 0, 0, 1, 2, 0, 0]);
	assert.deepEqual(Array.from(m.weights), [0.5, 0.5, 0, 0, 1, 0, 0, 0, 0.25, 0.75, 0, 0]);
	assert.throws(() => mesh({ ...deer, parts: [part('coat', [0, 0, 0])] }), /lacks an attribute/);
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
	const posed = new Map();
	let cleared = 0;
	const view = {
		faunaModel(key, level, count, positions, normals, colors, indices, joints, weights, surface) {
			assert.equal(positions.length, normals.length);
			assert.equal(positions.length, colors.length);
			assert.equal(joints.length / 4, positions.length / 3);
			assert.equal(weights.length, joints.length);
			assert.ok(joints.every((j) => j < count));
			assert.ok(indices.every((i) => i < positions.length / 3));
			assert.ok(colors.every((c) => c >= 0 && c <= 1));
			assert.equal(surface.length, 2);
			models.set(`${key}/${level}`, { bones: count, triangles: indices.length / 3 });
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
	const life = wildlife(fauna.href, read);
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
	// Walk up to the first animal on the ground. It is drawn in detail and moves off.
	const target = animals.find((a) => a.frames && a.up < 1.5);
	const before = { x: target.x, y: target.y };
	const close = { id: 'me', x: before.x + 0.6, y: before.y };
	for (let n = 0; n < 900; n++) {
		life.frame(view, room, noon, 1 / 60, close, [close]);
		// Let the near meshes arrive, as they would between frames.
		if (n % 30 === 0) await new Promise((resolve) => setTimeout(resolve, 20));
	}
	assert.ok([...models.keys()].some((name) => name.endsWith('/0')), 'a near mesh was registered');
	assert.ok(Math.hypot(target.x - before.x, target.y - before.y) > 0.5, `${target.key} moved away`);
	// Another room replaces the stage.
	const clears = cleared;
	life.frame(view, { ...room, x: 5 }, noon, 1 / 60, far, [far]);
	assert.ok(cleared > clears);
	assert.equal(life.animals().length, 0);
});
