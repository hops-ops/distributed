// Interchangeable everyday layers. Cut these panels on the two actual
// rest bodies. Each named section becomes one draw per surface finish.
import * as T from 'three';
import { V, tau, smooth, bell, mix, sides, ink, ivory, steel, gold, neutral } from '/patterns.mjs';
import { skinUnder } from '/lining.mjs';
const { sin, cos, abs, min, max, hypot, PI } = Math;

export function streetwear(k) {
	linings(k);
	trousers(k);
	tops(k);
}

// The shirt in the opening of a jacket. It sinks into the waistband of whatever is
// worn below. lining.mjs presses the rest of it to the body, for the jacket to hang on.
function linings(k) {
	const { ctx, chest, grid, seam, cloth, figure, Y } = k;
	chest('Liner_Top');
	const body = figure();
	// The shorts follow the skin into the hollow of the belly, which the shirt
	// inside them spans. Let their waist span it as well.
	const waist = ctx.group.getObjectByName('Training_shorts').geometry.attributes.position;
	for (let i = 0; i < waist.count; i++) {
		const [x, y, z] = [waist.getX(i), waist.getY(i), waist.getZ(i)];
		if (z < 0 || y < Y(0.92) || y > Y(1.05)) continue;
		// The height on the pattern that lies at y on this body.
		let h = 0.92;
		for (let step = 0.065; step > 1e-5; step /= 2) if (Y(h + step) < y) h += step;
		const r = hypot(x, z),
			spanned = body(Math.atan2(x, z), h) + 0.009,
			out = mix(r, max(r, spanned), smooth((h - 0.92) / 0.025));
		waist.setXYZ(i, (x * out) / r, y, (z * out) / r);
	}
	const lying = (a, h, r) => {
		const pull = 0.0016 * sin(9 * a + 60 * h) * bell((h - 1.02) / 0.09) + 0.0012 * sin(38 * h - 5 * a);
		r += body(a, h) + mix(-0.006, 0.0045, smooth((h - 0.947) / 0.015)) + pull;
		return V(r * sin(a), Y(h), r * cos(a));
	};
	// The neck: deepest in front, and up over the shoulders to the nape.
	const neck = (a) => 1.382 + 0.062 * smooth(abs(a) / 1.1) + 0.028 * smooth((abs(a) - 0.9) / 1.6);
	grid(cloth, ivory, 28, 24, (u, v) => lying((u - 0.5) * 2.2, mix(0.929, neck((u - 0.5) * 2.2), v), 0));
	grid(cloth, ivory, 22, 3, (u, v) => {
		const a = mix(1.1, tau - 1.1, u),
			top = neck(min(a, tau - a));
		// Behind it, a strip of three centimetres, however flat the shoulder is.
		let low = top;
		while (low > top - 0.045 && body(a, low) < body(a, top) + 0.03) low -= 0.001;
		return lying(a, mix(low, top, v), 0);
	});
	seam(cloth, ivory, 0.0035, 36, (t) => lying((t - 0.5) * tau, neck((t - 0.5) * tau), 0.001));
	// A cropped vest can expose the hem in back, especially on a narrow
	// torso. Join the back and sides to the same yoke and lining.
	grid(cloth, ivory, 24, 4, (u, v) => {
		return lying(mix(1.08, tau - 1.08, u), 0.929 + 0.155 * v, 0);
	});
}

