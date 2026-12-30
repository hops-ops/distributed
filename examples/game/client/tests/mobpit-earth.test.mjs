import assert from 'node:assert/strict';
import test from 'node:test';
import { poolLevels, poolLevel } from '../src/mobpit/pools.ts';
import { earthUpdates } from '../src/mobpit/earth.ts';

function room(zoneId, cuts) {
	const row = { id: 37, kind: 4, zoneId, fields: { earth: cuts } };
	const replica = { serverTick: 6, get: id => id === row.id ? row : undefined };
	return { row, zoneId, replica, role: 'authority' };
}

test('a blast sees the recut roof once, even if its event arrives before the mesh', () => {
	const ground = earthUpdates({ module: {}, send: () => true });
	const zone = room('pit.4.0', Uint8Array.of(1, 2));
	const seen = [], splashes = [];
	let roof;
	const view = {
		observeEarth(_seed, _x, _y, cuts) { roof = cuts; return true; },
		blast(...hit) { seen.push({ roof, hit }); return -0.32; }
	};
	const draw = (target = view) => ground.draw(target, 3, zone.zoneId, [zone.row], () => zone,
		(hit, level) => splashes.push({ hit, level }));
	draw();
	const hit = [4, 0, -2, 4.5, -0.5, Math.cbrt(40)];
	ground.blast(view, ...hit);
	zone.replica.serverTick++;
	zone.row.fields.earth = Uint8Array.of(1, 3);
	draw();
	draw();
	assert.deepEqual(seen, [{ roof: zone.row.fields.earth, hit }]);
	assert.deepEqual(splashes, [{ hit, level: -0.32 }]);

	// A remounted device gets the new mesh without replaying old dust.
	ground.blast(view, ...hit);
	draw({ ...view });
	draw();
	assert.equal(seen.length, 1);
});

test('a soil report reaches movement and aim before the mesh, including a roof-only change during replay', () => {
	const moves = [], aims = [], meshes = [];
	let resident = false, loaded = false;
	const view = {
		observeEarth(seed, x, y, cuts) {
			if (resident) meshes.push({ seed, x, y, cuts });
			return resident;
		}
	};
	const ground = earthUpdates(
		{ module: {}, send(report) { moves.push(report); return true; } },
		{ module: {}, send(report) { if (loaded) aims.push(report); return loaded; } }
	);
	const report = { seed: 21, x: -2, y: 3, cuts: Uint8Array.of(120, 15, 1, 220, 5) };
	const zone = room('pit.-2.3', report.cuts);
	const { row, zoneId, replica } = zone;
	const rendered = { ...row };
	const draw = (target = view, here = zoneId, rows = [rendered]) =>
		ground.draw(target, 21, here, rows, () => zone);
	draw(view, zoneId, [{ ...row, stale: true }, { ...row, kind: 2 }]);
	assert.deepEqual(moves, []);
	// The first reconciliation can precede the SDK's Create callback.
	let scans = 0;
	replica.entities = () => { scans++; return [row]; };
	for (let i = 0; i < 8; i++) ground.sync(zone, 21);
	assert.equal(scans, 1);
	assert.deepEqual(moves, [report]);
	ground.sync(zone, 21, row.id);
	draw();
	assert.deepEqual(moves, [report]);
	assert.deepEqual(aims, []);
	assert.deepEqual(meshes, []);
	loaded = resident = true;
	draw();
	replica.serverTick++;
	row.fields = { earth: report.cuts.slice() };
	draw();
	assert.deepEqual(aims, [report]);
	assert.deepEqual(meshes, [report]);

	// No animation callback occurs between this delta and replay. The
	// interpolated row on the next frame still contains the old roof.
	const opened = { ...report, cuts: Uint8Array.of(120, 15, 1, 156) };
	replica.serverTick++;
	row.fields = { earth: opened.cuts };
	for (let i = 0; i < 8; i++) ground.sync(zone, 21);
	assert.deepEqual(moves, [report, opened]);
	assert.deepEqual(aims, moves);
	assert.deepEqual(meshes, [report]);
	draw();
	assert.deepEqual(meshes, moves);

	const next = 'pit.-1.3';
	draw(view, next);
	const replacement = { ...view };
	draw(replacement, next);
	draw(replacement, next, []);
	draw(replacement, next);
	assert.deepEqual(meshes, [report, opened, opened, opened, opened]);
	assert.equal(moves.length, 2);
});

