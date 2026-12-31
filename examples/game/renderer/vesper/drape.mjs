// Cloth that hangs. A garment is cut from flat pieces (tee.mjs), sewn at shared
// points and let fall on the body, so its folds are where the pattern, the pose
// and gravity put them. Position based dynamics with compliance: Macklin,
// Müller and Chentanez, "XPBD" (2016), many short steps of one pass each:
// Macklin et al., "Small Steps in Physics Simulation" (2019). Bending is the
// quadratic one of Bergou et al., "A Quadratic Bending Model for Inextensible
// Surfaces" (2006). Metres, seconds, kilograms.
const { abs, min, max, floor, sqrt } = Math;
const size = (x, y, z = 0) => sqrt(x * x + y * y + z * z);

// Whether a point lies in an outline.
export const within = (outline) => (x, y) => {
	let odd = false;
	for (let i = 0, j = outline.length - 1; i < outline.length; j = i++) {
		const [a, b] = outline[i],
			[c, d] = outline[j];
		if (b > y !== d > y && x < ((c - a) * (y - b)) / (d - b) + a) odd = !odd;
	}
	return odd;
};

// Fill the outline of a piece with near equilateral triangles: its own points,
// a jittered lattice inside, and Delaunay's choice of edges between them. No side
// may be quite straight: he would join its ends and leave out what is between.
export function mesh(outline, h, random) {
	const n = outline.length;
	const points = outline.map(([x, y]) => [x, y]);
	const inside = within(outline);
	const clear = (x, y) => outline.every(([a, b]) => size(a - x, b - y) > 0.72 * h);
	const [xs, ys] = [0, 1].map((k) => outline.map((p) => p[k]));
	const [x0, x1, y0, y1] = [min(...xs), max(...xs), min(...ys), max(...ys)];
	for (let row = 0, y = y0 + h / 2; y < y1; row++, y += (h * sqrt(3)) / 2)
		for (let x = x0 + (row % 2 ? h / 2 : 0); x < x1; x += h) {
			const p = [x + 0.3 * h * (random() - 0.5), y + 0.3 * h * (random() - 0.5)];
			if (inside(...p) && clear(...p)) points.push(p);
		}
	const faces = delaunay(points).filter((t) => {
		const [x, y] = [0, 1].map((k) => (points[t[0]][k] + points[t[1]][k] + points[t[2]][k]) / 3);
		return inside(x, y);
	});
	return { points, faces };
}

// Bowyer and Watson: put in one point after another, and join each to the rim
// of the hole that opens where triangles have it in their circle.
function delaunay(points) {
	const at = [...points];
	const far = 1000,
		n = at.length;
	at.push([-far, -far], [far, -far], [0, far]);
	const turn = ([ax, ay], [bx, by], [cx, cy]) => (bx - ax) * (cy - ay) - (by - ay) * (cx - ax);
	const holds = ([a, b, c], p) => {
		const [[ax, ay], [bx, by], [cx, cy]] = [a, b, c].map((i) => [at[i][0] - p[0], at[i][1] - p[1]]);
		const [aa, bb, cc] = [ax * ax + ay * ay, bx * bx + by * by, cx * cx + cy * cy];
		return aa * (bx * cy - cx * by) - bb * (ax * cy - cx * ay) + cc * (ax * by - bx * ay) > 0;
	};
	// A triangle and what is across each of its edges, which start at its corners.
	const tri = [[n, n + 1, n + 2]],
		next = [[-1, -1, -1]];
	const free = [];
	let last = 0;
	for (let i = 0; i < n; i++) {
		const p = at[i];
		let t = last;
		walk: for (;;) {
			for (let k = 0; k < 3; k++)
				if (turn(at[tri[t][k]], at[tri[t][(k + 1) % 3]], p) < 0) {
					t = next[t][k];
					continue walk;
				}
			break;
		}
		const hole = new Set([t]),
			rim = [];
		for (const c of hole)
			for (let k = 0; k < 3; k++) {
				const d = next[c][k];
				if (d < 0 || (!hole.has(d) && !holds(tri[d], p))) rim.push([tri[c][k], tri[c][(k + 1) % 3], d]);
				else hole.add(d);
			}
		for (const c of hole) {
			tri[c] = null;
			free.push(c);
		}
		const starts = new Map(),
			made = [];
		for (const [a, b, d] of rim) {
			if (d >= 0 && !tri[d]) continue;
			const id = free.pop() ?? tri.length;
			tri[id] = [a, b, i];
			next[id] = [d, -1, -1];
			if (d >= 0) next[d][tri[d].findIndex((v, k) => v === b && tri[d][(k + 1) % 3] === a)] = id;
			starts.set(a, id);
			made.push(id);
		}
		for (const id of made) {
			const right = starts.get(tri[id][1]);
			next[id][1] = right;
			next[right][2] = id;
		}
		last = made[0];
	}
	return tri.filter((t) => t && max(...t) < n);
}

