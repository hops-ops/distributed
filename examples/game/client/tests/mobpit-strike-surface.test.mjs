import assert from 'node:assert/strict';
import test from 'node:test';
import { STRIKE_RINGS, STRIKE_SAMPLES, STRIKE_SEGMENTS, STRIKE_VERTICES, STRIKE_INDEX_COUNT, strikeSurface } from '../src/mobpit/strike-surface.ts';

const near = (a, b) => assert.ok(Math.abs(a - b) < 1e-5, `${a} should be ${b}`);
const patch = (height) => new Array(1 + STRIKE_RINGS * STRIKE_SAMPLES).fill(height);
const vertex = (r, k) => 1 + (r - 1) * (STRIKE_SEGMENTS + 1) + k;
const surface = (heights, face, halfAngle = Math.PI / 3) => {
	const positions = new Float32Array(STRIKE_VERTICES * 3);
	const indices = new Array(STRIKE_INDEX_COUNT);
	strikeSurface(positions, indices, heights, 4, face, halfAngle, 2, 0);
	return { point: (i) => positions.slice(3 * i, 3 * i + 3), indices };
};

test('sector faces gameplay heading, preserving cone edges and reach over water', () => {
	const { point } = surface(patch(-1.2), Math.PI / 2);
	near(point(0)[1], 0.075);
	const centre = point(vertex(6, 8));
	near(centre[0], 0);
	near(centre[1], 0.075);
	near(centre[2], 4);
	near(point(vertex(6, 0))[0], 2 * Math.sqrt(3));
	near(point(vertex(6, 16))[0], -2 * Math.sqrt(3));
	near(point(vertex(6, 0))[2], 2);
	near(point(vertex(6, 16))[2], 2);
});

test('sector interpolates between circular samples, wrapping the zero-angle seam', () => {
	const heights = patch(1);
	for (let r = 0; r < STRIKE_RINGS; r++) {
		heights[1 + r * STRIKE_SAMPLES + 63] = 3;
		heights[1 + r * STRIKE_SAMPLES] = 5;
	}
	const { point } = surface(heights, -Math.PI / STRIKE_SAMPLES);
	near(point(vertex(6, 8))[1], 4.05);
	near(point(0)[1], 1.05);
});

test('triangles collapse at missing samples, leaving dry terrain and water intact', () => {
	const heights = patch(1);
	heights[1] = -1000;
	const { point, indices } = surface(heights, 0);
	const missing = vertex(1, 8);
	near(point(missing)[1], -1);
	for (let offset = 0; offset < indices.length; offset += 3) {
		const triangle = indices.slice(offset, offset + 3);
		assert.ok(!triangle.includes(missing) || triangle.every((i) => i === missing));
	}
	assert.ok(indices.some((i, offset) => offset % 3 === 2 && i !== indices[offset - 2]));
});