test('late Hello, replacement replica, seed change and restored soil never reuse a stale cut', () => {
	const observed = [];
	const ground = earthUpdates({ module: {}, send(report) { observed.push(report); return true; } });
	const zone = room('pit.4.0', Uint8Array.of(120, 15, 1, 9));
	const draw = (z, seed) => ground.draw({ observeEarth: () => true }, seed, z.zoneId, [z.row], () => z);
	draw(zone, 4);
	draw(zone, 3);
	zone.role = 'retired';
	draw(zone, 2);
	draw(room('pit.4.0', new Uint8Array()), 3);
	draw(room('not-a-room', new Uint8Array()), 3);
	assert.deepEqual(observed.map(r => [r.seed, r.cuts.length]), [[4, 4], [3, 4], [3, 0]]);
});

test('clients sharing one Wasm module replay their own floors, even within one tick', () => {
	const module = {}, writes = [], native = [];
	const pures = () => ({ module, send({ cuts }) { writes.push(cuts[0]); return true; } });
	const a = earthUpdates(pures());
	const b = earthUpdates({ module: {}, send({ cuts }) { native.push(cuts[0]); return true; } }, pures());
	const first = room('pit.4.0', Uint8Array.of(9));
	const late = room('pit.4.0', Uint8Array.of(3));
	a.sync(first, 21, 37);
	b.sync(late, 21, 37);
	for (let n = 0; n < 8; n++) a.sync(first, 21);
	b.sync(late, 21);
	assert.deepEqual(writes, [9, 3, 9, 3]);
	assert.deepEqual(native, [3]);
	// The pure reader has a finite window. A stationary replica can
	// outlive its slot while the other player crosses the map.
	for (let i = 1; i <= 25; i++) a.sync(room(`pit.4.${i}`, Uint8Array.of(7)), 21, 37);
	b.sync(late, 21);
	assert.deepEqual(writes.slice(-2), [7, 3]);
	assert.deepEqual(native, [3]);
});

test('a moving pond reaches prediction and the current mesh without reinstalling soil', () => {
	const events = [];
	const zone = room('pit.-1.4', Uint8Array.of(20, 3, 9));
	const { row, replica } = zone;
	const ground = earthUpdates({
		module: {},
		send() { events.push('cut'); return true; },
		water({ seed, x, y, pools }) {
			assert.deepEqual([seed, x, y], [12, -1, 4]);
			events.push(['move', pools]); return true;
		}
	});
	const view = {
		observeEarth(_seed, _x, _y, _cuts, water) { events.push(['mesh', water]); return true; },
		observePools(_seed, _x, _y, water) { events.push(['fill', water]); return true; }
	};
	const draw = (target = view) => ground.draw(target, 12, row.zoneId, [row], () => zone);
	const dry = Uint8Array.of(20, 0, 1, 0, 128);
	const wet = Uint8Array.of(20, 0, 1, 182, 250);
	row.fields.pools = dry;
	draw();
	for (let step = 0; step < 4; step++) {
		replica.serverTick++;
		row.fields.pools = wet.slice();
		ground.sync(zone, 12);
		draw();
	}
	// A replacement renderer has neither the geometry nor the current water.
	draw({ ...view });
	assert.deepEqual(events, [
		'cut', ['move', dry], ['mesh', dry],
		['move', wet], ['fill', wet], ['mesh', wet]
	]);
});

test('a partially flooded triangle draws from its pond without lifting the surface to the regional tide', () => {
	const levels = poolLevels(Uint8Array.of(0, 0, 2, 0, 128, 48, 248, 4, 0, 1, 144, 232), 9);
	assert.equal(poolLevel(levels, 0, 3, 0, 0), null);
	assert.equal(poolLevel(levels, 0, 3, 1, 0), -2);
	assert.equal(poolLevel(levels, 0, 3, 1, 0.5), -4);
	assert.equal(poolLevel(levels, 0, 3, 0, 1), undefined);
	for (const bad of [[1], [0, 0, 0], [0, 0, 1, 1, 0], [9, 0, 1, 0, 128], [0, 0, 1, 0, 128, 0, 0, 1, 0, 128]]) {
		assert.throws(() => poolLevels(Uint8Array.from(bad), 9));
	}
});
