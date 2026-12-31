// The biker jacket, the varsity jacket, the hoodie, the vest and the tunic, sewn on cloth that hangs
// (coat.mjs) with the tools of sewing.mjs. The denim jacket has a pattern of its own (trucker.mjs).
import { cuts, hang, DENIM, FLEECE, LEATHER, MELTON, WOOL } from '/coat.mjs';
import { trucker } from '/trucker.mjs';
import { tailor, bare, line, level, cut, part, mirrored, reaches } from '/sewing.mjs';
import { V, smooth, mix, sides, tau, ink, ivory, steel, gold, neutral } from '/patterns.mjs';

const { sin, cos, abs, min } = Math;

// What all of them have: fronts, a back and sleeves without a seam across them.
function block(ctx, coat, id, cloth) {
	const sew = tailor(ctx, coat);
	const { c, HEM, BAND, front, behind, ahead, aft, panel, sleeve, cap } = sew;
	const name = 'coat_' + id;
	// Of wool a tile is a metre here, for the repeat comes later (textiles.mjs), of leather 14 cm.
	const kinds = { Textile: ['Tunic_Textile'], Leather: ['Tunic_Leather', 7.3], Steel: [bare(ctx, 'Harness_Steel')], Bronze: [bare(ctx, 'Tunic_Bronze')] };
	const made = (kind, shell = '') => sew.part(`${name}${shell}_${kind}`, ...kinds[kind]);
	const shell = made(cloth, '_Shell');
	const [foot, sole] = [ahead, aft].map(({ side }) => reaches(side, BAND));
	const flank = [part(ahead.side, foot, 1), ahead.hole],
		rear = [part(aft.side, sole, 1), aft.hole];
	const over = (shape, neck) => [(t) => shape.shoulder(1 - t), ...neck, mirrored(shape.shoulder)];
	const whole = (sides, top) => cut(level(sides[0](0)[0], -sides[0](0)[0], BAND), top, sides, sides.map(mirrored));
	const armhole = c.sleeve ? 'lap' : 'free';
	const back = whole(rear, over(aft, [aft.neck]));
	panel(shell, (u, v) => behind(...back(u, v)), 44, 46, { left: armhole, right: armhole, bottom: 'under', top: 'lap' });
	const across = (x, y) => front(x < 0 ? -1 : 1)(abs(x), y);
	if (c.closed === 0 && !c.vee) {
		const chest = whole(flank, over(ahead, [ahead.neck, mirrored((t) => ahead.neck(1 - t))]));
		panel(shell, (u, v) => across(...chest(u, v)), 44, 46, { left: 'lap', right: 'lap', bottom: 'under', top: 'under', flip: true });
	} else {
		const edge = () => -c.lap;
		const chest = cut(level(edge(), ahead.side(foot)[0], BAND), [part(ahead.neck, 1, 0), ahead.shoulder], line(edge, BAND, ahead.neck(1)[1]), flank);
		for (const side of sides) panel(shell, (u, v) => front(side)(...chest(u, v)), 24, 46, { left: 'free', right: armhole, bottom: 'under', top: c.vee ? 'butt' : 'under', flip: side < 0 });
	}
	// The seam of a sleeve runs down behind the arm.
	const start = -0.72;
	// Strips of cloth one above another, each of its own colour, between the heights `marks`.
	const strips = (into, at, nu, marks, dyes, rows, { bottom, top, ...how }) =>
		dyes.forEach((color, i) => panel(into, (u, v) => at(u, mix(marks[i](u), marks[i + 1](u), v)), nu, rows[i], { ...how, color, bottom: i ? 'none' : bottom, top: i < dyes.length - 1 ? 'none' : top }));
	const heights = (y0, y1, shares) => shares.map((t) => () => mix(y0, y1, t));
	// Sleeves, with stripes from one height to the next.
	const arms = (into, dyes = [neutral], stripes = []) => {
		for (const side of sides) {
			const arm = sleeve(side),
				turn = (u) => start + 2 * u;
			const marks = [(u) => cap(turn(u)), ...stripes.map((y) => () => y), () => coat.arm.gathered];
			strips(into, (u, y) => arm(turn(u), y), 32, marks, dyes, dyes.map((_, i) => (dyes.length < 2 ? 60 : i % 2 ? 1 : i % 4 ? 2 : 28)), { left: 'under', right: 'lap', bottom: 'butt', top: 'under', flip: side < 0 });
		}
	};
	// A band around the wrist between two heights, with stripes that begin and end at `shares` of it.
	const ring = (into, y0, y1, { dyes = [neutral], shares = [0, 1], ...how }) => {
		for (const side of sides) strips(into, (u, y) => sleeve(side)(start + 2 * u, y), dyes.length > 1 ? 20 : 26, heights(y0, y1, shares), dyes, dyes.map(() => (dyes.length > 1 ? 1 : 3)), { bottom: 'free', top: 'free', flip: side < 0, ...how });
	};
	// The band at the hem, closed behind or open in front.
	const girdle = (into, y0, y1, { dyes = [neutral], shares = [0, 1], ...how }) => {
		const shut = c.closed === 0 && !c.vee,
			end = how.top ?? 'free';
		strips(into, (u, y) => sew.belt((shut ? (u + 0.5) % 1 : u) * sew.round, y), dyes.length > 1 ? 48 : 64, heights(y0, y1, shares), dyes, dyes.map(() => (dyes.length > 1 ? 1 : 3)), { ...(!shut && { left: end, right: end }), bottom: 'free', top: 'free', ...how });
	};
	const pocket = (side) => (t) => front(side)(mix(c.zip[0], c.zip[2], t), BAND + mix(c.zip[1], c.zip[3], t));
	return { ...sew, made, shell, pocket, across, strips, heights, arms, ring, girdle, start, name, edge: (side, t) => front(side)(0.002 - c.lap, mix(HEM + 0.004, ahead.neck(1)[1], t)) };
}

