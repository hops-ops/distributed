// What a tailor does with a jacket that hangs (coat.mjs). Every piece is a panel: a map from the
// unit square onto the jacket's pattern. Panels meet at seams, where the upper layer laps
// over the lower, and end in edges with the thickness of turned cloth. Folds are where the cloth
// hangs in them, and whatever is sewn on it follows them.
//
// Beside the usual attributes a part carries `seam`, the distance to the nearest seam in metres.
import * as T from 'three';
import { bound, laid, necked } from '/coat.mjs';
import { V, tau, clamp, smooth, mix, neutral } from '/patterns.mjs';

const { sin, cos, abs, min, max, hypot, floor } = Math;

// How a side of a panel is finished: columns of vertices from the side
// inward, as [distance, lift]. A lap ends in a wall onto the layer below and
// is raised as far as the seam allowance under it. A free edge turns around
// and shows its inside. A side under another panel runs on beneath it.
const FAR = 0.03;
const finish = {
	lap: [[0, -0.0012], [0.0004, 0.0013], [0.0019, 0.0021], [0.0093, 0.002], [0.0128, 0.0003]],
	free: [[0.03, -0.0034], [0.0012, -0.0036], [-0.0009, -0.0012], [0.0006, 0.0011], [0.0024, 0.0017], [0.011, 0.0012]],
	// Ribbing is one layer that is folded over.
	fold: [[0.008, -0.0028], [-0.0004, -0.0008], [0.0012, 0.001]],
	under: [[-0.006, -0.0007]],
	// Or it ends at the seam, where a fold would push what runs on beneath through the other side.
	butt: [[0, -0.0007]],
	none: [[0, 0]]
};
// The seam coordinate: 0 at the edge of a lap and FAR away from any seam, so
// its two rows of stitches lie at fixed values. Edges have one row, which is
// the outer of the two. From FAR it runs up to 2 FAR at a side that goes
// under a lap. Nothing crosses a row of stitches on the way between them.
const single = 0.0053,
	TWIN = 0.0085;
const coordinate = {
	lap: (d) => min(FAR, max(0, d)),
	edge: (d) => min(FAR, max(0, d) + single),
	// Its turn dips toward 0, where cloth is rubbed.
	free: (d) => min(FAR, (d < 0 ? 3 * d : d) + single),
	fold: () => FAR,
	under: (d) => 2 * FAR - min(FAR, max(0, d)),
	butt: (d) => 2 * FAR - min(FAR, max(0, d)),
	none: () => FAR
};

// Spread n columns over a length between two finished sides.
function columns(length, n, first, last) {
	const a = finish[first === 'edge' ? 'lap' : first],
		b = finish[last === 'edge' ? 'lap' : last];
	const start = a.at(-1)[0],
		stop = length - b.at(-1)[0];
	const within = (d) => min(d, 0.45 * length);
	const out = a.map(([d, lift]) => ({ d: within(d), lift, from: within(d), to: length - within(d) }));
	for (let i = 1; i < n; i++) {
		const d = mix(start, stop, i / n);
		out.push({ d, lift: 0, from: d, to: length - d });
	}
	for (const [d, lift] of [...b].reverse())
		out.push({ d: length - within(d), lift, from: length - within(d), to: within(d) });
	return out;
}

// A curve through points of the pattern, by its length.
function rope(...pieces) {
	const points = pieces.flatMap((piece, j) =>
		Array.from({ length: 33 - (j > 0) }, (_, i) => piece((i + (j > 0)) / 32))
	);
	const length = [0];
	for (let i = 1; i < points.length; i++) length.push(length[i - 1] + hypot(points[i][0] - points[i - 1][0], points[i][1] - points[i - 1][1]));
	return (t) => {
		const s = t * length.at(-1);
		let i = 1;
		while (i < points.length - 1 && length[i] < s) i++;
		const w = (s - length[i - 1]) / max(1e-6, length[i] - length[i - 1]);
		return points[i].map((x, k) => mix(points[i - 1][k], x, w));
	};
}