// The same continuous trouser block is cut at two hem heights. The upper
// leg curves meet at the rise. Leave an overlap inside a tall boot and
// share its measurements with the pockets, quilted knees and ankle zips.
function trousers(k) {
	const { grid, section, measure, legBind, seam, stud, cloth, skin, plate, brass, thigh } = k;
	for (const side of sides) {
		const leg = thigh(side);
		const cut = (u, h, pad = 0, tucked = false) => {
			const [lo, hi, cz, rz, y] = measure(h);
			const a = tau * u;
			const t = smooth((h - 0.714) / 0.105);
			const x = mix(lo + (hi - lo) * (0.5 - 0.5 * cos(a)), hi * sin(PI * u), t);
			const q = mix(sin(a), Math.sign(cos(PI * u)) * abs(cos(PI * u)) ** 0.85, t);
			const angle = h + 0.021 * cos(a) * side + 0.014 * sin(2 * a + h * 17);
			const fold =
				0.004 * bell((h - 0.16) / 0.07) * sin(140 * angle) +
				0.0054 * bell((h - 0.46) / 0.081) * sin(108 * angle + sin(2 * a + h * 44)) +
				0.003 * bell((h - 0.71) / 0.062) * sin(114 * angle + sin(a * 2.5)) +
				0.0024 * sin(6 * a + 14 * h + side);
			const taper = tucked ? 0.019 * smooth((0.445 - h) / 0.05) : 0;
			// Ease the raised waistband inside the thinner thermal and tank.
			const tuck = 0.005 * smooth((h - 0.897) / 0.054);
			const excess = (0.005 + fold + pad - taper - tuck) * smooth(x / 0.012);
			return V(
				side * (x + excess * mix(-cos(a), sin(PI * u), t)),
				y,
				cz + (rz + excess) * q * (1 + 0.215 * bell((h - 0.767) / 0.041) * sin(a) ** 2)
			);
		};
		for (const tall of [false, true]) {
			const hem = tall ? 0.349 : 0.109;
			section(tall ? 'Trousers_tucked' : 'Trousers', legBind);
			const at = (u, h, p) => cut(side > 0 ? 1 - u : u, h, p, tall);
			grid(
				skin,
				neutral,
				23,
				38,
				(u, v) => at(u, mix(hem, 0.982, v)),
				false,
				(u, v) => 0.86 + 0.085 * sin(9 * tau * u + v * 6) + 0.065 * sin(v * 29)
			);
			grid(skin, neutral, 23, 2, (u, v) => at(u, 0.944 + v * 0.038, 0.003));
			const back = (u, v) =>
				at((side > 0 ? 0.139 : 0.681) + 0.18 * u, 0.804 + 0.109 * v + 0.013 * abs(u - 0.5), 0.0052);
			grid(skin, neutral, 6, 5, back);
			seam(skin, neutral, 0.002, 8, (u) => back(u, 1));
		}
		section('legs_3', legBind);
		const knee = (u, v) =>
			leg((u - 0.5) * 2.16, 0.405 + 0.119 * v + 0.013 * cos(2 * PI * u), 0.012 + 0.005 * sin(v * PI));
		grid(skin, 0x222128, 10, 7, knee);
		for (let j = 0; j < 6; j++) seam(skin, 0x403c40, 0.0031, 10, (u) => knee(u, 0.14 + j * 0.132));
		const zip = (t) => cut(0.326 + t * 0.067, 0.789 + 0.073 * t, 0.011);
		seam(skin, ink, 0.005, 6, zip);
		seam(plate, steel, 0.0023, 6, (t) => zip(t).add(V(0.003 * side, 0, 0.004)));
		stud(zip(0.03), [0.004, 0.013, 0.005], plate, steel);
		section('legs_3_Hem', legBind);
		seam(plate, steel, 0.002, 10, (t) => leg(1.23, 0.124 + 0.148 * t, 0.009));
		// Gusseted cargo pocket with folded flap, pleat and brass fastener.
		section('legs_4_Bottom', legBind);
		const pocket = (u, v, r = 0) =>
			leg(
				0.64 + 1.62 * u,
				0.557 + 0.165 * v,
				0.012 +
					0.024 * Math.min(1, 13 * u, 13 * (1 - u), 11 * v, 11 * (1 - v)) +
					0.004 * cos(PI * u * 6) +
					r
			);
		grid(cloth, neutral, 10, 9, pocket);
		const lid = (u, v) =>
			pocket(0.03 + 0.94 * u, 0.61 + 0.355 * v + 0.036 * abs(u - 0.5), 0.003 + 0.01 * (1 - v));
		grid(cloth, neutral, 10, 4, lid);
		section('legs_4', legBind);
		seam(cloth, 0x33362a, 0.0026, 12, (u) => lid(u, 0));
		for (const u of [0.26, 0.74]) stud(lid(u, 0.32, 0.012), 0.006, brass, gold);
		const tab = (t) => cut(0.428, 0.53 + 0.195 * t, 0.012);
		seam(skin, 0x403832, 0.008, 8, tab);
		// Twin tape tracks and a compression cuff for track bottoms.
		for (const [lo, hi, suffix] of [
			[0.411, 0.915, ''],
			[0.116, 0.411, '_Hem']
		]) {
			section('legs_5' + suffix, legBind);
			for (const j of [0, 1]) {
				const line = (u, v) => cut(0.466 + 0.037 * j + 0.02 * u, mix(lo, hi, v), 0.009);
				grid(cloth, ivory, 2, Math.ceil(45 * (hi - lo)), line);
			}
		}
		grid(cloth, 0x242732, 21, 3, (u, v) => leg(tau * u, 0.109 + 0.052 * v, 0.011), true);
		// Surf shorts have their own contrast piping and diagonal side panels.
		section('legs_6', legBind);
		const field = (u, v, r = 0) =>
			leg(0.625 + 1.51 * u, 0.556 + v * 0.182 + 0.029 * sin(2.66 * u), 0.019 + r);
		grid(cloth, 0x277e88, 9, 6, field);
		for (const [j, color] of [0xe6c487, 0xe17854, ivory].entries())
			grid(cloth, color, 9, 1, (u, v) => field(u, 0.15 + j * 0.134 + 0.102 * v + 0.107 * u, 0.004));
		seam(cloth, ivory, 0.0032, 10, (u) => field(u, 0.03, 0.004));
	}
}

