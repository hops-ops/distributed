// Interchangeable everyday layers. Cut these panels on the two actual
// rest bodies. Each named section becomes one draw per surface finish.
import * as T from 'three';
import { V, tau, smooth, bell, mix, sides, ink, ivory, steel, gold, neutral } from '/patterns.mjs';
const { sin, cos, abs, max, hypot, PI } = Math;

function sleeves(k, name, mat, color, pad, kind) {
	const { grid, section, arm, strip, seam, ring, cloth, skin, plate } = k;
	for (const side of sides) {
		const { at, bind } = arm(side);
		const surface = (a, t, r = 0) =>
			at(a, t, pad + r + 0.008 * (1 - smooth((t + 0.05) / 0.35)) + 0.005 * bell((t - 1) / 0.3));
		section(name, bind);
		// Cap, sleeve and elbow share weights. The shaped cap tucks under
		// the shoulder seam. The thermal only needs a sleeve below its tee.
		const start = kind === 0 ? 0.32 : -0.24;
		const tube = (a, t, r = 0) => {
			const p = surface(a, t, r);
			if (t < -0.1) {
				const q = surface(a + PI, t, r);
				p.lerp(q, 0.492 * (1 - smooth((t + 0.24) / 0.14)));
			}
			return p;
		};
		grid(
			mat,
			color,
			21,
			28,
			(u, v) => tube(-tau * u, mix(start, 1.861, v)),
			true,
			(u, v) => 0.89 + 0.09 * sin(29 * v + 3 * sin(tau * u * 4)) + 0.018 * cos(9 * tau * u)
		);
		const elastic = kind === 3 || kind === 5 || kind === 0;
		const band = (a, v, r) => surface(a, 1.758 + 0.187 * v, 0.005 - 0.011 * smooth(v) + r);
		section(name.replace('_Shell', '').replace('_Top', ''), bind);
		strip(elastic ? cloth : mat, elastic ? 0x28282b : 0x24202a, 21, 3, (a, v) => band(a, v, 0));
		if (kind === 3) {
			for (const v of [0.19, 0.54]) strip(cloth, ivory, 20, 1, (a, u) => band(a, v + 0.13 * u, 0.001));
			for (const t of [0.49, 0.62])
				strip(cloth, 0x8b3231, 20, 1, (a, v) => surface(a, t + 0.073 * v, 0.0028));
		}
		if (kind === 2) {
			seam(mat, 0x443a35, 0.0016, 28, (t) => surface(side * 1.39, 0.16 + t * 1.54, 0.002));
			for (let j = 0; j < 4; j++)
				strip(skin, 0x23242b, 16, 1, (a, v) => surface(a, 0.34 + 0.061 * j + 0.045 * v, 0.0027));
			seam(plate, steel, 0.002, 7, (t) => surface(side * 0.83, 1.52 + t * 0.37, 0.006));
		}
		ring(elastic ? cloth : mat, ink, 0.0025, 18, (a) => band(a, 0.99, 0));
	}
}

// Keep the same small allowance for denim hardware in both layers.
// It clears the fly and rear belt loops without widening the hips.
function waistEase(a, h) {
	return (
		smooth((1.032 - h) / 0.063) * smooth((h - 0.88) / 0.058) * cos(a) ** 6 * (cos(a) > 0 ? 0.005 : 0.008)
	);
}