// Fill the inside of four curves that meet at the corners.
export function patch(bottom, top, left, right) {
	const [p, q, r, s] = [bottom(0), bottom(1), top(0), top(1)];
	return (u, v) => {
		const [b, t, l, e] = [bottom(u), top(u), left(v), right(v)];
		return b.map(
			(_, k) =>
				mix(b[k], t[k], v) +
				mix(l[k], e[k], u) -
				mix(mix(p[k], q[k], u), mix(r[k], s[k], u), v)
		);
	};
}

// Straight lines on a pattern, and a panel between four curves by their length.
export const line = (f, y0, y1) => (t) => [f(mix(y0, y1, t)), mix(y0, y1, t)];
export const level = (x0, x1, y) => (t) => [mix(x0, x1, t), y];
export const cut = (...curves) => {
	const at = patch(...curves.map((f) => rope(...[f].flat())));
	// Where a curve turns sharply between two corners the panel would fold over itself.
	const turns = Array.from({ length: 24 * 24 }, (_, i) => {
		const [u, v] = [(i % 24) / 24, Math.floor(i / 24) / 24];
		const [p, q, r] = [at(u, v), at(u + 1 / 24, v), at(u, v + 1 / 24)];
		return (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0]);
	});
	if (min(...turns) < 0 && max(...turns) > 0) throw Error('a panel folds over itself');
	return at;
};
export const part = (f, a, b) => (t) => f(mix(a, b, t));
export const mirrored = (f) => (t) => {
	const [x, y] = f(t);
	return [-x, y];
};
// Where a seam reaches a height, by its length.
export const reaches = (f, y) => {
	let t = 0;
	for (let step = 0.5; step > 1e-5; step /= 2) if (f(t + step)[1] < y) t += step;
	return t;
};

// Buttons and zips are too small to show the scratches mapped onto a buckle.
export function bare(ctx, name) {
	const metal = ctx.group.getObjectByName(name).material.clone();
	metal.map = metal.normalMap = metal.roughnessMap = metal.metalnessMap = null;
	return metal;
}