// Turned into a jacket's own collar and lapels: from q0 to q1 of the way from the front to the nape.
const turned = (sew, into, surface, w0, w1, n, how = {}) => sew.panel(into, (u, v) => surface(mix(w0, w1, u), v), n, 9, { left: 'free', right: 'free', bottom: 'butt', top: 'free', flip: true, ...how });

// A collar that stands on the neckline and leans to the neck, `lean(q)` metres for a metre of its
// height at q of the way from the front to the nape. It may begin a little way down the cloth, `lap`
// metres, where the edge of that is too coarse to follow the neckline.
const upright = ({ c, neckline, above, sheet, evenly }, { lap = 0, lean = () => 0.12 } = {}) => sheet(evenly((w) => {
	const { q, root, out, lying } = neckline(w);
	const foot = lap ? lying(out(lap)).shapes.map(({ at, out }) => [at.clone().addScaledVector(out, 0.003)]) : [[], []];
	return { from: () => root.from, shapes: root.shapes.map((at, k) => [...foot[k], ...[0, 0.5, 1].map((t) => above(at, c.rib * t, lean(q) * t))]) };
}), -1);

const SNAP = [[0.0062, -0.003], [0.0062, 0.0008], [0.0046, 0.0022], [0, 0.0024]];

function lapels(sew, into, { color, wide, collar, metal, hue }) {
	const { c, coat } = sew;
	// A lapel is widest at two thirds of its way up, where a notch parts it from the collar.
	const notch = 0.66 * coat.turn;
	const lapel = sew.leaf(({ q, out }) => out(wide * smooth(q / (0.92 * notch)) ** 0.8 + 0.004));
	const leaf = sew.leaf(({ q, out }) => out(mix(collar[0], collar[1], smooth((q - notch) / (0.4 * coat.turn))), 0.02 * (1 - smooth((q - notch) / 0.12))), (q) => c.stand + 0.022 * smooth((q - notch) / 0.3));
	for (const [w0, w1] of [[0.0, notch / 2], [1 - notch / 2, 1]]) turned(sew, into, lapel, w0, w1, 16, { color });
	turned(sew, into, leaf, notch / 2 + 0.004, 1 - notch / 2 - 0.004, 40, { color });
	for (const w of [0.42 * notch, 1 - 0.42 * notch]) sew.turned(metal, lapel(w, 0.86), SNAP, { lift: 0.002, color: hue, n: 10 });
}

