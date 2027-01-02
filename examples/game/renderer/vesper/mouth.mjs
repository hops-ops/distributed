import * as T from 'three';

// A tooth of GNM is a block of some twenty points. Round it off, with the gums and the tongue:
// one step of Loop's subdivision (Smooth Subdivision Surfaces Based on Triangles, 1987). A new
// point is a weighted sum of old ones, and so is the way each movement takes it.
export function mouth({ group }) {
	const mesh = group.getObjectByName('Mouth'),
		old = mesh.geometry;
	// Nothing in here has a texture, so its seams can close.
	const { array: p } = old.attributes.position,
		first = new Map(),
		at = (i) => p.slice(3 * i, 3 * i + 3).join();
	for (let i = 0; i < p.length / 3; i++) if (!first.has(at(i))) first.set(at(i), i);
	const corners = Array.from(old.index.array, (i) => first.get(at(i)));
	const edges = new Map(),
		edge = (a, b) => edges.get(Math.min(a, b) + ' ' + Math.max(a, b));
	for (let i = 0; i < corners.length; i++) {
		const [a, b, c] = [0, 1, 2].map((k) => corners[i - (i % 3) + ((i + k) % 3)]);
		if (!edge(a, b)) edges.set(Math.min(a, b) + ' ' + Math.max(a, b), { ends: [a, b], across: [] });
		edge(a, b).across.push(c);
	}
	const points = [],
		place = new Map(),
		around = new Map([...first.values()].map((i) => [i, { all: [], rim: [] }]));
	for (const { ends, across } of edges.values())
		ends.forEach((a, k) => {
			around.get(a).all.push(ends[1 - k]);
			if (across.length === 1) around.get(a).rim.push(ends[1 - k]);
		});
	for (const [i, { all, rim }] of around) {
		const near = rim.length ? rim : all,
			share = rim.length ? 1 / 8 : all.length === 3 ? 3 / 16 : 3 / 8 / all.length;
		place.set(i, points.length);
		points.push([[i, 1 - share * near.length], ...near.map((j) => [j, share])]);
	}
	for (const e of edges.values()) {
		const inner = e.across.length === 2;
		e.at = points.length;
		points.push([...e.ends.map((i) => [i, inner ? 3 / 8 : 1 / 2]), ...(inner ? e.across.map((i) => [i, 1 / 8]) : [])]);
	}
	const sum = ({ array, itemSize: n }) => {
		const out = new Float32Array(points.length * n);
		points.forEach((from, i) => {
			for (const [j, w] of from) for (let k = 0; k < n; k++) out[n * i + k] += w * array[n * j + k];
		});
		return new T.Float32BufferAttribute(out, n);
	};
	const index = [];
	for (let i = 0; i < corners.length; i += 3) {
		const [a, b, c] = corners.slice(i, i + 3);
		const [ab, bc, ca] = [edge(a, b).at, edge(b, c).at, edge(c, a).at];
		index.push(place.get(a), ab, ca, place.get(b), bc, ab, place.get(c), ca, bc, ab, bc, ca);
	}
	// What is white are the teeth, and the lower ones go down with the jaw.
	const { array: color } = old.attributes.color,
		drop = old.morphAttributes.position.find(({ name }) => name === 'jaw_drop').array;
	const lower = (i) => color[3 * i + 2] > 0.5 * color[3 * i] && drop[3 * i + 1] < -0.004;
	// A step draws everything in, and there would be gaps between the teeth. Make them as much
	// wider and deeper before. What they lose in height are the corners of their edges. Of the
	// lower ones one often sees no more than that: without corners it is a row of points.
	const wide = Float32Array.from(p);
	for (const [i, at] of place)
		for (const k of [0, 1, 2]) {
			const less = p[3 * i + k] - points[at].reduce((s, [j, w]) => s + w * p[3 * j + k], 0);
			wide[3 * i + k] += less * (k !== 1 ? 1 : lower(i) ? 0.8 : 0);
		}
	old.attributes.position.array = wide;
	// The studio paints them a third darker than the upper ones, and darker again as they stand
	// further back. Here the lips have a shadow, and between them they were grey.
	for (const i of place.keys()) if (lower(i)) for (let k = 0; k < 3; k++) color[3 * i + k] *= 1.8;
	const g = new T.BufferGeometry().setIndex(index);
	for (const name of ['position', 'color']) g.setAttribute(name, sum(old.attributes[name]));
	// All of it hangs on the head.
	for (const name of ['skinIndex', 'skinWeight']) {
		const { array, itemSize: n } = old.attributes[name];
		if (array.some((x, i) => x !== array[i % n])) throw new Error('A mouth on more than one bone');
		g.setAttribute(name, new T.BufferAttribute(array.constructor.from({ length: points.length * n }, (_, i) => array[i % n]), n));
	}
	g.computeVertexNormals();
	g.morphTargetsRelative = true;
	g.morphAttributes.position = old.morphAttributes.position.map((move) => Object.assign(sum(move), { name: move.name }));
	mesh.geometry = g;
	mesh.updateMorphTargets();
	old.dispose();
}