// Leather, varsity cloth, fleece and sleeveless hide. The denim jacket has
// a pattern of its own in trucker.mjs.
function jacket(k, id) {
	const { grid, chest, seam, ring, piping, trunk, cloth, skin, plate, brass, stud } = k;
	const name = 'coat_' + id;
	const biker = id === 2,
		bomber = id === 3,
		hood = id === 5,
		vest = id === 6;
	const mat = biker || vest ? skin : cloth;
	const trim = bomber ? ivory : 0x483a34;
	const hardware = vest ? brass : plate,
		metal = vest ? gold : steel;
	const low = hood ? 0.859 : vest ? 0.949 : 0.906;
	const gap = (h) => {
		const v = smooth((h - 1.13) / 0.3);
		if (biker) return 0.006 + 0.355 * v;
		if (bomber) return 0.002 + 0.247 * v;
		if (vest) return 0.34 + 0.123 * v;
		return 0;
	};
	const offset = (h) => (biker ? -0.159 + 0.122 * smooth((h - 1.12) / 0.25) : 0);
	const hem = (a) =>
		low + 0.006 * cos(5 * a) + 0.008 * cos(2 * a) + (vest ? 0.036 * abs(sin(a)) : 0.012 * abs(sin(a)));
	const clothAt = (a, h, r = 0) => {
		const fold = sin(17 * a + h * 7) + 0.67 * sin(a * 11 - h * 9);
		const roll = sin(106 * h + 1.96 * sin(3 * a + h * 13)) * 0.0042 * bell((h - 1.02) / 0.14);
		const tuck = bomber || hood ? 0.012 * bell((h - 1.064) / 0.092) : 0;
		const ease = (vest ? 0.014 : hood ? 0.018 : 0.016) + 0.0021 * fold + roll + tuck;
		const p = trunk(a, h, ease + waistEase(a, h) + r);
		// Drop the shoulder into the sleeve armhole without narrowing
		// the chest panel over the player's chosen shirt.
		p.y += 0.023 * smooth((h - 1.38) / 0.07) * sin(a) ** 2;
		return p;
	};
	const opening = (side, h) => offset(h) + side * gap(h);
	const shell = (u, v, r = 0) => {
		const h = mix(hem(tau * u), 1.454, v);
		return clothAt(mix(opening(1, h), tau + opening(-1, h), u), h, r);
	};
	chest(name + '_Shell');
	// Close the top of each shoulder all the way to the neck opening.
	// The outer half meets the sleeve cap as the arm drops from rest.
	const tuck = (u, v) => {
		const a = mix(opening(1, 1.454), tau + opening(-1, 1.454), u);
		const edge = clothAt(a, 1.454);
		const turn = mix(1.38, tau - 1.38, u);
		const n = k.joints.neck
			.clone()
			.add(V(0.088 * sin(turn), 0.035 - 0.032 * cos(turn), 0.011 + 0.088 * cos(turn)));
		edge.lerp(n, v);
		edge.y += 0.017 * sin(PI * v) * (1 - 0.68 * Math.max(0, cos(a)));
		return edge;
	};
	grid(mat, neutral, 44, 5, tuck, hood);
	grid(
		mat,
		neutral,
		48,
		26,
		shell,
		hood,
		(u, v) => 0.865 + 0.046 * sin(u * tau * 14 + v * 7) + 0.061 * sin(5 * u * tau - v) + 0.05 * sin(7 * v)
	);
	// Back yoke and twin seams, visible in third-person play.
	grid(mat, neutral, 20, 5, (u, v) =>
		clothAt(PI + (u - 0.5) * 2.45, 1.318 + 0.108 * v - 0.052 * sin(PI * u), 0.004)
	);
	chest(name);
	for (const v of [0, 0.008])
		seam(mat, trim, 0.0016, 24, (u) =>
			clothAt(PI + (u - 0.5) * 2.45, 1.318 + v - 0.052 * sin(PI * u), 0.006)
		);
	for (const side of sides)
		seam(mat, trim, 0.00145, 23, (t) =>
			clothAt(PI + side * (0.76 + 0.102 * sin(PI * t)), mix(low + 0.025, 1.296, t), 0.003)
		);
	// A distinct waistband, with double tipping on the letter jacket.
	const band = (u, v, r = 0) => shell(u, v * (hood || bomber ? 0.095 : 0.061), 0.004 + r);
	grid(mat, hood ? 0x202626 : bomber ? 0x302a32 : ink, 48, 3, band, hood);
	if (bomber)
		for (const j of [0.24, 0.64]) grid(cloth, ivory, 48, 1, (u, v) => band(u, j + v * 0.106, 0.002));
	if (!hood)
		for (const edge of [0, 1]) {
			seam(mat, trim, 0.002, 46, (u) => band(u, edge, 0.002));
			const path = (t) => shell(edge, t, 0.004);
			seam(mat, ink, 0.006, 28, path);
			seam(hardware, metal, 0.0026, 28, (t) => shell(edge, t, 0.009));
			if (biker || bomber) stud(shell(edge, 0.58, 0.016), [0.004, 0.017, 0.004], plate, steel);
		}
	for (const side of sides) {
		// Folded lapels with a bright snap, or a tipped knit collar.
		if (biker || vest) {
			const collar = (u, v, r = 0) => {
				const h = mix(1.192 + 0.111 * u, 1.446 - 0.034 * u, v);
				const a = opening(side, h) + side * (0.018 + u * (0.48 + 0.077 * v));
				return clothAt(a, h, 0.007 + 0.007 * (1 - u) + 0.007 * v + r);
			};
			grid(skin, 0x343237, 8, 8, collar);
			seam(mat, ink, 0.0034, 8, (u) => collar(u, 0, 0.002));
			seam(mat, ink, 0.0034, 9, (v) => collar(0, v, 0.002));
			const notch = (u, v) => {
				const a = opening(side, 1.406) + side * (0.1 + 0.81 * u);
				return clothAt(a, 1.373 + 0.069 * v - 0.034 * sin(u * PI), 0.036 - 0.023 * v);
			};
			grid(skin, 0x393437, 6, 3, notch);
			seam(skin, ink, 0.0024, 8, (t) => notch(t, 0));
			stud(collar(0.22, 0.23, 0.005), [0.008, 0.008, 0.004], hardware, metal);
		}
		// Slash pockets are pitched toward the hand, with a raised welt.
		if (!hood) {
			const pocket = (u, v) =>
				clothAt(side * (0.5 + 0.56 * u), low + 0.103 + 0.09 * u + 0.019 * v, 0.008 + 0.005 * v);
			grid(mat, ink, 8, 2, pocket);
			seam(biker ? plate : mat, biker ? steel : trim, 0.002, 8, (t) => pocket(t, 1));
			if (biker) stud(pocket(0.91, 1), [0.004, 0.013, 0.005], plate, steel);
		}
		if (vest) {
			const flap = (u, v) =>
				clothAt(
					side * (0.445 + 0.493 * u),
					1.203 + 0.049 * v - 0.018 * sin(u * PI),
					0.009 + 0.006 * (1 - v)
				);
			grid(mat, 0x3c2e2a, 6, 3, flap);
			seam(mat, trim, 0.002, 7, (t) => flap(t, 0));
			stud(flap(0.5, 0.44), 0.006, brass, gold);
		}
	}
	// Build the collar from the neck socket so a hood never rises with
	// the head joint as the player looks around.
	const neck = k.joints.neck;
	const rim = (a, t, h = 0) => {
		const r = (bomber ? 0.088 : hood ? 0.121 : 0.087) + 0.006 * sin(PI * t) + h;
		return neck
			.clone()
			.add(V(r * sin(a), 0.027 + 0.048 * t - (0.012 + 0.025 * t) * cos(a), 0.011 + r * cos(a)));
	};
	const collar = (u, v) => rim(mix(1.36, tau - 1.36, u), v);
	grid(mat, bomber ? 0x2b2730 : ink, 30, 4, collar);
	seam(mat, bomber ? ivory : 0x393036, 0.0038, 32, (t) => collar(t, 0.88));
	if (hood) {
		chest(name + '_Shell');
		const cowl = (u, v) => {
			const a = mix(0.38, tau - 0.38, u);
			const r = 0.136 + 0.049 * sin(PI * v) + 0.013 * sin(a * 4) * v;
			const drop = (0.155 - 0.109 * cos(a)) * (1 - v);
			return neck
				.clone()
				.add(V(r * sin(a), 0.063 - drop - 0.024 * cos(a), -0.034 + r * cos(a) - 0.066 * (1 - v)));
		};
		grid(cloth, neutral, 36, 10, cowl);
		chest(name);
		seam(cloth, 0x313739, 0.008, 34, (u) => cowl(u, 0.92));
		for (const side of sides) {
			const lace = (t) =>
				clothAt(side * (0.147 + 0.04 * sin(5 * t + side)), 1.393 - (0.161 + side * 0.02) * t, 0.026);
			piping(cloth, ivory, 0.004, 12, lace);
			stud(lace(1), [0.004, 0.011, 0.004], plate, steel);
		}
		const pocket = (u, v) =>
			clothAt((u - 0.5) * (1.79 - 0.67 * v), 0.957 + v * 0.146, 0.009 + 0.009 * sin(PI * v));
		chest(name + '_Shell');
		grid(cloth, neutral, 14, 6, pocket);
		chest(name);
		for (const u of [0, 1]) seam(cloth, ink, 0.0038, 9, (t) => pocket(u, t));
	}
	if (bomber) {
		// Cut felt star patch, with a contrasting border.
		const patch = (a, t) => {
			const r = (0.034 + 0.011 * cos(5 * a)) * (0.021 + t);
			return clothAt(0.506 + (r / 0.193) * sin(a), 1.263 + r * cos(a), 0.012);
		};
		grid(cloth, ivory, 30, 1, (u, v) => patch(tau * u, v), true);
		ring(cloth, 0xdbb36a, 0.0034, 30, (a) => patch(a, 1));
	}
	if (!vest)
		sleeves(
			k,
			name + (bomber ? '' : '_Shell'),
			bomber ? skin : mat,
			bomber ? 0xe1d6be : neutral,
			hood ? 0.015 : 0.011,
			id
		);
}

