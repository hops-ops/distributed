// Each last follows the individual heel-to-toe axis. The closed foot
// pivots at the ankle. Tall uppers transition to the calf above that.
import { last } from '/src/denim.js';
import { V, tau, sides, prefix, smooth, mix, power, ink, ivory, gold, steel } from '/patterns.mjs';
const { sin, cos, PI } = Math;

export function footwear(k) {
	for (let id = 3; id <= 7; id++) for (const side of sides) shoe(k, id, side);
}

function shoe(k, id, side) {
	const { joints, grid, section, ring, seam, strip, stud, skin, plate, brass, cloth } = k;
	const name = 'feet_' + id;
	const foot = prefix(side) + 'foot',
		shin = prefix(side) + 'knee';
	const heel = joints[foot],
		toe = joints[prefix(side) + 'toe_base'];
	const forward = toe.clone().sub(heel).setY(0);
	const size = forward.length() / 0.134;
	forward.normalize();
	const right = V(forward.z, 0, -forward.x);
	const high = id === 3,
		skate = id === 4,
		work = id === 5,
		moto = id === 6,
		hike = id === 7;
	const boot = work || moto || hike;
	const wax = 0xb6763d,
		black = 0x222329,
		rust = 0xaa433a;
	const vamp = high ? ivory : skate ? 0x2e2c30 : work ? wax : moto ? 0x24232b : 0x56594f;
	const tongue = high ? rust : work ? 0x986134 : 0x323135;
	const toeCap = high ? rust : skate ? black : work ? 0xca8a4d : moto ? 0x33333b : 0x2d3031;
	const mid = high ? ivory : skate ? 0xb77d4d : work ? 0x68422b : moto ? 0x363339 : 0xd1b993;
	const outsole = high ? 0x6e2829 : skate ? 0x805335 : 0x1d1d22;
	const lace = work ? 0xf4c55c : hike ? 0xf18a46 : ivory;
	const length = high ? 0.176 : work ? 0.224 : hike ? 0.173 : moto ? 0.381 : 0.119;
	const width = boot ? 1.105 : skate ? 1.075 : 1.035;
	const rise = work ? 0.008 : moto ? 0.006 : hike ? 0.008 : 0;
	const bind = (p) => [foot, shin, smooth((p.y - heel.y - 0.022) / 0.105)];
	section(name, foot);
	const at = (a, t, pad = 0, y = 0) => {
		const i = Math.min(18, Math.floor(t));
		const [h, w, d, z] = last[i].map((n, j) => mix(n, last[i + 1][j], t - i));
		const along = power(cos(a), boot ? 0.57 : 0.68);
		const x = (w * width * (1 + 0.131 * along) + pad) * power(sin(a), skate ? 0.76 : 0.8) * size;
		const f = (z + (d + pad + (boot ? 0.004 : 0)) * along) * size;
		const lift = (boot ? 0.006 : 0.008) * Math.max(0, along) ** 12 + 0.002 * Math.max(0, -along) ** 11;
		const top = skate ? -0.012 * smooth((t - 10) / 6) : 0;
		return heel
			.clone()
			.setY(((h + lift + top + y + rise * smooth(t / 4)) * heel.y) / 0.079)
			.addScaledVector(forward, f)
			.addScaledVector(right, x);
	};
	const surface = (color, lo, hi, steps, mat = skin, shade) =>
		grid(mat, color, 26, steps, (u, v) => at(u * tau, mix(lo, hi, v)), true, shade);
	grid(skin, outsole, 26, 1, (u, v) => at(u * tau, 0).lerp(heel.clone().setY(0.001), v * 0.997), true);
	surface(outsole, 0, 2, 2);
	surface(mid, 2, 5, 3);
	surface(boot ? ink : ivory, 5, 6, 1);
	surface(
		vamp,
		6,
		16,
		9,
		hike || skate ? cloth : skin,
		(u, v) => 0.89 + 0.09 * cos(13 * v + 4 * sin(tau * u))
	);
	// Raised welt around the sole and a wraparound heel reinforcement.
	ring(skin, high ? 0x642421 : boot ? 0x322c2c : 0xe3be8f, 0.00165, 30, (a) => at(a, 4, 0.001));
	const cap = (u, v) => at((u - 0.5) * (1.86 - 0.27 * v), 6 + v * (3.35 + 0.86 * sin(PI * u)), 0.0026);
	grid(skin, toeCap, 13, 4, cap);
	seam(skin, work ? 0xf1c279 : boot ? 0x59565a : ivory, 0.0017, 15, (t) => cap(t, 0.96));
	const counter = (u, v) => at(PI + (u - 0.5) * (1.93 - 0.43 * v), 6 + v * 8.7, 0.002);
	grid(skin, toeCap, 11, 4, counter);
	seam(skin, ink, 0.00185, 12, (t) => counter(t, 1));
	if (boot) {
		// Separated rectangular lugs at the waist, heel and forefoot.
		for (let n = 0; n < 20; n++) {
			const tread = (u, v) => at((tau * (n + 0.7 * u)) / 20, 0.35 + 1.95 * v, 0.003, 0.0006);
			grid(skin, 0x28272c, 2, 1, tread);
		}
	}
	for (const flank of sides) {
		const panel = (u, v) => at(flank * (0.67 + 0.94 * u + 0.46 * v), 6.5 + v * (4 + 3 * u), 0.0031);
		if (high || skate) {
			// Contrast inlays, cut from the sidewall.
			grid(skin, high ? rust : 0x16171b, 7, 3, panel);
			const stripe = (u, v) =>
				at(flank * (0.9 + 1.42 * u), 7.5 + 3.9 * u + v * 1.73 + 0.76 * sin(tau * u), 0.0056);
			grid(skin, ivory, 11, 2, stripe);
			if (high) seam(skin, black, 0.0018, 11, (t) => stripe(t, 0));
		} else if (hike || work) {
			grid(skin, hike ? 0x7d6246 : 0xc98948, 8, 4, panel);
			seam(skin, hike ? 0xe19f66 : 0xe3b466, 0.002, 8, (t) => panel(t, 0.98));
			if (hike)
				for (let n = 0; n < 3; n++)
					grid(skin, n === 1 ? 0xc57240 : 0x363b42, 2, 5, (u, v) =>
						at(flank * (0.86 + n * 0.37 + 0.16 * u + 0.33 * v), 6.4 + v * 6.56, 0.006)
					);
		}
	}
	section(name, bind);
	// Continue the last to the lacing, then the actual leg profile.
	// Boots can bend at the ankle without opening the top of the foot.
	const shaft = (a, v, r = 0) => {
		const bottom = at(a, 15.94);
		const height = (length * heel.y) / 0.079;
		const y = mix(bottom.y, height, v);
		const t = (y - heel.y) / (joints[shin].y - heel.y);
		const anchor = heel.clone().lerp(joints[shin], t);
		const flare = moto ? 0.023 * smooth(v * 1.35) : 0.001;
		const w = (work ? 0.051 : high ? 0.045 : hike ? 0.047 : 0.049) + flare;
		const z = (moto ? 0.061 : 0.055) + flare + 0.003 * sin(4 * a + 8 * v) + 0.002 * cos(27 * v);
		const pt = anchor.addScaledVector(right, w * size * sin(a)).addScaledVector(forward, z * size * cos(a));
		return bottom
			.lerp(pt, smooth(v * 2.8))
			.setY(y)
			.addScaledVector(forward, r * cos(a))
			.addScaledVector(right, r * sin(a));
	};
	if (!skate) {
		const segments = moto ? 15 : 5;
		strip(skin, vamp, 25, segments, shaft);
		strip(skin, high ? rust : black, 24, 3, (a, t) =>
			shaft(a, 0.79 + 0.212 * t, 0.004 + 0.006 * sin(PI * t))
		);
		ring(skin, boot ? 0x30292a : ivory, 0.0054, 24, (a) => shaft(a, 1, 0.004));
		const loop = (u, t) => shaft(PI + (u - 0.5) * 0.36, 0.47 + 0.69 * t, 0.004 + 0.013 * sin(PI * t));
		grid(skin, hike ? 0xc37745 : high ? rust : 0x453a32, 3, 5, loop);
	}
	const collar = (a, u) => {
		const p = skate ? at(a, 16) : shaft(a, 1);
		const q = p.clone().lerp(heel.clone().lerp(joints[shin], 0.2), 0.46);
		return p.lerp(q.setY(p.y - 0.018), u);
	};
	strip(skin, 0x212225, 24, 2, collar);
	if (!moto) {
		const laceAt = (a, u, pad = 0) => {
			const t = skate ? 5.82 * u : (high || hike ? 8.84 : 11.1) * u;
			return t <= 6 ? at(a, 10 + t, pad) : shaft(a, (t - 6) / (work ? 6.04 : 3.52), pad);
		};
		grid(skin, tongue, 7, 9, (u, v) => laceAt(0.94 * (u - 0.5), v, 0.003));
		for (const flank of sides)
			grid(skin, skate ? black : toeCap, 3, 9, (u, v) => laceAt(flank * (0.28 + 0.25 * u), v, 0.005));
		const count = skate ? 5 : high || work ? 8 : 7;
		for (let i = 0; i < count; i++) {
			const v = i / (count - 0.6);
			for (const flank of sides) {
				const eye = laceAt(flank * 0.388, v, 0.007);
				if (work || hike) stud(eye, 0.0044, brass, work ? gold : steel);
				const cross = (t) =>
					laceAt(
						flank * 0.388 * (1 - 2 * t),
						v + 0.076 * t,
						0.009 + 0.002 * sin(t * PI) + (flank + 1) * 0.0008
					);
				seam(skin, lace, boot ? 0.0026 : 0.003, 5, cross);
			}
		}
	} else {
		const shinGuard = (u, v) => shaft((u - 0.5) * (1.87 - 0.25 * v), 0.24 + 0.71 * v, 0.006);
		grid(skin, 0x303037, 10, 9, shinGuard);
		for (const t of [0.11, 0.28, 0.71, 0.88]) {
			const belt = (a, v) => shaft(a, t + 0.072 * v, 0.009);
			strip(skin, ink, 22, 2, belt);
			const buckle = (u, v) => shaft(side * (0.73 + 0.5 * u), t + 0.008 + 0.064 * v, 0.014);
			grid(plate, steel, 5, 2, buckle);
			stud(buckle(0.5, 0.5), 0.005, plate, ink);
		}
		for (let j = 0; j < 5; j++) seam(skin, 0x555154, 0.003, 9, (t) => shinGuard(t, 0.23 + 0.089 * j));
		// Raised instep guard and sidelong ankle zipper.
		grid(skin, 0x39393e, 10, 6, (u, v) => at((u - 0.5) * 1.61, 9.55 + 6.44 * v, 0.005));
		seam(plate, steel, 0.0014, 12, (t) => shaft(side * 1.63, 0.29 + 0.62 * t, 0.012));
	}
}
