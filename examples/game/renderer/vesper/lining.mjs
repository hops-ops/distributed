// What is worn under a jacket: the front and back of a shirt, and its sleeves under a vest.
import * as T from 'three';
import { cubes } from '/drape.mjs';
import { restShape } from '/proportions.mjs';
import { normals, fit } from '/hang.mjs';
import { thin } from '/coat.mjs';
import { bell, mix, smooth, subset, ivory } from '/patterns.mjs';

const { abs, max, min } = Math;
const V = (...v) => new T.Vector3(...v);

// Cloth that a jacket covers is pressed to the skin, and goes with the skin wherever that moves.
// How far it is covered at a point is 0 to 1. A little is enough to keep it above the skin.
export function pressed({ positions, triangles, skinIndex, skinWeight }, position, covered, index = []) {
	const faces = Array.from({ length: triangles.length / 3 }, (_, i) => triangles.slice(3 * i, 3 * i + 3));
	const out = normals(positions, faces);
	const around = cubes(positions, 0.06);
	const at = V();
	// Its lowest edge sinks into the trousers.
	const low = position.reduce((y, v, i) => (i % 3 === 1 ? min(y, v) : y), Infinity);
	const clear = ({ y }) => mix(-0.006, 0.002, smooth((y - low - 0.018) / 0.015));
	// The skin below a point: the way out of it, how far off the point is, and the joints it goes with.
	const below = (p) => {
		const close = [];
		around(p.x, p.y, p.z, (j) => close.push([p.distanceTo(at.fromArray(positions, 3 * j)), j]));
		if (!close.length) throw Error('the shirt is not on the body');
		const least = min(...close.map(([d]) => d));
		const skin = V(),
			way = V(),
			grip = new Map();
		let all = 0;
		for (const [d, j] of close) {
			const w = bell((d - least) / 0.008);
			all += w;
			skin.addScaledVector(at.fromArray(positions, 3 * j), w);
			way.addScaledVector(at.fromArray(out, 3 * j), w);
			for (let k = 4 * j; k < 4 * j + 4; k++) grip.set(skinIndex[k], (grip.get(skinIndex[k]) ?? 0) + w * skinWeight[k]);
		}
		way.normalize();
		return { way, off: p.clone().sub(skin.divideScalar(all)).dot(way), grip };
	};
	const points = Array.from({ length: position.length / 3 }, (_, i) => {
		const p = V().fromArray(position, 3 * i);
		const share = covered(p);
		if (!share) return p;
		const { way, off } = below(p);
		return p.addScaledVector(way, max(clear(p), mix(off, min(off, 0.0025), share)) - off);
	});
	// Between its points a wide triangle can still cut a corner.
	for (let pass = 0; pass < 6; pass++)
		for (let i = 0; i < index.length; i += 3) {
			const [a, b, c] = [0, 1, 2].map((k) => points[index[i + k]]);
			for (const [u, v, w] of [[1, 1, 1], [2, 1, 0], [1, 2, 0], [0, 2, 1], [0, 1, 2], [1, 0, 2], [2, 0, 1]]) {
				const p = V().addScaledVector(a, u / 3).addScaledVector(b, v / 3).addScaledVector(c, w / 3);
				const { way, off } = below(p);
				const more = clear(p) - off;
				if (more > 0) for (const q of [a, b, c]) q.addScaledVector(way, more);
			}
		}
	const joints = [],
		weights = [];
	for (const p of points) {
		const four = [...below(p).grip].sort((a, b) => b[1] - a[1]).slice(0, 4);
		const sum = four.reduce((s, [, w]) => s + w, 0);
		for (let k = 0; k < 4; k++) {
			joints.push(four[k]?.[0] ?? 0);
			weights.push((four[k]?.[1] ?? 0) / sum);
		}
	}
	return { position: points.flatMap((p) => p.toArray()), skinIndex: joints, skinWeight: weights };
}
// In the opening of a jacket the shirt spans the hollows of the chest.
export const opening = ({ x, z }) => (z > 0 ? max(1e-6, smooth((abs(x) - 0.085) / 0.045)) : 1);

// The figure a jacket hangs on, as it will be when fitRest is done with it: the body, the jeans
// that hold the hem off the hips, and the shirt. The shirt is laid on it here, and for the vest it
// gets sleeves.
export function dressed(ctx, name) {
	const [p, q] = [V(), V()];
	const warped = (from, loose = false) => {
		const to = Float32Array.from(from);
		for (let i = 0; i < to.length; i += 3) restShape(p.fromArray(from, i), name === 'Kael', loose, q).toArray(to, i);
		return to;
	};
	const worn = ({ index, attributes: { position, skinIndex, skinWeight } }) => ({ position: position.array, index: index.array, skinIndex: skinIndex.array, skinWeight: skinWeight.array });
	const figure = { ...fit(ctx), positions: warped(ctx.positions) };
	const jeans = worn(ctx.group.getObjectByName('Jeans · indigo').geometry);
	const liner = ctx.group.getObjectByName('Liner_Top_Textile');
	const front = pressed(figure, warped(liner.geometry.attributes.position.array), opening, liner.geometry.index.array);
	for (const [key, values] of Object.entries(front)) liner.geometry.attributes[key].array.set(values);
	liner.geometry.computeVertexNormals();
	const sleeves = new T.Mesh(capped(ctx, figure, warped), liner.material);
	sleeves.name = 'VestSleeve_Top_Textile';
	ctx.bind(sleeves);
	for (const mesh of [liner, sleeves]) mesh.userData.fitted = true;
	return { figure, garments: [{ ...jeans, position: warped(jeans.position) }], shirt: worn(liner.geometry), sleeves: worn(sleeves.geometry) };
}

// The sleeves of the T-shirt that hangs already (tee.mjs), cut off where a vest covers them.
function capped(ctx, figure, warped) {
	const shirt = ctx.group.getObjectByName('Crew neck T-shirt').geometry;
	const { left_arm: tip } = figure.joints;
	const whole = warped(shirt.attributes.position.array, true);
	const kept = (i) => abs(whole[3 * i]) > tip.x - 0.03 && whole[3 * i + 1] > tip.y - 0.26;
	const corners = [];
	for (let i = 0; i < shirt.index.count; i += 3) {
		const t = [0, 1, 2].map((k) => shirt.index.getX(i + k));
		if (t.every(kept)) corners.push(...t);
	}
	const g = subset(shirt, corners);
	const { position: at, color } = g.attributes;
	const from = warped(at.array, true);
	const covered = ({ x }) => smooth((tip.x + 0.012 - abs(x)) / 0.03);
	at.array.set(pressed(figure, from, covered).position);
	// What is pressed to the skin goes with the skin, also when the arm is lifted.
	for (const key of Object.values(g.morphAttributes).flat())
		for (let i = 0; i < from.length; i++) key.array[i] *= 1 - covered({ x: from[i - (i % 3)] });
	const dye = new T.Color(ivory);
	for (let i = 0; i < color.count; i++) color.setXYZ(i, dye.r, dye.g, dye.b);
	return thin(g, 1440);
}
