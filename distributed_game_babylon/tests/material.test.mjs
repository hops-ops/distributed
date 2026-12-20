import assert from 'node:assert/strict';
import test from 'node:test';

import { NullEngine } from '@babylonjs/core/Engines/nullEngine.js';
import { Scene } from '@babylonjs/core/scene.js';

import { createRing, material } from '../src/material.ts';

test('material builds a matte StandardMaterial from a hex colour', () => {
	const engine = new NullEngine();
	const scene = new Scene(engine);
	const mat = material(scene, 'hero', '#6cc4ff', 0.5);
	assert.equal(mat.name, 'hero');
	assert.equal(mat.alpha, 0.5);
	assert.ok(mat.diffuseColor.r > 0.4);
	scene.dispose();
	engine.dispose();
});

test('createRing builds a closed lines mesh on the floor', () => {
	const engine = new NullEngine();
	const scene = new Scene(engine);
	const ring = createRing(scene, 4, '#6cc4ff');
	assert.equal(ring.name, 'ring');
	scene.dispose();
	engine.dispose();
});