// Print in rest space by intersecting the actual front of the jersey.
// The shape follows its cloth, including the two different chest profiles.
function tops(k) {
	const { grid, strip, chest, seam, stud, cloth, plate, ring, trunk } = k;
	const neck = k.joints.neck;
	const at = (a, v, r = 0) => {
		const r0 = 0.086 - 0.014 * v + r;
		return neck.clone().add(V(r0 * sin(a), 0.009 + 0.068 * v - 0.038 * cos(a), 0.019 + r0 * cos(a)));
	};
	// Under a jacket a collar lies on the neck, or it would come through the jacket's own: `a` from
	// the front, `y` over the joint of the neck and `r` off the skin. lining.mjs lays it over the shirt.
	const below = skinUnder(k.ctx);
	const round = (a, y, r) => {
		const out = (t) => neck.clone().add(V(t * sin(a), y, 0.019 + t * cos(a)));
		let t = 0.03;
		for (let step = 0.016; step > 1e-4; step /= 2) while (t < 0.13 && below(out(t + step)).off < r) t += step;
		return out(t);
	};
	const lying = (p, r) => {
		for (const rise of [0, 0, r]) {
			const { way, off } = below(p);
			p.addScaledVector(way, rise - off);
		}
		return p;
	};
	const level = (a, v) => {
		const turn = min(abs(a), tau - abs(a)),
			up = smooth(turn / 1.6);
		return mix(0.069 * up - 0.029, 0.039 + 0.038 * up + 0.02 * smooth((turn - 1.5) / 1.2), v);
	};
	for (const light of [true, false]) {
		const kind = light ? '_Light' : '';
		chest('shirt_3_Top' + kind);
		const band = (a, v) => (light ? at(a, v) : round(a, level(a, v), 0.0035));
		strip(cloth, ivory, 28, 5, band);
		ring(cloth, ivory, 0.0037, 30, (a) => band(a, 1));
		chest('shirt_4' + kind);
		const stand = (a, v) => (light ? at(a, 0.12 + 0.74 * v, 0.01) : round(a, level(a, 0.85 * v), 0.0045));
		grid(cloth, 0x2e3542, 32, 4, (u, v) => stand(mix(0.23, tau - 0.23, u), v));
		for (const side of sides) {
			const wing = (u, v) => {
				const a = side * (0.22 + 0.93 * u);
				const fold = light ? at(a, 0.56, 0.018) : stand(a, 1);
				const p = fold.lerp(trunk(side * (0.135 + 0.42 * u), 1.331 + 0.048 * u, 0.016), v * (1 - 0.76 * u));
				return light ? p : lying(p, 0.0057);
			};
			grid(cloth, 0x29333d, 6, 5, wing);
			seam(cloth, 0xbf7042, light ? 0.003 : 0.002, 8, (u) => wing(u, 1));
		}
	}
	const under = new T.MeshBasicMaterial({ side: T.DoubleSide });
	let tee;
	const print = (x, h, r = 0.0018) => {
		const ray = new T.Raycaster(V(x, k.Y(h), 0.43), V(0, 0, -1));
		const q = ray.intersectObject(tee)[0];
		const p = q ? q.point : trunk(x / 0.19, h, 0.018);
		p.z += r;
		return p;
	};
	// The two drapes of the T-shirt (tee.mjs) do not fold alike.
	for (const [shirt, grain] of [
		['Crew neck T-shirt', ''],
		['Crew neck T-shirt fine', '_fine']
	]) {
		tee = new T.Mesh(k.ctx.group.getObjectByName(shirt).geometry, under);
		chest('shirt_4_Front' + grain);
		// Fine enough to lie on the folds.
		grid(cloth, 0x3e4950, 7, 26, (u, v) => print(0.028 * (u - 0.5), 1.225 + 0.103 * v));
		for (let i = 0; i < 3; i++) stud(print(0, 1.246 + 0.032 * i, 0.003), 0.005, plate, ivory);
		// Original sunset and chevron motif. All five colors are vertex
		// attributes. It adds no new texture downloads.
		chest('shirt_5_Front' + grain);
		const sun = [0xad3d32, 0xc04d37, 0xcf6242, 0xdb7841, 0xe89d53, 0xe2b25d, 0xf0c981];
		for (const [i, color] of sun.entries()) {
			grid(cloth, color, 28, 3, (u, v) => {
				const y = -0.024 + (i + v * 0.8) * 0.0118;
				return print((2 * u - 1) * Math.sqrt(Math.max(0, 0.059 ** 2 - y * y)), 1.222 + y);
			});
		}
		for (const side of sides) {
			grid(cloth, 0x243444, 22, 7, (u, v) => print(side * 0.079 * u, 1.153 + 0.068 * u + 0.03 * v, 0.0026));
			grid(cloth, 0x3b8a88, 18, 4, (u, v) => print(side * 0.059 * u, 1.126 + 0.049 * u + 0.013 * v));
		}
	}
	under.dispose();
}