function biker(ctx, coat, triangles) {
	const sew = block(ctx, coat, 2, 'Leather');
	const { c, HEM, BAND, front, behind, cord, panel, sleeve, start, made, shell, edge } = sew;
	const trim = made('Leather'),
		metal = made('Steel');
	sew.arms(shell);
	sew.girdle(shell, HEM, BAND + 0.004, { lift: 0.003 });
	sew.ring(shell, coat.arm.gathered + 0.003, -c.sleeve, { lift: 0.0028 });
	lapels(sew, trim, { color: 0x343237, wide: 0.085, collar: [0.062, 0.05], metal, hue: steel });
	const top = c.closed === 0 ? 1 : 0;
	for (const side of sides) {
		cord(metal, (t) => edge(side, t * top), 0.0026, 26, { color: steel, lift: 0.003, flat: 0.8 });
		// Pockets pitched toward the hand, closed with zips.
		const pocket = sew.pocket(side);
		cord(trim, pocket, 0.0055, 9, { color: ink, lift: 0.0006, flat: 0.45 });
		cord(metal, pocket, 0.0024, 9, { color: steel, lift: 0.003 });
		sew.turned(metal, pocket(0.98), [[0.0046, 0], [0.0046, 0.003], [0, 0.0036]], { lift: 0.0044, color: steel, n: 8 });
		// Quilting over the upper arm and a zip up from the cuff.
		for (let j = 0; j < 4; j++) panel(trim, (u, v) => sleeve(side)(mix(-0.5, 0.62, u), -0.15 - 0.022 * j - 0.0216 * v), 12, 1, { bottom: 'lap', top: 'lap', lift: 0.001, color: 0x2a2b32, flip: side < 0 });
		cord(metal, (t) => sleeve(side)(0.3, mix(-c.sleeve + 0.004, -c.sleeve + 0.13, t)), 0.0024, 10, { color: steel, lift: 0.0044 });
		cord(trim, (t) => behind(side * c.back * mix(0.5, 0.56, t), mix(BAND, -0.15, t)), 0.0016, 12, { color: 0x443a35, lift: 0.0014, round: 3 });
	}
	for (const y of [0, 0.007]) cord(trim, (t) => behind(mix(-0.93, 0.93, t) * c.tip[0] * 0.9, -0.125 - y - 0.012 * sin(Math.PI * t)), 0.0014, 16, { color: 0x443a35, lift: 0.0014, round: 3 });
	sew.finish(triangles);
}