// The pieces of a jacket and the seams between them, for all that is sewn on it. Metres on the
// pattern: x from the middle of the front or the back, y up from where the shoulder meets the neck.
export function tailor(ctx, coat) {
	const c = coat.cut,
		on = laid(coat),
		necks = necked(coat);
	const front = (side) => (x, y) => on('front ' + side, side * x, y);
	const behind = (x, y) => on('back', x, y);
	// A point `out` metres off the cloth.
	const off = ({ from, shapes }, out) => ({ from, shapes: shapes.map(({ at, out: way }) => at.clone().addScaledVector(way, out)) });
	const parts = [];
	// Begin a part of the game's model: `like` has its material, and a metre has so many tiles of it.
	const part = (name, like, tiles = 1) => {
		const made = { name, like, tiles, spots: [], uv: [], seam: [], color: [], index: [], trim: [] };
		parts.push(made);
		return made;
	};

	// Sew one panel. surface maps the unit square to places on the cloth. The sides are
	// named as in finish, with edge for a lap that has one row of stitches.
	// A side can also change along its length: sewn(v) is 1 where it laps.
	function panel(part, surface, nu, nv, { left = 'none', right = 'none', bottom = 'none', top = 'none', lift = 0, flip = false, sewn, stitched = false, color = neutral } = {}) {
		const { spots, uv, seam, index, tiles } = part;
		const dye = new T.Color(color);
		const where = (u, v) => surface(u, v).shapes[0].at;
		const measure = (line) => {
			const n = 40,
				at = [0];
			let last = line(0);
			for (let i = 1; i <= n; i++) {
				const next = line(i / n);
				at.push(at[i - 1] + next.distanceTo(last));
				last = next;
			}
			const length = at[n];
			// Metres along the line to its parameter. Run on past both ends.
			const find = (d) => {
				if (d <= 0) return d / max(1e-6, at[1] * n);
				if (d >= length) return 1 + (d - length) / max(1e-6, (length - at[n - 1]) * n);
				let i = 1;
				while (at[i] < d) i++;
				return (i - (at[i] - d) / (at[i] - at[i - 1])) / n;
			};
			return { length, find };
		};
		const cols = columns(1, nu, left, right).length,
			rows = columns(1, nv, bottom, top).length;
		const across = Array.from({ length: rows }, (_, j) => measure((t) => where(t, clamp((j - 1) / max(1, rows - 3)))));
		const along = Array.from({ length: cols }, (_, i) => measure((t) => where(clamp((i - 1) / max(1, cols - 3)), t)));
		const wide = across.map(({ length }) => columns(length, nu, left, right)),
			high = along.map(({ length }) => columns(length, nv, bottom, top));
		const origin = spots.length;
		for (let j = 0; j < rows; j++)
			for (let i = 0; i < cols; i++) {
				const a = wide[j][i],
					b = high[i][j];
				const u = across[j].find(a.d),
					v = along[i].find(b.d);
				const lap = sewn ? sewn(v) : 1;
				const relief = a.lift < 0 || b.lift < 0 ? min(a.lift, b.lift) : max(a.lift * lap, b.lift);
				spots.push(off(surface(u, v), lift + relief));
				// A mirrored panel is cut from the same cloth, not from its reflection.
				uv.push((flip ? -1 : 1) * tiles * (a.d - wide[j].at(-1).d / 2), tiles * b.d);
				part.color.push(dye);
				const near = [
					sewn && lap < 0.5 ? 2 * FAR - min(FAR, max(0, a.to)) : coordinate[right](a.to),
					coordinate[left](a.from),
					coordinate[bottom](b.from),
					coordinate[top](b.to)
				];
				const over = min(...near),
					under = max(...near);
				seam.push(stitched ? TWIN : over < FAR / 2 || FAR - over >= under - FAR ? min(over, FAR) : under);
				if (i && j) {
					const c = origin + j * cols + i;
					const [q, r, s] = [c - cols - 1, c - cols, c - 1];
					index.push(...(flip ? [q, s, r, r, s, c] : [q, r, s, r, c, s]));
				}
			}
	}

	// A cord, a zip or a piping of radius r along places on the cloth, `lift` metres off it.
	function cord(part, path, r, n, { color = neutral, lift = 0, round = 5, flat = 1 } = {}) {
		const line = Array.from({ length: n + 1 }, (_, i) => path(i / n));
		const dye = new T.Color(color),
			origin = part.spots.length;
		let length = 0;
		for (let i = 0; i <= n; i++) {
			const frames = [0, 1].map((k) => {
				const [a, b, here] = [line[max(0, i - 1)], line[min(n, i + 1)], line[i]].map(({ shapes }) => shapes[k]);
				const across = b.at.clone().sub(a.at).cross(here.out).normalize();
				return { middle: here.at.clone().addScaledVector(here.out, lift), out: here.out, across };
			});
			if (i) length += line[i].shapes[0].at.distanceTo(line[i - 1].shapes[0].at);
			for (let j = 0; j < round; j++) {
				const a = (tau * j) / round;
				part.spots.push({ from: line[i].from, shapes: frames.map(({ middle, out, across }) => middle.clone().addScaledVector(across, r * cos(a)).addScaledVector(out, flat * r * sin(a))) });
				part.uv.push((part.tiles * tau * r * j) / round, part.tiles * length);
				part.seam.push(FAR);
				part.color.push(dye);
				if (!i) continue;
				const q = origin + i * round + j,
					s = origin + i * round + ((j + 1) % round);
				part.trim.push(q - round, q, s - round, s - round, q, s);
			}
		}
		// Close both ends.
		for (const [row, way] of [[0, 1], [n, 0]]) for (let j = 1; j < round - 1; j++) {
			const [p, q, s] = [0, j, j + 1].map((k) => origin + row * round + k);
			part.trim.push(...(way ? [p, q, s] : [p, s, q]));
		}
	}

	// Something turned, such as a button: rings of [radius, height] round a place on the cloth.
	function turned(part, { from, shapes }, profile, { lift = 0, color = neutral, n = 14 } = {}) {
		const dye = new T.Color(color),
			origin = part.spots.length;
		const frames = shapes.map(({ at, out }) => {
			const x = V(0, 1, 0).cross(out).normalize();
			return { at, out, x, y: out.clone().cross(x) };
		});
		for (const [j, [r, z]] of profile.entries())
			for (let i = 0; i < n; i++) {
				const a = (tau * i) / n;
				part.spots.push({
					from,
					shapes: frames.map(({ at, out, x, y }) => at.clone().addScaledVector(out, lift + z).addScaledVector(x, r * cos(a)).addScaledVector(y, r * sin(a)))
				});
				part.uv.push(i / n, j / profile.length);
				part.seam.push(FAR);
				part.color.push(dye);
				if (!j) continue;
				const c = origin + j * n + i,
					d = origin + j * n + ((i + 1) % n);
				part.trim.push(c - n, d - n, c, ...(j < profile.length - 1 ? [d - n, d, c] : []));
			}
	}

	const HEM = -c.length,
		BAND = HEM + c.band;
	// The seams of the pattern, from the bottom up, by their length.
	const seam = (points) => rope((t) => {
		const k = t * (points.length - 1),
			i = min(points.length - 2, floor(k));
		return points[i].map((v, e) => mix(v, points[i + 1][e], k - i));
	});
	const [ahead, aft] = [coat.front, coat.back].map((shape) => ({ side: seam(shape.side), hole: seam(shape.hole), neck: seam(shape.neck), shoulder: seam([...shape.shoulder].reverse()) }));

	// The waistband goes round from one front edge to the other.
	const ends = c.waist + c.lap,
		round = 2 * (ends + c.waist);
	const belt = (s, y) => {
		const [side, x] = s < round / 2 ? [1, s] : [-1, round - s];
		return x < ends ? front(side)(x - c.lap, y) : behind(side * (c.waist + ends - x), y);
	};

	// A sleeve by its turn, from the seam that runs down behind the arm, and its length from
	// the armhole to the cuff.
	const { arm } = coat;
	const crown = arm && seam(arm.cap);
	const over = (q) => {
		let t = 0;
		for (let step = 0.5; step > 1e-5; step /= 2) if (crown(t + step)[0] > q * c.biceps) t += step;
		return crown(t)[1];
	};
	const once = (q) => ((((q + 1) % 2) + 2) % 2) - 1;
	const sleeve = (side) => (turn, y) => on('sleeve ' + side, once(turn) * arm.wide(min(y, -arm.high)), y);
	// The height of the armhole seam at a turn of the sleeve.
	const cap = (turn) => over(once(turn));

	// The neckline w of the way round, from the left edge to the right: q of the way from an edge to
	// the nape, t of it before the shoulder and s behind; its place p on the pattern, the one `far`
	// metres out from it at right angles, with a slant to the side, and the cloth lying at a place.
	const neckline = (w) => {
		const q = 1 - abs(2 * w - 1),
			side = w < 0.5 ? 1 : -1;
		const root = necks(w);
		const t = min(1, q / coat.turn),
			s = max(0, (q - coat.turn) / (1 - coat.turn));
		const [f, g] = q < coat.turn ? [ahead.neck, 1 - t] : [aft.neck, s / 2];
		const [a, b] = [f(max(0, g - 0.01)), f(min(1, g + 0.01))];
		const p = f(g),
			away = [b[1] - a[1], a[0] - b[0]].map((v) => v / hypot(b[0] - a[0], b[1] - a[1]));
		const out = (far, slant = 0) => [p[0] - away[0] * far + slant, p[1] - away[1] * far];
		const lying = ([x, y]) => (q < coat.turn ? front(side)(x, y) : behind(side * x, y));
		return { q, t, s, p, root, out, lying };
	};
	// It is one cloth that runs over the seam of the shoulder and what is sewn there, and does
	// not break where they do. Its points stay sharp.
	const evenly = (rough) => (w) => {
		const own = rough(w),
			reach = min(0.03, w / 2, (1 - w) / 2);
		const near = [-1, -0.5, 0.5, 1].map((k) => rough(w + k * reach));
		const shapes = own.shapes.map((spots, k) =>
			spots.map((spot, i) => (i ? near.reduce((sum, { shapes }) => sum.add(shapes[k][i]), spot.clone()).multiplyScalar(0.2) : spot))
		);
		return { from: own.from, shapes: shapes.map((spots) => new T.CatmullRomCurve3(spots, false, 'centripetal')) };
	};
	// A collar, a lapel or whatever else is turned over from the neckline and lies on the cloth.
	// `reach` is the place on the pattern where it ends, for a place on the neckline.
	// `high` is how far above the neckline it folds.
	function leaf(reach, high = () => c.stand) {
		const rough = (w) => {
			const place = neckline(w),
				{ q, p, root, lying } = place;
			const end = reach(place);
			const [half, edge] = [0.6, 1].map((k) => lying(end.map((v, e) => mix(p[e], v, k))));
			return { from: () => root.from, shapes: [0, 1].map((k) => fold(root.shapes[k], high(q), half.shapes[k], edge.shapes[k], q)) };
		};
		return sheet(evenly(rough));
	}
	// A cloth of its own that starts at the neckline: curves(w) is where it runs from there, with
	// the threads that carry it. Its outside is up at first, or down with a face of -1.
	function sheet(curves, face = 1) {
		const memo = new Map();
		const curve = (w) => memo.get(w) ?? memo.set(w, curves(w)).get(w);
		// It has no cloth of its own to face away from: take the way from its sides.
		return (u, v) => {
			const e = 0.004;
			const at = (u, v) => curve(clamp(u)).shapes.map((curve) => curve.getPoint(clamp(v)));
			const [l, r, d, t] = [at(u - e, v), at(u + e, v), at(u, v - 2 * e), at(u, v + 2 * e)];
			return {
				from: curve(clamp(u)).from(clamp(v)),
				shapes: at(u, v).map((p, k) => ({ at: p, out: r[k].sub(l[k]).cross(t[k].sub(d[k])).normalize().multiplyScalar(-face) }))
			};
		};
	}
	// A place `high` above the neckline, leaning to the neck.
	const above = ({ at }, high, lean) => at.clone().addScaledVector(V(-at.x, 0, -at.z).normalize(), lean * high).add(V(0, high, 0));
	const fold = (root, high, half, edge, q) => {
		const top = above(root, high, 0.2);
		const outward = top.clone().setY(0).normalize();
		outward.add(edge.at.clone().sub(root.at).normalize()).normalize();
		// It lies on whatever is sewn there: a seam, a flap, a band.
		const clear = 0.0065;
		const end = edge.at.clone().addScaledVector(edge.out, clear);
		const middle = top.clone().lerp(end, 0.55).addScaledVector(edge.out, 0.003 * smooth(q / 0.2) + 0.001);
		middle.addScaledVector(half.out, max(0, clear - middle.clone().sub(half.at).dot(half.out)));
		return [root.at, root.at.clone().lerp(top, 0.6), top, top.clone().addScaledVector(outward, 0.2 * high).add(V(0, -0.05 * high, 0)), middle, end];
	};

	// Hand the parts to the game, with no more than `triangles[name]` in each.
	function finish(triangles = {}) {
		const float = (values, n) => new T.Float32BufferAttribute(values, n);
		for (const { name, like, spots, uv, seam, color, index, trim } of parts)
			bound(ctx, coat, { name, material: typeof like === 'string' ? ctx.group.getObjectByName(like).material : like, spots, index, trim, color, extra: { uv: float(uv, 2), seam: float(seam, 1) }, triangles: triangles[name] });
	}
	return { c, coat, on, HEM, BAND, front, behind, part, panel, cord, turned, seam, ahead, aft, belt, round, ends, sleeve, cap, neckline, above, evenly, leaf, sheet, finish };
}
