import assert from 'node:assert/strict';
import test from 'node:test';

import { Plane } from '@babylonjs/core/Maths/math.plane.js';
import { Vector3 } from '@babylonjs/core/Maths/math.vector.js';

import { sphereOnScreen } from '../src/cull.ts';

/** Axis-aligned box frustum: x,y,z in [-10, 10]. Plane normals point inward (`dotCoordinate` ≥ 0 inside). */
function boxPlanes() {
	return [
		new Plane(1, 0, 0, 10), // x ≥ -10
		new Plane(-1, 0, 0, 10), // x ≤ 10
		new Plane(0, 1, 0, 10),
		new Plane(0, -1, 0, 10),
		new Plane(0, 0, 1, 10),
		new Plane(0, 0, -1, 10)
	];
}

test('sphereOnScreen keeps a sphere inside the frustum', () => {
	assert.equal(sphereOnScreen(boxPlanes(), new Vector3(0, 0, 0), 1, 0), true);
});

test('sphereOnScreen rejects a sphere wholly outside a plane', () => {
	assert.equal(sphereOnScreen(boxPlanes(), new Vector3(20, 0, 0), 1, 0), false);
});

test('sphereOnScreen keeps a sphere that straddles a plane within the margin', () => {
	assert.equal(sphereOnScreen(boxPlanes(), new Vector3(10.5, 0, 0), 1, 0), true);
	assert.equal(sphereOnScreen(boxPlanes(), new Vector3(12, 0, 0), 1, 0), false);
	assert.equal(sphereOnScreen(boxPlanes(), new Vector3(12, 0, 0), 1, 1.1), true);
});