export function streetwear(k) {
	for (const id of [2, 3, 5, 6]) jacket(k, id);
	linings(k);
	trousers(k);
	tops(k);
}

// A shirt under an open jacket lies on the body, since the coat above needs the
// room, and sinks into the waistband of whatever is worn below. An exposed tee
// keeps its looser drape.
function linings(k) {
	const { ctx, chest, section, grid, arm, seam, cloth, figure, Y } = k;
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
	const panel = (u, v, r = 0) => {
		const a = (u - 0.5) * 2.2;
		return lying(a, mix(0.929, 1.382 + 0.062 * smooth(abs(a) / 1.1), v), r);
	};
	grid(cloth, ivory, 28, 26, panel);
	seam(cloth, ivory, 0.0035, 24, (t) => panel(t, 1, 0.001));
	// A cropped vest can expose the hem in back, especially on a narrow
	// torso. Join the back and sides to the same yoke and lining.
	grid(cloth, ivory, 28, 6, (u, v) => {
		return lying(mix(1.08, tau - 1.08, u), 0.929 + 0.155 * v, 0);
	});
	for (const side of sides) {
		const { bind, at } = arm(side);
		section('VestSleeve_Top', bind);
		const cap = (a, t) => {
			const p = at(a, t, 0.007 - 0.002 * smooth((t - 0.16) / 0.428));
			if (t < -0.08) p.lerp(at(a + PI, t, 0.007), 0.49 * (1 - smooth((t + 0.22) / 0.14)));
			return p;
		};
		grid(cloth, ivory, 24, 11, (u, v) => cap(-tau * u, mix(-0.22, 0.612, v)), true);
		seam(cloth, ivory, 0.003, 24, (t) => cap(t * tau, 0.6));
	}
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
	chest('shirt_3_Top');
	const neck = k.joints.neck;
	const at = (a, v, r = 0) => {
		const r0 = 0.086 - 0.014 * v + r;
		return neck.clone().add(V(r0 * sin(a), 0.009 + 0.068 * v - 0.038 * cos(a), 0.019 + r0 * cos(a)));
	};
	strip(cloth, ivory, 28, 5, (a, v) => at(a, v));
	ring(cloth, ivory, 0.0037, 30, (a) => at(a, 1));
	chest('shirt_4');
	grid(cloth, 0x2e3542, 32, 4, (u, v) => at(mix(0.23, tau - 0.23, u), 0.12 + 0.74 * v, 0.01));
	for (const side of sides) {
		const wing = (u, v) => {
			const p = at(side * (0.22 + 0.93 * u), 0.56, 0.018);
			return p.lerp(trunk(side * (0.135 + 0.42 * u), 1.331 + 0.048 * u, 0.016), v * (1 - 0.76 * u));
		};
		grid(cloth, 0x29333d, 6, 5, wing);
		seam(cloth, 0xbf7042, 0.003, 8, (u) => wing(u, 1));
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
