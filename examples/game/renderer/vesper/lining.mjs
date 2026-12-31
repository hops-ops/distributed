// What is worn under a jacket: the front and back of a shirt, its sleeves under a vest, and the
// tops and collars that show in the opening.
import * as T from 'three';
import { cubes } from '/drape.mjs';
import { restShape } from '/proportions.mjs';
import { normals, fit } from '/hang.mjs';
import { thin } from '/coat.mjs';
import { bell, mix, smooth, subset, ivory } from '/patterns.mjs';

const { abs, hypot, max, min } = Math;
const V = (...v) => new T.Vector3(...v);

// The skin below a point: a spot on it, the way out of it, how far off the point is, and the joints
// the skin goes with.
export function skinUnder({ positions, triangles, skinIndex, skinWeight }) {
	const faces = Array.from({ length: triangles.length / 3 }, (_, i) => triangles.slice(3 * i, 3 * i + 3));
	const out = normals(positions, faces);
	const around = cubes(positions, 0.06);
	const at = V();
	return (p) => {
		const close = [];
		around(p.x, p.y, p.z, (j) => close.push([p.distanceTo(at.fromArray(positions, 3 * j)), j]));
		if (!close.length) throw Error('the shirt is not on the body');
		const least = min(...close.map(([d]) => d));
		const spot = V(),
			way = V(),
			grip = new Map();
		let all = 0;
		for (const [d, j] of close) {
			const w = bell((d - least) / 0.008);
			all += w;
			spot.addScaledVector(at.fromArray(positions, 3 * j), w);
			way.addScaledVector(at.fromArray(out, 3 * j), w);
			for (let k = 4 * j; k < 4 * j + 4; k++) grip.set(skinIndex[k], (grip.get(skinIndex[k]) ?? 0) + w * skinWeight[k]);
		}
		way.normalize();
		spot.divideScalar(all);
		return { spot, way, off: p.clone().sub(spot).dot(way), grip };
	};
}

// Points as attributes that go with the skin below them.
function held(points, below) {
	const skinIndex = [],
		skinWeight = [];
	for (const p of points) {
		const four = [...below(p).grip].sort((a, b) => b[1] - a[1]).slice(0, 4);
		const sum = four.reduce((s, [, w]) => s + w, 0);
		for (let k = 0; k < 4; k++) {
			skinIndex.push(four[k]?.[0] ?? 0);
			skinWeight.push((four[k]?.[1] ?? 0) / sum);
		}
	}
	return { position: points.flatMap((p) => p.toArray()), skinIndex, skinWeight };
}

// Points spread over a triangle.
const spread = (a, b, c) =>
	[[1, 1, 1], [2, 1, 0], [1, 2, 0], [0, 2, 1], [0, 1, 2], [1, 0, 2], [2, 0, 1]].map(([u, v, w]) => V().addScaledVector(a, u / 3).addScaledVector(b, v / 3).addScaledVector(c, w / 3));

// Cloth that a jacket covers is pressed to the skin, and goes with the skin wherever that moves.
// How far it is covered at a point is 0 to 1. A little is enough to keep it above the skin, by as
// much as clear(point) says.
export function pressed(figure, position, covered, clear, index = []) {
	const below = skinUnder(figure);
	// The two sides of a seam share their points here. Moved one by one they would come apart.
	const shared = new Map();
	const points = Array.from({ length: position.length / 3 }, (_, i) => {
		const p = V().fromArray(position, 3 * i);
		const key = p.toArray().join();
		if (shared.has(key)) return shared.get(key);
		shared.set(key, p);
		const share = covered(p);
		if (!share) return p;
		const { way, off } = below(p);
		return p.addScaledVector(way, max(clear(p), mix(off, min(off, clear(p)), share)) - off);
	});
	// Between its points a wide triangle can still cut a corner.
	for (let pass = 0; pass < 6; pass++)
		for (let i = 0; i < index.length; i += 3) {
			const [a, b, c] = [0, 1, 2].map((k) => points[index[i + k]]);
			for (const p of spread(a, b, c)) {
				if (!covered(p)) continue;
				const { way, off } = below(p);
				const more = clear(p) - off;
				if (more > 0) for (const q of [a, b, c]) q.addScaledVector(way, more);
			}
		}
	return held(points, below);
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
	const panel = warped(liner.geometry.attributes.position.array);
	// It is tucked into the trousers, whose waistbands are level and no lower than that of the jeans.
	// Between the skin and the band there is no room for it in a guard, so it sinks into the skin,
	// which is left out below a shirt. The rows of the panel are up to 4 cm apart: on a steeper
	// slope pressed() would lift them out over the band.
	const waist = warped(jeans.position).reduce((y, v, i) => (i % 3 === 1 ? max(y, v) : y), 0);
	const sunk = ({ y }) => mix(-0.006, 0.002, smooth((y - waist + 0.01) / 0.045));
	const front = pressed(figure, panel, opening, sunk, liner.geometry.index.array);
	for (const [key, values] of Object.entries(front)) liner.geometry.attributes[key].array.set(values);
	liner.geometry.computeVertexNormals();
	const sleeves = new T.Mesh(capped(ctx, figure, warped), liner.material);
	sleeves.name = 'VestSleeve_Top_Textile';
	ctx.bind(sleeves);
	for (const mesh of [liner, sleeves]) mesh.userData.fitted = true;
	return { figure, garments: [{ ...jeans, position: warped(jeans.position) }], shirt: worn(liner.geometry), sleeves: worn(sleeves.geometry) };
}