function vest(ctx, coat, triangles) {
	const sew = block(ctx, coat, 6, 'Leather');
	const { c, HEM, BAND, front, behind, cord, panel, made, shell, edge } = sew;
	const trim = made('Leather'),
		metal = made('Bronze');
	sew.girdle(shell, HEM, BAND + 0.004, { lift: 0.003 });
	lapels(sew, trim, { color: 0x343237, wide: 0.075, collar: [0.058, 0.048], metal, hue: gold });
	for (const side of sides) {
		const flip = side < 0;
		cord(metal, (t) => edge(side, t), 0.0024, 26, { color: gold, lift: 0.003, flat: 0.8 });
		const k = c.front / 0.268;
		const flap = (u, v) => front(side)(k * mix(0.055, 0.15, u), -0.265 - (1 - v) * (0.034 + 0.014 * (1 - abs(2 * u - 1))));
		panel(trim, flap, 8, 4, { left: 'free', right: 'free', bottom: 'free', top: 'lap', lift: 0.0034, color: 0x3c2e2a, flip });
		sew.turned(metal, flap(0.5, 0.35), SNAP, { lift: 0.006, color: gold, n: 10 });
		const pocket = sew.pocket(side);
		cord(trim, pocket, 0.006, 9, { color: ink, lift: 0.0008, flat: 0.5 });
		cord(trim, (t) => behind(side * c.back * mix(0.5, 0.56, t), mix(BAND, -0.15, t)), 0.0016, 12, { color: 0x483a34, lift: 0.0014, round: 3 });
	}
	for (const y of [0, 0.007]) cord(trim, (t) => behind(mix(-0.93, 0.93, t) * c.tip[0] * 0.9, -0.125 - y - 0.012 * sin(Math.PI * t)), 0.0014, 16, { color: 0x483a34, lift: 0.0014, round: 3 });
	sew.finish(triangles);
}

function varsity(ctx, coat, triangles) {
	const sew = block(ctx, coat, 3, 'Textile');
	const { c, HEM, BAND, front, behind, cord, panel, made, edge } = sew;
	const arms = made('Leather'),
		knit = made('Textile'),
		metal = made('Steel');
	const cream = 0xe1d6be,
		red = 0x8b3231;
	sew.arms(arms, [cream, red, cream, red, cream], [-0.263, -0.285, -0.299, -0.321]);
	// Ribbing with two stripes at the hem and the wrists, and with one at the neck.
	const rib = 0x28262c;
	const knitted = { dyes: [rib, ivory, rib, ivory, rib], shares: [0, 0.26, 0.4, 0.6, 0.74, 1], bottom: 'fold', top: 'fold', lift: 0.0026 };
	sew.girdle(knit, HEM, BAND + 0.004, knitted);
	sew.ring(knit, coat.arm.gathered + 0.004, -c.sleeve, knitted);
	// The neck is round and the neckline wide: knitted ribbing closes the room at its sides.
	const lean = (q) => 0.12 + 0.75 * smooth((q - 0.25) / 0.25) - 0.3 * smooth((q - 0.7) / 0.3);
	sew.strips(knit, upright(sew, { lean }), 40, sew.heights(0, 1, [0, 0.7, 0.86, 1]), [rib, ivory, rib], [2, 1, 1], { left: 'fold', right: 'fold', bottom: 'butt', top: 'fold', lift: 0.001 });
	for (const side of sides) {
		cord(metal, (t) => edge(side, t), 0.0024, 28, { color: steel, lift: 0.002, flat: 0.8 });
		const pocket = sew.pocket(side);
		cord(knit, pocket, 0.0055, 9, { color: ink, lift: 0.0006, flat: 0.45 });
		cord(knit, pocket, 0.0022, 9, { color: ivory, lift: 0.003 });
		cord(knit, (t) => behind(side * c.back * mix(0.5, 0.56, t), mix(BAND, -0.15, t)), 0.0016, 12, { color: ivory, lift: 0.0014, round: 3 });
	}
	for (const y of [0, 0.008]) cord(knit, (t) => behind(mix(-0.93, 0.93, t) * c.tip[0] * 0.9, -0.125 - y - 0.012 * sin(Math.PI * t)), 0.0015, 16, { color: ivory, lift: 0.0014, round: 3 });
	// A felt star on the wearer's left, with its border.
	const star = (a, r) => front(1)(0.125 * (c.front / 0.285) + r * (0.036 + 0.011 * cos(5 * a)) * sin(a), -0.2 + r * (0.036 + 0.011 * cos(5 * a)) * cos(a));
	panel(knit, (u, v) => star(tau * u, mix(0.003, 1, v)), 30, 2, { lift: 0.003, color: ivory });
	cord(knit, (t) => star(tau * t, 1), 0.0026, 40, { color: 0xdbb36a, lift: 0.0026, round: 4 });
	sew.finish(triangles);
}