// Points in cubes, to find those near a place.
export function cubes(points, wide) {
	const count = points.length / 3,
		slots = 1 << 16;
	const slot = (i, j, k) => ((i * 73856093) ^ (j * 19349663) ^ (k * 83492791)) & (slots - 1);
	const start = new Int32Array(slots + 1),
		list = new Int32Array(count),
		of = new Int32Array(count);
	for (let i = 0; i < count; i++) {
		of[i] = slot(floor(points[3 * i] / wide), floor(points[3 * i + 1] / wide), floor(points[3 * i + 2] / wide));
		start[of[i] + 1]++;
	}
	for (let s = 0; s < slots; s++) start[s + 1] += start[s];
	const fill = start.slice();
	for (let i = 0; i < count; i++) list[fill[of[i]]++] = i;
	return (x, y, z, visit) => {
		const a = floor(x / wide),
			b = floor(y / wide),
			c = floor(z / wide);
		for (let i = a - 1; i <= a + 1; i++)
			for (let j = b - 1; j <= b + 1; j++)
				for (let k = c - 1; k <= c + 1; k++) {
					const s = slot(i, j, k);
					for (let m = start[s]; m < start[s + 1]; m++) visit(list[m]);
				}
	};
}

// faces: corners as point ids. flat: the corners of each face on the pattern,
// six numbers. ease(x, y, u, v): how much wider than cut the cloth is there, in
// the direction u, v. seams:
// how much shorter the thread is than the cloth it holds, by lower id * count +
// higher id. Along them it is `sewn` times as stiff. stiff(x, y): how many times as
// stiff the cloth is there, where it is double or lined. ties: pairs of points and
// how far apart they can get.
export function cloth({ position, faces, flat, density = 0.17, stretch = 250, squash = 0.35, bend = 2.5e-6, sewn = 6, stiff = () => 1, seams = new Map(), ease = () => 1, ties = [], random }) {
	const n = position.length / 3;
	const x = Float64Array.from(position),
		from = x.slice(),
		v = new Float64Array(3 * n);
	const mass = new Float64Array(n);
	const edges = new Map();
	faces.forEach((t, f) => {
		const q = [0, 1, 2].map((k) => flat.slice(6 * f + 2 * k, 6 * f + 2 * k + 2));
		const area = abs((q[1][0] - q[0][0]) * (q[2][1] - q[0][1]) - (q[1][1] - q[0][1]) * (q[2][0] - q[0][0])) / 2;
		for (let k = 0; k < 3; k++) {
			mass[t[k]] += (density * area) / 3;
			const [a, b, c] = [k, (k + 1) % 3, (k + 2) % 3];
			const key = min(t[a], t[b]) * n + max(t[a], t[b]);
			const angle = (o, p, r) => {
				const [ux, uy, wx, wy] = [q[p][0] - q[o][0], q[p][1] - q[o][1], q[r][0] - q[o][0], q[r][1] - q[o][1]];
				return (ux * wx + uy * wy) / max(1e-9, abs(ux * wy - uy * wx));
			};
			if (!edges.has(key)) edges.set(key, []);
			const run = [0, 1].map((e) => q[b][e] - q[a][e]),
				length = size(...run);
			const middle = [0, 1].map((e) => (q[a][e] + q[b][e]) / 2);
			const wide = ease(...middle, run[0] / length, run[1] / length);
			edges.get(key).push({ a: t[a], b: t[b], c: t[c], length: length * wide, area, stiff: stiff(...middle), atA: angle(a, b, c), atB: angle(b, a, c) });
		}
	});
	const inverse = mass.map((m) => 1 / m);
	const order = [...edges.entries()].map((e) => [random(), e]).sort((a, b) => a[0] - b[0]).map(([, e]) => e);
	const count = order.length;
	const ends = new Int32Array(2 * count),
		rest = new Float64Array(count);
	const hinge = [],
		weights = [],
		softness = [];
	order.forEach(([key, sides], i) => {
		const { a, b } = sides[0];
		ends.set([a, b], 2 * i);
		rest[i] = (sides.reduce((sum, s) => sum + s.length, 0) / sides.length) * (seams.get(key) ?? 1);
		if (sides.length < 2) return;
		const [p, q] = sides,
			[qa, qb] = q.a === a ? [q.atA, q.atB] : [q.atB, q.atA];
		hinge.push(a, b, p.c, q.c);
		weights.push(p.atB + qb, p.atA + qa, -p.atA - p.atB, -qa - qb);
		softness.push((p.area + q.area) / (3 * bend * max(p.stiff, q.stiff) * (seams.has(key) ? sewn : 1)));
	});
	const hinges = Int32Array.from(hinge),
		spread = Float64Array.from(weights),
		give = Float64Array.from(softness);
	// No thread is long enough to let two points of a piece further apart than
	// they were cut. Short edges alone take many passes to find that out, and a
	// fine mesh would sag like rubber meanwhile.
	const tied = Int32Array.from(ties.flatMap(([a, b]) => [a, b])),
		taut = Float64Array.from(ties, ([, , length]) => length);
	const near = new Int32Array(n).fill(-1);
	let pairs = new Int32Array(0);
	const joined = new Set();
	for (let i = 0; i < count; i++) joined.add(ends[2 * i] * n + ends[2 * i + 1]).add(ends[2 * i + 1] * n + ends[2 * i]);

	// Cloth keeps `thick` from itself. What the cut lays closer than that stays so.
	function touching(thick) {
		const found = [];
		const around = cubes(x, thick * 1.5);
		for (let i = 0; i < n; i++)
			around(x[3 * i], x[3 * i + 1], x[3 * i + 2], (j) => {
				if (j <= i || size(x[3 * i] - x[3 * j], x[3 * i + 1] - x[3 * j + 1], x[3 * i + 2] - x[3 * j + 2]) > thick * 1.5) return;
				if (!joined.has(i * n + j)) found.push(i, j);
			});
		pairs = Int32Array.from(found);
	}

	// One sixtieth of a second. `body` has points with outward normals, and where
	// each point was the frame before.
	function frame(body, { gravity = 9.8, steps = 10, drag = 2, margin = 0.003, friction = 0.4, thick = 0.0045, fastest = 2.5, reach = 0.012 } = {}) {
		if (body.reach !== reach) Object.assign(body, { reach, around: cubes(body.position, reach) });
		const { around } = body;
		for (let i = 0; i < n; i++) {
			let least = reach * reach;
			near[i] = -1;
			const px = x[3 * i],
				py = x[3 * i + 1],
				pz = x[3 * i + 2];
			around(px, py, pz, (j) => {
				const dx = body.position[3 * j] - px,
					dy = body.position[3 * j + 1] - py,
					dz = body.position[3 * j + 2] - pz;
				const d = dx * dx + dy * dy + dz * dz;
				if (d < least) {
					least = d;
					near[i] = j;
				}
			});
		}
		if (thick) touching(thick);
		const dt = 1 / 60 / steps,
			keep = max(0, 1 - drag * dt),
			per = 1 / (dt * dt);
		for (let s = 1; s <= steps; s++) {
			from.set(x);
			for (let i = 0; i < n; i++) {
				v[3 * i + 1] -= gravity * dt;
				const speed = size(v[3 * i], v[3 * i + 1], v[3 * i + 2]),
					slow = keep * (speed > fastest ? fastest / speed : 1);
				for (let k = 3 * i; k < 3 * i + 3; k++) x[k] += (v[k] *= slow) * dt;
			}
			for (let i = 0; i < count; i++) {
				const a = 3 * ends[2 * i],
					b = 3 * ends[2 * i + 1];
				const dx = x[b] - x[a],
					dy = x[b + 1] - x[a + 1],
					dz = x[b + 2] - x[a + 2];
				const length = sqrt(dx * dx + dy * dy + dz * dz) || 1e-9;
				const over = length - rest[i];
				// A knit gives way when it is pushed together, before it buckles.
				const soft = per / (over > 0 ? stretch : stretch * squash);
				const wa = inverse[ends[2 * i]],
					wb = inverse[ends[2 * i + 1]];
				const move = over / (wa + wb + soft) / length;
				x[a] += wa * move * dx;
				x[a + 1] += wa * move * dy;
				x[a + 2] += wa * move * dz;
				x[b] -= wb * move * dx;
				x[b + 1] -= wb * move * dy;
				x[b + 2] -= wb * move * dz;
			}
			for (let i = 0; i < taut.length; i++) {
				const a = 3 * tied[2 * i],
					b = 3 * tied[2 * i + 1];
				const dx = x[b] - x[a],
					dy = x[b + 1] - x[a + 1],
					dz = x[b + 2] - x[a + 2];
				const far = dx * dx + dy * dy + dz * dz;
				if (far <= taut[i] * taut[i]) continue;
				const wa = inverse[tied[2 * i]],
					wb = inverse[tied[2 * i + 1]];
				const move = (1 - taut[i] / sqrt(far)) / (wa + wb);
				x[a] += wa * move * dx;
				x[a + 1] += wa * move * dy;
				x[a + 2] += wa * move * dz;
				x[b] -= wb * move * dx;
				x[b + 1] -= wb * move * dy;
				x[b + 2] -= wb * move * dz;
			}
			for (let i = 0; i < give.length; i++) {
				const o = 4 * i;
				let sx = 0,
					sy = 0,
					sz = 0,
					w = 0;
				for (let k = o; k < o + 4; k++) {
					const p = 3 * hinges[k],
						c = spread[k];
					sx += c * x[p];
					sy += c * x[p + 1];
					sz += c * x[p + 2];
					w += c * c * inverse[hinges[k]];
				}
				const move = 1 / (w + give[i] * per);
				for (let k = o; k < o + 4; k++) {
					const p = 3 * hinges[k],
						c = spread[k] * inverse[hinges[k]] * move;
					x[p] -= c * sx;
					x[p + 1] -= c * sy;
					x[p + 2] -= c * sz;
				}
			}
			for (let i = 0; i < pairs.length; i += 2) {
				const a = 3 * pairs[i],
					b = 3 * pairs[i + 1];
				const dx = x[b] - x[a],
					dy = x[b + 1] - x[a + 1],
					dz = x[b + 2] - x[a + 2];
				const d = sqrt(dx * dx + dy * dy + dz * dz);
				if (d >= thick || d < 1e-9) continue;
				const move = (0.25 * (thick - d)) / d;
				x[a] -= move * dx;
				x[a + 1] -= move * dy;
				x[a + 2] -= move * dz;
				x[b] += move * dx;
				x[b + 1] += move * dy;
				x[b + 2] += move * dz;
			}
			// What went into the body comes out, and friction holds what slides less
			// than it presses.
			const { position: b, last, normal } = body;
			const t = s / steps;
			for (let i = 0; i < n; i++) {
				const j = 3 * near[i],
					p = 3 * i;
				if (j < 0) continue;
				const nx = normal[j],
					ny = normal[j + 1],
					nz = normal[j + 2];
				const mx = b[j] - last[j],
					my = b[j + 1] - last[j + 1],
					mz = b[j + 2] - last[j + 2];
				const depth = margin - ((x[p] - last[j] - t * mx) * nx + (x[p + 1] - last[j + 1] - t * my) * ny + (x[p + 2] - last[j + 2] - t * mz) * nz);
				if (depth <= 0) continue;
				x[p] += depth * nx;
				x[p + 1] += depth * ny;
				x[p + 2] += depth * nz;
				let sx = x[p] - from[p] - mx / steps,
					sy = x[p + 1] - from[p + 1] - my / steps,
					sz = x[p + 2] - from[p + 2] - mz / steps;
				const out = sx * nx + sy * ny + sz * nz;
				sx -= out * nx;
				sy -= out * ny;
				sz -= out * nz;
				const slid = size(sx, sy, sz);
				const hold = slid > 1e-12 ? min(1, (friction * depth) / slid) : 0;
				x[p] -= hold * sx;
				x[p + 1] -= hold * sy;
				x[p + 2] -= hold * sz;
			}
			for (let k = 0; k < 3 * n; k++) v[k] = (x[k] - from[k]) / dt;
		}
	}
	// How far the threads are stretched, for a look at whether it hangs true.
	const strain = () => {
		let sum = 0,
			most = 0;
		for (let i = 0; i < count; i++) {
			const [a, b] = [3 * ends[2 * i], 3 * ends[2 * i + 1]];
			const e = size(x[a] - x[b], x[a + 1] - x[b + 1], x[a + 2] - x[b + 2]) / rest[i] - 1;
			sum += max(0, e);
			most = max(most, e);
		}
		return [sum / count, most];
	};
	return { x, v, frame, strain };
}
