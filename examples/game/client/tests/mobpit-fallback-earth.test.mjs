import assert from 'node:assert/strict';
import test from 'node:test';
import { isDeepStrictEqual } from 'node:util';
import { VertexData } from '@babylonjs/core/Meshes/mesh.vertexData.js';
import { NullEngine } from '@babylonjs/core/Engines/nullEngine.js';
import { Scene } from '@babylonjs/core/scene.js';
import { TransformNode } from '@babylonjs/core/Meshes/transformNode.js';
import { PIT_WORLD } from '#mobpit';
import { changesWater, excavation, FallbackGround, roofGeometry, splitBanks } from '../src/mobpit/fallback-earth.ts';
import { waterGeometry } from '../src/mobpit/fallback-water.ts';
import { visibleTerrain } from '../src/mobpit/presentation.ts';

const original = Object.freeze({
	minX: -1, minY: -1, cell: 0.5, nx: 5, ny: 5, heights: Object.freeze(Array(25).fill(0))
});
const survey = (count, roofs = []) => ({
	layer: Math.fround(0.1),
	layers: original.heights.map((_, i) => i === 12 ? count : 0),
	shelves: new Uint8Array(),
	roofs
});

test('a pond clips against the slab over the tunnel and falls to the floor only after a breach', () => {
	const cut = survey(-50);
	const pool = new Map([[12, -0.48]]);
	cut.shelves = new Uint8Array(2 * cut.layers.length);
	cut.shelves.set([25, 40], 2 * 12);
	assert.equal(excavation(original, cut).shore.heights[12], 0, 'an isolated low slab cannot draw the tide');
	const intact = excavation(original, cut, pool);
	assert.equal(intact.bed.heights[12], -5);
	assert.equal(intact.shore.heights[12], -1);
	const broken = excavation(original, survey(-50), pool);
	assert.equal(broken.shore.heights[12], -5);
	assert.ok(changesWater(intact.shore, broken.shore));
});

test('a pool can change decks without replacing the Babylon terrain', t => {
	const engine = new NullEngine();
	t.after(() => engine.dispose());
	const scene = new Scene(engine);
	const root = new TransformNode('room', scene);
	let builds = 0;
	const ground = new FallbackGround('floor', [0, 0], root, original, null, null,
		{ mesh() { builds++; } });
	const cut = survey(-50);
	cut.shelves = new Uint8Array(2 * cut.layers.length);
	cut.shelves.set([25, 40], 2 * 12);
	const level = mm => Uint8Array.of(12, 0, 1, mm & 255, mm >> 8);
	ground.recut(Uint8Array.of(1), cut, level(-480));
	const start = builds, rock = scene.getMeshByName('floor-bank');
	assert.ok(rock);
	assert.equal(ground.waterLevel(0, 0, -5), -Infinity);
	ground.wet(level(-490), () => cut.shelves.slice());
	assert.equal(builds, start);
	ground.wet(level(-3400), () => new Uint8Array(cut.shelves.length));
	assert.equal(ground.waterLevel(0, 0, -5), -3.4);
	assert.equal(builds, start + 1);
	assert.equal(scene.getMeshByName('floor-bank'), rock);
	ground.wet(level(-480), () => cut.shelves);
	assert.equal(ground.waterLevel(0, 0, -5), -Infinity);
	assert.equal(builds, start + 2);
});

test('a sealed blast and a flooded one have identical rock and different water', () => {
	const dry = excavation(original, survey(-28));
	const wet = excavation(original, survey(28));
	const water = slab => waterGeometry(visibleTerrain(slab.shore), [4, 0], PIT_WORLD.waterLevel, PIT_WORLD.half);
	assert.deepEqual(dry.bed, wet.bed);
	assert.equal(dry.bed.heights[12], Math.fround(-2.8));
	assert.equal(water(dry).indices.length, 0);
	assert.ok(water(wet).indices.length > 0);
	assert.equal(changesWater(original, dry.shore), false);
	assert.equal(changesWater(dry.shore, wet.shore), true);
	assert.equal(changesWater(wet.shore, dry.shore), true);
	assert.equal(original.heights[12], 0);
	assert.equal(excavation(original, { layer: 0, layers: [], roofs: [] }).bed, original);
});