// A hood that is down: a bag that hangs from the neckline over the back and comes up again to its
// opening, which runs round the neck to the throat. Sections of it at the throat, over the shoulder
// and at the nape, in metres down the cloth it lies on and off that cloth.
const HOOD = [
	[[0, 0.002], [0.011, 0.007], [0.022, 0.01], [0.031, 0.017], [0.033, 0.027], [0.027, 0.036], [0.017, 0.04], [0.007, 0.038], [0.001, 0.031]],
	[[0, 0.003], [0.02, 0.008], [0.046, 0.01], [0.066, 0.019], [0.073, 0.036], [0.064, 0.053], [0.043, 0.063], [0.02, 0.066], [0.002, 0.059]],
	[[0, 0.003], [0.055, 0.008], [0.125, 0.01], [0.182, 0.018], [0.202, 0.045], [0.182, 0.074], [0.117, 0.087], [0.043, 0.083], [-0.02, 0.063]]
];
const hood = ({ neckline, evenly, sheet }) => sheet(evenly((w) => {
	const { q, root, out: beyond, lying } = neckline(w);
	const near = [smooth(q / 0.5), smooth((q - 0.42) / 0.58) ** 0.8];
	const profile = HOOD[0].map((_, i) => {
		const [front, side, back] = HOOD.map((points) => points[i]);
		const [d, h] = front.map((_, e) => mix(mix(front[e], side[e], near[0]), back[e], near[1]));
		// The outer layer sags in a few soft folds that run to the lowest point of the bag.
		const outside = smooth((i - 3) / 3) * smooth((q - 0.25) / 0.3);
		return [d + 0.004 * outside * sin(23 * w + 1), h + 0.005 * outside * sin(37 * w + 0.6 * i)];
	});
	const under = profile.map(([d]) => lying(beyond(Math.max(0, d))));
	const curves = [0, 1].map((k) => {
		// One way out for a whole section, or the layers cross where the cloth below is hollow.
		const out = under.reduce((sum, { shapes }) => sum.add(shapes[k].out), V(0, 1, 0)).normalize();
		return profile.map(([d, h], i) => under[i].shapes[k].at.clone().addScaledVector(out, h).add(V(0, Math.max(0, -d), 0)));
	});
	// Down the back it goes with the cloth that carries it, and at its edge with the neckline. The
	// change is gradual: a step would be a crease in every pose but the one it is sewn in.
	const carried = [root, ...under.slice(1)];
	const from = (v) => {
		const i = Math.min(7, Math.floor(8 * v));
		return [1 + i - 8 * v, 8 * v - i].flatMap((share, k) => carried[i + k].from.map(([point, w]) => [point, w * share]));
	};
	return { from, shapes: curves };
}), -1);

function hoodie(ctx, coat, triangles) {
	const sew = block(ctx, coat, 5, 'Textile');
	const { c, HEM, BAND, on, front, across, cord, panel, made, shell } = sew;
	const knit = made('Textile'),
		metal = made('Steel');
	sew.arms(shell);
	sew.girdle(knit, HEM, BAND + 0.004, { lift: 0.0024, dyes: [0x202626], bottom: 'fold', top: 'fold' });
	sew.ring(knit, coat.arm.gathered + 0.004, -c.sleeve, { lift: 0.0024, dyes: [0x28282b], bottom: 'fold', top: 'fold' });
	panel(shell, hood(sew), 56, 26, { left: 'lap', right: 'lap', bottom: 'butt', top: 'edge' });
	// One pocket for both hands, open at its slanted sides.
	const k = c.front / 0.288;
	const pouch = (u, v) => across(k * (2 * u - 1) * mix(0.15, 0.1, smooth((v - 0.2) / 0.8)), BAND + 0.009 + 0.18 * v);
	panel(shell, pouch, 22, 12, { left: 'free', right: 'free', bottom: 'under', top: 'lap', lift: 0.0042 });
	for (const side of sides) {
		const lace = (t) => front(side)(mix(0.026, 0.034 + 0.006 * side, t) + 0.003 * sin(5 * t + side), -c.drop - 0.006 - (0.17 + 0.012 * side) * t);
		cord(knit, lace, 0.0031, 16, { color: ivory, lift: 0.0044 });
		cord(metal, (t) => lace(mix(0.985, 1.05, t)), 0.0037, 3, { color: steel, lift: 0.0044 });
	}
	sew.finish(triangles);
}