// What shows of a shirt in the armhole of a vest: the arm, the shoulder and a hand's breadth round
// the armpit. What lies further in would come through the front of the vest in a jab.
export const armhole = (tip) => (x, y, z) => {
	const inward = tip.x - abs(x);
	return inward < (y > tip.y - 0.03 ? 0.05 : 0) || hypot(inward + 0.016, y - tip.y + 0.068, z - tip.z) < 0.115;
};

// Where a vest covers a shirt with sleeves, and how far off the skin the shirt lies there.
const vest = (tip) => ({
	// It leaves the armpit open. There the shirt hangs on as it does without a vest.
	covered: ({ x, y }) => min(smooth((tip.x + 0.012 - abs(x)) / 0.03), smooth((hypot(abs(x) - tip.x - 0.016, y - tip.y + 0.068) - 0.045) / 0.04)),
	// The skin around the armpit moves under it when the arm goes up.
	clear: ({ x, y }) => mix(0.002, 0.005, smooth((abs(x) - tip.x + 0.05) / 0.02) * smooth((tip.y + 0.03 - y) / 0.05))
});

// The same for the sleeves of a thermal. The skin is left out under them, so they can be tight in
// the armpit too, and sink: well inside the vest, where the shirt is there as well, and below the
// armpit, where the arm rests on the side of the vest. A raised arm would push them out there.
const long = (tip) => {
	const inside = ({ x }) => smooth((tip.x - 0.035 - abs(x)) / 0.03);
	const under = ({ x, y }) => (1 - smooth((abs(abs(x) - tip.x - 0.015) - 0.05) / 0.03)) * smooth((tip.y - 0.1 - y) / 0.03);
	const pit = ({ x, y }) => 1 - smooth((hypot(abs(x) - tip.x - 0.016, y - tip.y + 0.068) - 0.06) / 0.03);
	return { covered: (p) => max(smooth((tip.x + 0.012 - abs(p.x)) / 0.03), pit(p), under(p)), clear: (p) => mix(0.002, -0.01, max(inside(p), under(p))) };
};

// The sleeves of the T-shirt that hangs already (tee.mjs), cut off where a vest covers them.
function capped(ctx, figure, warped) {
	const shirt = ctx.group.getObjectByName('Crew neck T-shirt').geometry;
	const { left_arm: tip } = figure.joints;
	const whole = warped(shirt.attributes.position.array, true);
	const shows = armhole(tip);
	const kept = (i) => whole[3 * i + 1] > tip.y - 0.26 && shows(...whole.slice(3 * i, 3 * i + 3));
	const corners = [];
	for (let i = 0; i < shirt.index.count; i += 3) {
		const t = [0, 1, 2].map((k) => shirt.index.getX(i + k));
		if (t.every(kept)) corners.push(...t);
	}
	const g = thin(subset(shirt, corners), 1440);
	const { position: at, color } = g.attributes;
	const from = warped(at.array, true);
	const { covered, clear } = vest(tip);
	at.array.set(pressed(figure, from, covered, clear, g.index.array).position);
	// What is pressed to the skin goes with the skin, also when the arm is lifted.
	for (const key of Object.values(g.morphAttributes).flat())
		for (let i = 0; i < from.length; i++) key.array[i] *= 1 - covered({ x: from[i - (i % 3)], y: from[i - (i % 3) + 1] });
	const dye = new T.Color(ivory);
	for (let i = 0; i < color.count; i++) color.setXYZ(i, dye.r, dye.g, dye.b);
	return g;
}

// A collar that lies so far off the skin, raised in the opening of a jacket where the shirt lies
// under it. It slopes down beside the edge of the shirt.
export function raised(figure, { position, index }, collar, lies) {
	const below = skinUnder(figure);
	const spots = [];
	for (let i = 0; i < index.length; i += 3)
		for (const spot of spread(...[0, 1, 2].map((k) => V().fromArray(position, 3 * index[i + k])))) spots.push({ spot, top: below(spot).off + 0.0015 });
	const points = Array.from({ length: collar.length / 3 }, (_, i) => {
		const p = V().fromArray(collar, 3 * i);
		const { way } = below(p);
		const high = spots.reduce((most, { spot, top }) => {
			const to = spot.clone().sub(p);
			if (to.length() > 0.03) return most;
			return max(most, top - 0.6 * max(0, to.addScaledVector(way, -to.dot(way)).length() - 0.006));
		}, lies);
		const open = smooth((0.95 - abs(Math.atan2(p.x, p.z - figure.joints.neck.z))) / 0.3);
		return p.addScaledVector(way, open * (high - lies));
	});
	return held(points, below);
}

// The tops that keep their own shape under a jacket, after fitRest: the thermal and its collar,
// the collar of the polo and the woman's sports top.
export function tucked(ctx, name, figure) {
	const worn = (top) => {
		const { index, attributes } = ctx.group.getObjectByName(top).geometry;
		return { attributes, index: index.array, position: attributes.position.array };
	};
	const put = ({ attributes }, to) => {
		for (const [key, values] of Object.entries(to)) attributes[key].array.set(values);
	};
	const { covered, clear } = long(figure.joints.left_arm);
	const thermal = worn('Thermal_Knit');
	thermal.position.set(pressed(figure, thermal.position, covered, clear, thermal.index).position);
	for (const [top, lies] of [['shirt_3_Top_Textile', 0.0035], ['shirt_4_Textile', 0.0045]]) {
		const collar = worn(top);
		put(collar, raised(figure, worn('Liner_Top_Textile'), collar.position, lies));
	}
	if (name === 'Kael') return;
	// Its seams stay raised, by a quarter of what they were.
	const bra = worn('Sports_top');
	put(bra, pressed(figure, bra.position, (p) => 0.75 * opening(p), () => 0.0025, bra.index));
}