test('shore updates match full water clipping on both diagonals and every edge of the grid', () => {
	const clip = bed => waterGeometry(visibleTerrain(bed), [4, 0], PIT_WORLD.waterLevel, PIT_WORLD.half);
	for (const wet of original.heights.keys()) {
		const before = { ...original, heights: [...original.heights] };
		before.heights[wet] = PIT_WORLD.waterLevel - 1;
		const surface = clip(before);
		for (const cut of original.heights.keys()) {
			const after = { ...before, heights: [...before.heights] };
			after.heights[cut] -= 0.1;
			const changed = !isDeepStrictEqual(surface, clip(after));
			assert.equal(changesWater(before, after), changed, `water at ${wet}, cut at ${cut}`);
		}
	}
});

test('splitting a bank changes no triangle and leaves the source grid intact', () => {
	const change = survey(-20);
	const slab = excavation(original, change);
	const surface = visibleTerrain(slab.bed);
	const { grid, bank } = splitBanks(surface, slab, change);
	const triangles = (positions, indices) => {
		const out = [];
		for (let i = 0; i < indices.length; i += 3) {
			out.push(indices.slice(i, i + 3).flatMap(n => positions.slice(3 * n, 3 * n + 3)).join(','));
		}
		return out.sort();
	};
	assert.equal(bank.indices.length, 6 * 3);
	assert.equal(bank.positions.length, 7 * 3);
	assert.equal(bank.colors.length, 7 * 4);
	assert.deepEqual([...triangles(surface.positions, grid), ...triangles(bank.positions, bank.indices)].sort(),
		triangles(surface.positions, surface.indices));
	assert.equal(surface.indices.length, 4 * 4 * 6);
});

test('the gallery shell closes every outer face and removes only shared vertical intervals', () => {
	const left = { post: 6, base: -0.7, top: 0, quarters: 4 };
	const right = { ...left, post: 7 };
	const shell = roofs => roofGeometry(excavation(original, survey(-28, roofs)), visibleTerrain(original));
	const one = shell([left]);
	const normals = [];
	VertexData.ComputeNormals(one.positions, one.indices, normals);
	assert.equal(one.indices.length, 6 * 6);
	for (let i = 0; i < normals.length; i += 3) {
		const [x, y, z] = one.positions.slice(i, i + 3);
		const [a, b, c] = normals.slice(i, i + 3);
		assert.ok(a * (x + 0.25) + b * (y + 0.35) + c * (z + 0.25) > 0, 'outward winding');
	}
	for (const [neighbor, quads] of [
		[right, 10],
		[{ ...right, base: -0.6 }, 11],
		[{ ...right, base: -0.6, top: -0.1 }, 12],
		[{ ...right, base: -1.5, top: -0.8 }, 12]
	]) {
		const mesh = shell([left, neighbor]);
		assert.equal(mesh.indices.length, quads * 6);
		assert.equal(mesh.positions.length, quads * 12);
		assert.equal(mesh.colors.length, quads * 16);
		assert.ok(mesh.indices.every(i => i >= 0 && i < quads * 4));
	}
});

test('a roof with intact topsoil keeps the seeded UVs and pigment sources above the tunnel', () => {
	const top = { post: 6, base: -0.7, top: 0, quarters: 0 };
	const slab = excavation(original, survey(-28, [top]));
	const surface = visibleTerrain(slab.bed);
	const shell = roofGeometry(slab, surface);
	assert.equal(shell.indices.length, 5 * 6);
	assert.deepEqual(shell.turf, [6, 7, 12, 11]);
	for (const [k, vertex] of shell.turf.entries()) {
		const i = original.heights.length + k;
		assert.deepEqual(surface.uvs.slice(i * 2, i * 2 + 2), surface.uvs.slice(vertex * 2, vertex * 2 + 2));
		assert.equal(surface.positions[3 * i + 1], 0);
	}
	assert.equal(surface.positions[3 * 12 + 1], Math.fround(-2.8));
});