// The ranger's tunic: a short sleeved coat to the thighs, in panels, open below the belt in front,
// with leather down the middle, round the neck and round the sleeves.
function tunic(ctx, coat, triangles) {
	const sew = tailor(ctx, coat);
	const { c, HEM, front, behind, ahead, aft, cord, panel, sleeve, cap } = sew;
	const old = ['Textile', 'Leather', 'Bronze'].map((kind) => ctx.group.getObjectByName('Tunic_' + kind));
	const [wool, trim, metal] = [1, 7.3, 1].map((tiles, i) => sew.part(old[i].name, old[i].material, tiles));
	for (const part of old) part.removeFromParent();
	const [jerkin, gusset, skirt, hide, tan] = [0x31434d, 0x1b2833, 0x263745, 0x60372a, 0x8a5a3c];
	// The seam at the waist, and the ones that shape the side.
	const WAIST = c.skirt[0] - 0.02;
	const dart = (wide) => (y) => wide * mix(0.5, 0.62, smooth((y - WAIST) / (c.pit - WAIST)));
	for (const [shape, wide, place, sidewise] of [[ahead, c.front, front, true], [aft, c.back, (side) => (x, y) => behind(side * x, y), false]]) {
		const seam = dart(wide),
			at = reaches(shape.side, WAIST),
			high = reaches(shape.hole, -0.13),
			armpit = (c.pit - WAIST) / (-0.13 - WAIST);
		const inner = () => 0;
		for (const side of sides) {
			const flip = side < 0 === sidewise;
			const laidOn = (pattern) => (u, v) => place(side)(...pattern(u, v));
			const ends = { flip };
			panel(wool, laidOn(cut(level(0, seam(WAIST), WAIST), level(0, seam(-0.13), -0.13), line(inner, WAIST, -0.13), line(seam, WAIST, -0.13))), 24, 20, { ...ends, right: 'butt', bottom: 'under', color: jerkin });
			panel(wool, laidOn(cut(level(0, shape.hole(high)[0], -0.13), [part(shape.neck, 1, 0), shape.shoulder], line(inner, -0.13, shape.neck(1)[1]), part(shape.hole, high, 1))), 24, 10, { ...ends, right: 'lap', top: 'under', color: jerkin });
			panel(wool, laidOn(cut(level(seam(WAIST), shape.side(at)[0], WAIST), level(seam(-0.13), shape.hole(high)[0], -0.13), line(seam, WAIST, -0.13), [part(shape.side, at, 1), part(shape.hole, 0, high)])), 8, 24, { ...ends, left: 'butt', right: 'lap', bottom: 'under', top: 'butt', color: gusset, ...(!sidewise && { sewn: (v) => smooth((v - armpit) / 0.03 + 0.7) }) });
			panel(wool, laidOn(cut(level(0, shape.side(0)[0], HEM), level(0, shape.side(at)[0], WAIST), line(inner, HEM, WAIST), part(shape.side, 0, at))), 18, 16, { ...ends, left: sidewise ? 'fold' : 'none', right: sidewise ? 'lap' : 'under', bottom: 'fold', top: 'lap', color: skirt });
			cord(trim, (t) => place(side)(seam(mix(WAIST, -0.13, t)), mix(WAIST, -0.13, t)), 0.0028, 12, { color: hide, lift: 0.0024, round: 3 });
			cord(trim, (t) => place(side)(mix(0, shape.side(0)[0], t), HEM + 0.003), 0.003, 12, { color: tan, lift: 0.0012, round: 3 });
		}
		// Leather down the middle.
		const strap = (u, v) => place(u < 0.5 ? -1 : 1)(abs(u - 0.5) * 0.05, mix(sidewise ? c.slit : WAIST - 0.01, shape.neck(1)[1] - 0.004, v));
		panel(trim, strap, 4, 14, { left: 'fold', right: 'fold', bottom: 'fold', top: 'none', lift: 0.0045, color: hide, flip: !sidewise });
	}
	const stud = (spot) => sew.turned(metal, spot, [[0.005, 0], [0.0034, 0.0024], [0, 0.0032]], { lift: 0.0048, color: gold, n: 6 });
	for (let j = 0; j < 7; j++) stud(front(1)(0, mix(-c.drop - 0.03, WAIST + 0.03, j / 6)));
	panel(trim, upright(sew, { lap: 0.009 }), 30, 3, { bottom: 'butt', top: 'fold', lift: 0.002, color: hide });
	for (const side of sides) {
		const arm = (u, y) => sleeve(side)(2 * u - 0.72, y);
		const flip = side < 0;
		panel(wool, (u, v) => arm(u, mix(cap(2 * u - 0.72), -c.sleeve, v)), 24, 16, { left: 'under', right: 'lap', bottom: 'butt', top: 'fold', flip, color: jerkin });
		for (const y of [0.008, 0.045]) {
			panel(trim, (u, v) => arm(u, -c.sleeve + y + 0.022 * (1 - v)), 14, 1, { bottom: 'fold', top: 'fold', lift: 0.003, color: hide, flip });
			for (const u of [0.24, 0.42, 0.6]) stud(arm(u, -c.sleeve + y + 0.011));
		}
	}
	// A compass rose on the wearer's right.
	for (let i = 0; i < 4; i++) {
		const a = (i * Math.PI) / 4,
			long = i % 2 ? 0.017 : i ? 0.024 : 0.034;
		cord(metal, (t) => front(-1)(0.11 + (2 * t - 1) * long * sin(a), HEM + 0.075 + (2 * t - 1) * long * cos(a)), 0.002, 4, { color: 0xbd915a, lift: 0.0022, round: 3 });
	}
	sew.finish(triangles);
}

