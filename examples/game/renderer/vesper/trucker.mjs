// The denim trucker jacket, sewn on the cloth that coat.mjs hangs. Fine folds belong to the shader
// and the photograph: from `seam`, the distance to the nearest seam, cloth.wgsl draws the
// topstitching and the wear.
import { tailor, bare, line, level, cut, part, mirrored, reaches } from '/sewing.mjs';
import { clamp, smooth, mix, sides } from '/patterns.mjs';

const { abs } = Math;
// An aged shank button: a domed rim around a sunken middle.
const SHANK = [[0.0088, -0.008], [0.0088, -0.0034], [0.0074, -0.0019], [0.0058, -0.0028], [0, -0.0026]];

export function trucker(ctx, coat, triangles) {
	const { c, HEM, BAND, front, behind, ahead, aft, belt, round, ends, sleeve, cap, ...sew } = tailor(ctx, coat);
	const [YOKE, REAR] = c.yoke;
	const denim = sew.part('coat_4_Shell_Textile', 'Tunic_Textile', 37.5);
	const panel = (...how) => sew.panel(denim, ...how);
	const metal = sew.part('coat_4_Steel', bare(ctx, 'Harness_Steel'));
	const button = (place, lift) => sew.turned(metal, place, SHANK, { lift, color: 0x8d8a84 });

	// The front: a placket down the edge, then three panels that narrow to the waistband.
	const edge = () => -c.lap,
		placket = () => 0.043 - c.lap;
	const share = (y, t) => mix(placket(), 0.88 * c.front, t);
	const inner = (y) => share(y, 0.16);
	const outer = (y) => share(y, mix(0.48, 0.7, smooth((y - BAND) / (YOKE - BAND))));
	const rear = (y) => c.back * mix(0.5, 0.56, smooth((y - BAND) / (REAR - BAND)));
	const [low, high] = [reaches(ahead.hole, YOKE), reaches(aft.hole, REAR)];
	const foot = reaches(ahead.side, BAND),
		sole = reaches(aft.side, BAND);
	// Where the neckline crosses the seam of the placket.
	let throat = 0;
	for (let step = 0.5; step > 1e-5; step /= 2) if (ahead.neck(throat + step)[0] > placket()) throat += step;
	// The yoke runs on beneath the placket.
	const tucked = () => placket() - 0.008;
	let inside = throat;
	while (inside < 1 && ahead.neck(inside)[0] > tucked()) inside += 0.002;

	for (const side of sides) {
		const flip = side < 0;
		const place = front(side);
		const sewnOn = (pattern) => (u, v) => place(...pattern(u, v));
		const four = (l, r, y0, y1) => cut(level(l(y0), r(y0), y0), level(l(y1), r(y1), y1), line(l, y0, y1), line(r, y0, y1));
		panel(sewnOn(four(placket, inner, BAND, YOKE)), 5, 34, { left: 'under', right: 'lap', bottom: 'under', top: 'under', flip });
		panel(sewnOn(four(inner, outer, BAND, YOKE)), 6, 34, { left: 'under', right: 'lap', bottom: 'under', top: 'under', flip });
		panel(
			sewnOn(cut(level(outer(BAND), ahead.side(foot)[0], BAND), level(outer(YOKE), ahead.hole(low)[0], YOKE), line(outer, BAND, YOKE), [part(ahead.side, foot, 1), part(ahead.hole, 0, low)])),
			15,
			44,
			{ left: 'under', right: 'lap', bottom: 'under', top: 'under', flip }
		);
		// Back panel beside the shoulder blade. Below the armpit the front
		// laps over it, above it laps over the sleeve.
		const armpit = (aft.side(1)[1] - BAND) / (REAR - BAND);
		panel(
			((pattern) => (u, v) => behind(side * pattern(u, v)[0], pattern(u, v)[1]))(
				cut(level(rear(BAND), aft.side(sole)[0], BAND), level(rear(REAR), aft.hole(high)[0], REAR), line(rear, BAND, REAR), [part(aft.side, sole, 1), part(aft.hole, 0, high)])
			),
			16,
			44,
			{ left: 'under', right: 'lap', bottom: 'under', top: 'under', flip: !flip, sewn: (v) => smooth((v - armpit + 0.02) / 0.03) }
		);
		// Front yoke, over the panels and the sleeve.
		panel(
			sewnOn(
				cut(level(tucked(), ahead.hole(low)[0], YOKE), [part(ahead.neck, inside, 0), ahead.shoulder], line(tucked, YOKE, ahead.neck(inside)[1]), part(ahead.hole, low, 1))
			),
			20,
			16,
			{ right: 'lap', bottom: 'lap', top: 'under', flip }
		);
		// The placket: a band of two layers from the waistband to the collar,
		// higher than the hem of the yoke that ends beneath it.
		panel(
			sewnOn(cut(level(edge(), placket(), BAND), part(ahead.neck, 1, throat), line(edge, BAND, ahead.neck(1)[1]), line(placket, BAND, ahead.neck(throat)[1]))),
			3,
			44,
			{ left: 'free', right: 'edge', bottom: 'under', top: 'under', lift: 0.0027, flip }
		);
		// The pocket bag shows as a pointed line of stitches below its flap. The seam beside it holds it too.
		panel(
			sewnOn((u, v) => {
				const y = mix(YOKE - 0.118 - 0.02 * (1 - abs(2 * u - 1)), YOKE - 0.016, v);
				return [mix(inner(y), outer(y), u), y];
			}),
			6,
			5,
			{ right: 'lap', bottom: 'lap', lift: 0.0021, flip }
		);
		const flap = (u, v) => {
			const reach = 0.035 + 0.02 * clamp(1 - abs(2 * u - 1)) ** 1.35;
			const y = YOKE - 0.008 - (1 - v) * reach;
			// It stays clear of the armhole, which the sleeve pulls at.
			return [share(y, mix(0.05, 0.74, u)), y];
		};
		panel(sewnOn(flap), 10, 5, { left: 'free', right: 'free', bottom: 'free', top: 'edge', lift: 0.0046, flip });
		// A welt for the hand, pitched toward it.
		const welt = (u, v) => [mix(c.zip[0], c.zip[2], v) + mix(-0.008, 0.008, u), BAND + mix(c.zip[1], c.zip[3], v)];
		panel(sewnOn(welt), 2, 8, { left: 'free', right: 'free', bottom: 'free', top: 'free', lift: 0.0038, flip });
		button(place(...flap(0.5, 0.36)), 0.0126);
	}
	// The back, in one piece between its two seams, below one wide yoke.
	const onto = (pattern) => (u, v) => behind(...pattern(u, v));
	panel(onto(cut(level(rear(BAND), -rear(BAND), BAND), level(rear(REAR), -rear(REAR), REAR), line(rear, BAND, REAR), mirrored(line(rear, BAND, REAR)))), 16, 34, { left: 'lap', right: 'lap', bottom: 'under', top: 'under' });
	const nape = aft.hole(high)[0];
	panel(
		onto(cut(level(nape, -nape, REAR), [(t) => aft.shoulder(1 - t), aft.neck, mirrored(aft.shoulder)], part(aft.hole, high, 1), mirrored(part(aft.hole, high, 1)))),
		44,
		14,
		{ left: 'lap', right: 'lap', bottom: 'lap', top: 'lap' }
	);
	panel((u, v) => belt(round * u, mix(HEM, BAND + 0.004, v)), 72, 3, { left: 'free', right: 'free', bottom: 'free', top: 'edge', lift: 0.0034 });

	for (const side of sides) {
		const flip = side < 0;
		const around = (x, y) => belt(side > 0 ? ends + x : round - ends - x, y);
		// Tabs that take in the waistband at each side.
		const tab = (u, v) => {
			const point = 0.006 * clamp((u - 0.82) / 0.18);
			return around(mix(-0.01, 0.06, u), mix(HEM + 0.013 + point, BAND - 0.013 - point, v));
		};
		panel(tab, 8, 2, { left: 'free', right: 'free', bottom: 'free', top: 'free', lift: 0.0074, flip });
		button(around(0.052, (HEM + BAND) / 2), 0.0145);

		const arm = sleeve(side),
			start = -0.72,
			{ gathered } = coat.arm;
		panel((u, v) => arm(start + 2 * u, mix(cap(start + 2 * u), gathered, v)), 36, 74, { left: 'under', right: 'lap', bottom: 'butt', top: 'under', flip });
		// The cuff closes over itself behind the wrist, below a short placket.
		panel((u, v) => arm(start - 0.13 + 2.13 * u, mix(gathered + 0.004, -c.sleeve, v)), 26, 4, { left: 'free', right: 'free', bottom: 'edge', top: 'free', lift: 0.0034, flip });
		panel((u, v) => arm(start + mix(-0.05, 0.04, u), mix(gathered + 0.075, gathered, v)), 2, 5, { left: 'free', right: 'free', bottom: 'free', top: 'under', lift: 0.004, flip });
		button(arm(start - 0.06, gathered - c.deep / 2), 0.0125);
	}

	// The collar is one piece of cloth from the seam at the neck to its points.
	// Its front edge runs out to the side, so an open collar spreads its points on the chest, and
	// from there a nearly straight edge goes up to the shoulder and round the back. It stands high
	// behind the neck and folds down flat in front.
	const slope = c.tip[1] / (c.tip[0] - c.neck);
	const corner = [c.neck + c.collar[0], slope * c.collar[0]];
	const collar = sew.leaf(
		({ q, t, s, out }) => {
			const bow = -0.024 * t * (1 - t);
			if (q < coat.turn) return [mix(c.point[0], corner[0], t) + bow, mix(c.point[1], corner[1], t) - bow];
			const [x, y] = out(mix(c.collar[0], c.collar[1], smooth(s * 1.5)));
			return [x, y + corner[1] * (1 - smooth(s / 0.35))];
		},
		(q) => 0.034 - 0.023 * (1 - q) ** 3
	);
	panel(collar, 60, 14, { left: 'edge', right: 'edge', bottom: 'under', top: 'edge', flip: true });

	// Shank buttons on the wearer's right, buttonholes on the left.
	for (let j = 0; j < 6; j++) {
		const y = mix((HEM + BAND) / 2, -c.drop - 0.02, j / 5),
			x = 0.0225 - c.lap;
		button(front(-1)(x, y), 0.0085);
		panel((u, v) => front(1)(x + mix(-0.0085, 0.0085, u), y + mix(-0.002, 0.002, v)), 2, 1, { lift: 0.0046, stitched: true });
	}
	sew.finish(triangles);
}