// How each is made, and of how many triangles.
export const patterns = {
	1: { fabric: WOOL, sew: tunic, triangles: { Tunic_Textile: 3010, Tunic_Leather: 1390 } },
	2: { fabric: LEATHER, sew: biker, triangles: { coat_2_Shell_Leather: 6400, coat_2_Leather: 3700 } },
	3: { fabric: MELTON, sew: varsity, triangles: { coat_3_Shell_Textile: 3700, coat_3_Leather: 2600, coat_3_Textile: 3400 } },
	4: { fabric: DENIM, sew: trucker, triangles: { coat_4_Shell_Textile: 20590 } },
	5: { fabric: FLEECE, sew: hoodie, triangles: { coat_5_Shell_Textile: 7500, coat_5_Textile: 1600 } },
	6: { fabric: LEATHER, sew: vest, triangles: { coat_6_Shell_Leather: 3700, coat_6_Leather: 3100 } }
};
// All of a person's jackets, over what they wear (lining.mjs).
export function jackets(ctx, name, { figure, garments, shirt, sleeves }) {
	for (const [id, { fabric, sew, triangles }] of Object.entries(patterns)) {
		const c = cuts[name][id];
		sew(ctx, hang(figure, c, { garments, layers: c.skirt ? [] : c.sleeve ? [shirt] : [shirt, sleeves], step: 0.0085, fabric }), triangles);
	}
}
