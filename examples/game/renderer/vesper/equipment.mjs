// Original fitted props for the Vesper collection. These mounts use the same
// grip and forearm axes as the starter weapons, including on the shorter rig.
import * as T from 'three';
import { mergeVertices } from 'three/addons/utils/BufferGeometryUtils.js';
import { forge } from '/src/arms.js';
import { V, tau, mix, sides, ink, gold, steel, hide, welt } from '/patterns.mjs';

const { sin, cos, PI, abs, max } = Math;
const charcoal = 0x303741,
	patina = 0x26726e,
	edge = 0xe5dabd,
	gunmetal = 0x53636c,
	brass = 0xc69555;
const delta = (a, b) => a.clone().sub(b);

function mount(ctx, slot, id, bone, origin, x, y, z) {
	const name = slot + '_' + id;
	const { add, finish } = forge(ctx, name, bone, origin, x, y, z);
	// forge emits non-indexed triangle soup. Only weld neighbours that also
	// agree on the normal, material colour and all their joint influences.
	return {
		add,
		finish() {
			finish();
			for (const suffix of ['_Metal', '_Leather']) {
				const m = ctx.group.getObjectByName(name + suffix);
				if (!m) continue;
				m.userData.slot = slot;
				const old = m.geometry;
				m.geometry = mergeVertices(old, 1e-6);
				old.dispose();
			}
		}
	};
}

function plate(points, thickness, bevel) {
	const outline = new T.Shape(points.map(([x, y]) => new T.Vector2(x, y)));
	outline.closePath();
	return new T.ExtrudeGeometry(outline, {
		depth: thickness,
		bevelEnabled: true,
		bevelSegments: 1,
		bevelThickness: bevel,
		bevelSize: bevel
	}).translate(0, 0, -thickness * 0.5);
}

function weapons(k) {
	const j = k.joints;
	const x = delta(j.right_hand_middle_1, j.right_hand).normalize();
	const y = delta(j.right_hand_index_1, j.right_hand_pinky_1).projectOnPlane(x).normalize();
	const z = x.clone().cross(y);
	const p = j.right_hand.clone().addScaledVector(x, 0.071).addScaledVector(z, -0.034);
	for (const id of [2, 3, 4, 5]) {
		const { add, finish } = mount(k.ctx, 'sword', id, 'right_hand', p, x, y, z);
		const ring = (r, length, h, color, mat = 0, top = r) =>
			add(new T.CylinderGeometry(top, r, length, 10), color, 0, h, 0, 0, mat);
		const saber = id === 2,
			axe = id === 3,
			hammer = id === 4;
		const stem = saber ? 0.092 : axe ? 0.694 : hammer ? 0.61 : 0.593;
		const wood = axe ? 0x8e543b : hammer ? 0x493335 : ink;
		const trim = hammer ? steel : brass;
		ring(0.016, stem + 0.157, (stem - 0.157) / 2, wood, 1, 0.019);
		ring(0.019, 0.213, -0.027, welt, 1);
		const winding = Array.from({ length: 57 }, (_, i) =>
			V(0.019 * sin((i * PI) / 4), -0.119 + i * 0.00335, 0.019 * cos((i * PI) / 4))
		);
		add(new T.TubeGeometry(new T.CatmullRomCurve3(winding), 56, 0.0021, 4, false), wood, 0, 0, 0, 0, 1);
		ring(0.024, 0.018, -0.135, trim);
		ring(0.023, 0.018, 0.082, trim);
		ring(0.026, 0.037, -0.16, gunmetal, 0, 0.022);
		ring(0.018, 0.011, -0.182, trim);
		if (saber) {
			// The sharpened outer edge follows the curve of the fuller.
			const path = (t, offset = 0) => V(-0.103 * t ** 2 + offset, 0.102 + t * 0.797, 0);
			const blade = [];
			for (let i = 0; i <= 12; i++) blade.push(path(i / 12, -0.022).toArray());
			blade.push([-0.133, 0.939], [-0.08, 0.896]);
			for (let i = 11; i >= 0; i--) blade.push(path(i / 12, 0.02 + 0.008 * sin((PI * i) / 12)).toArray());
			add(plate(blade, 0.004, 0.0055), steel);
			for (const sign of sides) {
				const channel = Array.from({ length: 8 }, (_, i) => path(i / 8, 0.006).setZ(sign * 0.00725));
				add(new T.TubeGeometry(new T.CatmullRomCurve3(channel), 10, 0.0024, 4, false), gunmetal);
			}
			// Swept basket and finger bow.
			const guard = new T.CatmullRomCurve3([
				V(-0.125, 0.13, 0),
				V(-0.084, 0.09, 0),
				V(0.039, 0.106, 0),
				V(0.103, 0.087, 0),
				V(0.112, -0.024, 0),
				V(0.067, -0.11, 0),
				V(0.01, -0.145, 0)
			]);
			add(new T.TubeGeometry(guard, 19, 0.011, 7, false), gold);
			ring(0.062, 0.014, 0.095, trim, 0, 0.051);
			ring(0.031, 0.06, 0.128, gunmetal, 0, 0.029);
			ring(0.032, 0.01, 0.164, gold);
			add(new T.OctahedronGeometry(0.025).scale(0.78, 1, 0.8), patina, 0, -0.165);
		} else if (axe) {
			// Broad bearded edge with a small opposing pick.
			const beard = [
				[0.018, 0.078],
				[0.098, 0.087],
				[0.161, 0.126],
				[0.183, 0.077],
				[0.194, 0.022],
				[0.191, -0.054],
				[0.173, -0.105],
				[0.142, -0.151],
				[0.091, -0.19],
				[0.092, -0.138],
				[0.118, -0.074],
				[0.075, -0.03],
				[0.014, -0.027]
			];
			add(plate(beard, 0.008, 0.012), steel, 0, 0.615);
			add(
				plate(
					[
						[0.014, 0.072],
						[0.104, 0.081],
						[0.154, 0.11],
						[0.167, 0.047],
						[0.169, -0.02],
						[0.155, -0.085],
						[0.115, -0.143],
						[0.13, -0.077],
						[0.083, -0.014],
						[0.013, -0.018]
					],
					0.031,
					0.004
				),
				gunmetal,
				0,
				0.615
			);
			add(
				plate(
					[
						[-0.014, 0.072],
						[-0.094, 0.052],
						[-0.147, -0.031],
						[-0.074, -0.001],
						[-0.011, -0.024]
					],
					0.019,
					0.007
				),
				charcoal,
				0,
				0.615
			);
			ring(0.035, 0.175, 0.621, gunmetal);
			for (const h of [0.294, 0.48, 0.546, 0.685]) ring(0.035, 0.015, h, trim);
			ring(0.026, 0.18, 0.39, welt, 1);
			for (const s of sides) {
				add(new T.OctahedronGeometry(0.032).scale(0.9, 0.94, 0.29), trim, 0.111, 0.65, s * 0.021);
				add(new T.OctahedronGeometry(0.014).scale(1, 1, 0.32), charcoal, 0.111, 0.65, s * 0.03);
			}
		} else if (hammer) {
			ring(0.026, 0.208, 0.404, charcoal);
			for (const h of [0.205, 0.299, 0.329, 0.456, 0.484]) ring(0.028, 0.015, h, trim);
			add(
				plate(
					[
						[-0.093, 0.051],
						[-0.063, 0.073],
						[0.063, 0.073],
						[0.093, 0.051],
						[0.093, -0.051],
						[0.064, -0.073],
						[-0.064, -0.073],
						[-0.093, -0.051]
					],
					0.098,
					0.012
				),
				gunmetal,
				0,
				0.573
			);
			for (const s of sides) {
				add(
					new T.CylinderGeometry(0.096, 0.096, 0.064, 8).rotateX(PI / 8),
					charcoal,
					0.123 * s,
					0.573,
					0,
					PI / 2
				);
				add(
					new T.CylinderGeometry(0.096, 0.096, 0.018, 8).rotateX(PI / 8),
					brass,
					0.101 * s,
					0.573,
					0,
					PI / 2
				);
				add(
					new T.CylinderGeometry(0.084, 0.084, 0.013, 8).rotateX(PI / 8),
					steel,
					0.157 * s,
					0.573,
					0,
					PI / 2
				);
				add(new T.BoxGeometry(0.024, 0.15, 0.135), brass, 0.049 * s, 0.573);
				add(new T.OctahedronGeometry(0.045).scale(0.8, 1, 0.36), patina, 0, 0.573, 0.066 * s);
			}
			ring(0.039, 0.015, 0.662, brass);
		} else {
			ring(0.024, 0.364, 0.301, gunmetal);
			for (const h of [0.211, 0.433, 0.463, 0.626]) ring(0.034, 0.017, h, gold);
			ring(0.044, 0.118, 0.551, charcoal);
			for (let i = 0; i < 6; i++) {
				const a = (i * tau) / 6;
				add(
					plate(
						[
							[0.023, 0.173],
							[0.076, 0.125],
							[0.104, 0.036],
							[0.094, -0.008],
							[0.022, -0.058]
						],
						0.008,
						0.006
					).rotateY(a),
					steel,
					0,
					0.497
				);
			}
			ring(0.034, 0.078, 0.691, brass, 0, 0.002);
		}
		finish();
	}
}

function shields(k) {
	const j = k.joints;
	const y = delta(j.left_hand, j.left_elbow).normalize();
	const z = y.clone().cross(delta(j.left_elbow, j.left_arm)).normalize();
	const x = y.clone().cross(z);
	for (const id of [2, 3]) {
		const buckler = id === 3;
		const depth = buckler ? 0.118 : 0.157;
		const p = j.left_elbow
			.clone()
			.lerp(j.left_hand, buckler ? 0.77 : 0.57)
			.addScaledVector(z, depth);
		const { add, finish } = mount(k.ctx, 'shield', id, 'left_elbow', p, x, y, z);
		const disk = (r, width, h, color) =>
			add(new T.CylinderGeometry(r, r, width, 24).rotateX(PI / 2), color, 0, 0, h);
		if (buckler) {
			disk(0.177, 0.024, 0, charcoal);
			for (const r of [0.168, 0.09]) add(new T.TorusGeometry(r, 0.009, 6, 28), steel, 0, 0, 0.015);
			for (let i = 0; i < 10; i++) {
				const a = (tau * i) / 10;
				add(new T.OctahedronGeometry(0.014).scale(1, 1, 0.75), gold, 0.136 * cos(a), 0.136 * sin(a), 0.014);
			}
			add(
				new T.SphereGeometry(0.078, 16, 8, 0, tau, 0, PI / 2).rotateX(PI / 2).scale(1, 1, 0.82),
				steel,
				0,
				0,
				0.018
			);
			disk(0.039, 0.009, 0.077, brass);
		} else {
			const shape = [
				[0, 0.329],
				[0.214, 0.258],
				[0.229, 0.154],
				[0.215, 0.02],
				[0.181, -0.127],
				[0.107, -0.278],
				[0, -0.409],
				[-0.107, -0.278],
				[-0.181, -0.127],
				[-0.215, 0.02],
				[-0.229, 0.154],
				[-0.214, 0.258]
			];
			// The forearm +Y axis points toward the fingers. The taper follows it.
			const panel = (f, h, color) =>
				add(
					plate(
						shape.map(([a, b]) => [a * f, -b * f]),
						0.012,
						0.006
					),
					color,
					0,
					0,
					h
				);
			panel(1, 0, gunmetal);
			panel(0.972, 0.012, brass);
			panel(0.93, 0.018, 0x244154);
			// Split swallowtail and a raised, riveted boss.
			for (const s of sides) {
				add(
					plate(
						[
							[0.011 * s, 0.139],
							[0.163 * s, 0.23],
							[0.072 * s, 0.093],
							[0.163 * s, 0.117],
							[0.059 * s, -0.026],
							[0.097 * s, -0.098],
							[0.015 * s, -0.251]
						],
						0.004,
						0.002
					),
					gold,
					0,
					0,
					0.032,
					PI
				);
				for (const [u, v] of shape.slice(1, 6))
					add(new T.OctahedronGeometry(0.01), edge, u * 0.957 * s, -v * 0.958, 0.023);
			}
			disk(0.062, 0.02, 0.036, gunmetal);
			add(new T.OctahedronGeometry(0.045).scale(0.94, 1.26, 0.5), gold, 0, 0, 0.052);
		}
		for (const s of sides) {
			add(new T.BoxGeometry(0.128, 0.039, 0.022), hide, 0, s * 0.058, -0.027, 0, 1);
			for (const side of sides)
				add(
					new T.BoxGeometry(0.018, 0.035, depth - 0.045),
					welt,
					0.056 * side,
					0.058 * s,
					-(depth - 0.02) / 2,
					0,
					1
				);
		}
		finish();
	}
}

// Frame placement follows each eye socket. The lenses bow away from the
// cornea and wrap toward the temples. The nose bridge sits farther forward.
function eyewear(k) {
	const { grid, section, seam, ring, stud, plate, brass: metal } = k;
	const eye = k.joints.left_eye.clone().lerp(k.joints.right_eye, 0.5);
	const fit = (x, y, z) => eye.clone().add(V(x, y, z));
	for (const id of [1, 2, 3]) {
		const aviator = id === 1,
			visor = id === 3,
			round = id === 2;
		const name = 'glasses_' + id,
			trim = visor ? gunmetal : aviator ? steel : gold;
		const mat = round ? metal : plate;
		section(name, 'head');
		for (const side of sides) {
			const hinge = visor ? 0.071 : aviator ? 0.0655 : 0.0617;
			const temple = (t) =>
				fit(
					side * (hinge + (0.081 - hinge) * (1 - (1 - t) ** 4)),
					0.003 - 0.002 * t - 0.013 * t ** 6,
					(visor ? 0.007 : 0.019) - 0.125 * t
				);
			seam(mat, trim, visor ? 0.005 : 0.0023, 7, temple);
			stud(temple(0), visor ? [0.007, 0.01, 0.009] : 0.004, mat, trim);
			if (visor) continue;
			const lens = (a, r = 1) => {
				const x = 0.036 + (round ? 0.026 : 0.031) * r * sin(a);
				const y = round
					? 0.025 * r * cos(a)
					: 0.021 * r * cos(a) - 0.003 + 0.0035 * r * sin(a) * (cos(a) - 1);
				return fit(side * x, y, 0.033 - 0.016 * (x / 0.069) ** 2 + 0.002 * (1 - r * r));
			};
			ring(mat, trim, 0.00195, 24, lens);
			section(name + '_Lens', 'head');
			grid(
				plate,
				aviator ? 0x172431 : 0x3e4238,
				24,
				3,
				(u, v) => lens(u * tau * side, 0.001 + 0.999 * v),
				true,
				(u, v) => 0.84 + 0.32 * cos(tau * u) * v
			);
			section(name, 'head');
		}
		if (visor) {
			const screen = (u, v) => {
				const s = 2 * u - 1;
				return fit(
					0.075 * s,
					mix(-0.023 + 0.019 * (1 - abs(s)) ** 8 + 0.013 * s ** 4, 0.02 - 0.009 * s ** 4, v),
					0.042 - 0.038 * s * s + 0.003 * sin(PI * v)
				);
			};
			grid(plate, 0x142735, 24, 5, screen);
			for (const v of [0, 1]) seam(plate, gunmetal, 0.0031, 22, (t) => screen(t, v));
			section(name + '_Glow', 'head');
			grid(plate, 0x58eeec, 22, 1, (u, v) => screen(u, 0.395 + 0.101 * v).add(V(0, 0, 0.0015)));
		} else {
			seam(mat, trim, 0.002, 10, (t) =>
				fit(0.014 * (2 * t - 1), 0.004 + 0.007 * sin(t * PI), 0.032 + 0.005 * sin(t * PI))
			);
			if (aviator)
				seam(plate, steel, 0.00155, 8, (t) =>
					fit(0.054 * (2 * t - 1), 0.017 + 0.002 * sin(t * PI), 0.03 + 0.007 * sin(t * PI))
				);
		}
	}
}

function necklaces(k) {
	const { chest, section, trunk, Y, grid, seam, stud, ring, brass, cloth, plate } = k;
	for (const close of [false, true]) {
		const ease = close ? 0.006 : 0.024;
		chest('neck_2' + (close ? '_Light' : ''));
		// Each half of the curb chain runs from the clasp to a bronze sun.
		for (const side of sides) {
			const chain = (t) => {
				const h = 1.422 - 0.2 * t + 0.016 * sin(t * PI);
				const p = trunk(side * 0.413 * (1 - t), h, ease);
				p.z -= (0.029 + ease) * (1 - t) ** 8;
				return p;
			};
			seam(brass, gold, 0.0036, 21, chain);
			for (let i = 1; i <= 11; i++) stud(chain(i / 12), [0.0039, 0.0043, 0.0038], brass, edge);
		}
		const token = trunk(0, 1.193, ease + 0.008);
		const circle = (a) => token.clone().add(V(0.032 * sin(a), 0.032 * cos(a), 0));
		stud(token, [0.033, 0.033, 0.009], brass, gold);
		ring(brass, edge, 0.0022, 20, circle);
		stud(token.clone().add(V(0, 0, 0.007)), [0.022, 0.022, 0.005], plate, patina);
		stud(token.clone().add(V(0, 0, 0.011)), [0.008, 0.014, 0.004], brass, edge);
	}
	section('neck_3', 'spine_3');
	const gaiter = (a, t) => {
		// Low on the back it lies close, so that the hood of a hoodie covers it.
		const back = max(0, -cos(a)),
			f = max(0, cos(a)),
			drape = 0.004 * sin(5 * a + 12 * t) + 0.005 * cos(22 * t + 4 * sin(a * 2));
		const r = 0.092 + 0.055 * (1 - t) ** 2 + 0.012 * sin(PI * t) + drape;
		return V(
			r * sin(a),
			Y(1.391 + t * 0.123 - 0.094 * f ** 3 * (1 - t) + 0.009 * sin(3 * a + t * 4)),
			(r + 0.026 * (1 - t)) * cos(a) - 0.012 * (1 - t) + 0.018 * t + 0.028 * back * (1 - t) ** 2
		);
	};
	grid(
		cloth,
		0x354448,
		32,
		11,
		(u, v) => gaiter(tau * u, v),
		true,
		(u, v) => 0.86 + 0.16 * sin(22 * v + 4 * sin(2 * tau * u))
	);
	for (const t of [0, 0.18, 1]) ring(cloth, t === 0.18 ? 0x959990 : ink, 0.003, 32, (a) => gaiter(a, t));
}

function belts(k) {
	const { chest, trunk, strip, ring, seam, grid, stud, skin, brass, plate } = k;
	for (const close of [false, true])
		for (const id of [2, 3]) {
			const ease = close ? 0.026 : 0.034;
			chest('waist_' + id + (close ? '_Light' : ''));
			const pouches = id === 3;
			const belt = (a, t, r = 0) =>
				trunk(a, 0.933 + 0.044 * t + 0.19 * k.beltRise + 0.011 * sin(a + 0.2), ease + r);
			strip(skin, pouches ? welt : ink, 40, 3, belt);
			for (const v of [0, 1]) ring(skin, welt, 0.0035, 36, (a) => belt(a, v));
			const buckle = (u, v) => belt((u - 0.5) * 0.322, v * 1.22 - 0.11, 0.006);
			const hardware = pouches ? brass : plate,
				color = pouches ? gold : steel;
			for (const t of [0, 1]) {
				seam(hardware, color, 0.0048, 4, (v) => buckle(t, v));
				seam(hardware, color, 0.0048, 5, (u) => buckle(u, t));
			}
			seam(hardware, color, 0.0038, 4, (u) => buckle(0.48 + 0.57 * u, 0.5));
			if (!pouches) {
				for (let i = 2; i < 26; i++) stud(belt((tau * i) / 27, 0.5, 0.002), 0.0075, plate, steel);
				continue;
			}
			for (const side of sides) {
				for (const a of [0.93, 2.48]) {
					const pocket = (u, v, r = 0) => {
						const h = 0.859 + v * 0.128 + 0.011 * side;
						return trunk(
							side * (a + 0.551 * (u - 0.5)),
							h,
							ease + 0.002 + 0.03 * max(0, sin(PI * u) * sin(PI * v)) ** 0.24 + r
						);
					};
					grid(skin, 0x70432d, 9, 6, pocket);
					const flap = (u, v) =>
						pocket(0.021 + 0.958 * u, 0.515 + 0.485 * v + 0.085 * abs(2 * u - 1), 0.007);
					grid(skin, 0x946144, 8, 3, flap);
					seam(skin, welt, 0.0031, 9, (u) => flap(u, 0));
					stud(flap(0.5, 0.24), 0.009, brass, gold);
				}
			}
		}
}

// Overlap articulated arm plates while leaving the inside of the elbow open.
function guards(k) {
	const { grid, strip, section, seam, ring, stud, brass, plate, skin } = k;
	for (const side of sides) {
		const { upper, lower, at } = k.arm(side);
		const wrap = (a, t, r = 0) => at(side * a, 1.22 + 0.65 * t, 0.023 + r);
		section('arms_2', lower.id);
		strip(skin, welt, 16, 4, wrap);
		for (let i = 0; i < 5; i++) {
			const band = (a, v) =>
				wrap(a, (i + 0.21 * sin(a + i * 1.9) + 1.15 * v) / 5, 0.003 + 0.002 * sin(PI * v));
			strip(skin, i % 2 ? hide : 0x865034, 16, 2, band);
			ring(skin, 0xb88863, 0.00185, 16, (a) => band(a, 0.13));
		}
		if (side === 1) {
			section('arms_3', lower.id);
			strip(skin, ink, 18, 4, (a, t) => wrap(a, 0.478 + 0.63 * t, 0.003));
			for (const t of [0.48, 1.096]) ring(plate, gunmetal, 0.0055, 18, (a) => wrap(a, t, 0.005));
			const bezel = (a, r = 1, h = 0) =>
				wrap(PI / 2 + 0.556 * sin(a) * r, 0.792 + 0.223 * cos(a) * r, 0.011 + h);
			grid(plate, gunmetal, 20, 2, (u, v) => bezel(tau * u, 0.002 + 0.998 * v), true);
			ring(plate, steel, 0.0046, 20, bezel);
			section('arms_3_Glow', lower.id);
			seam(plate, 0x53e7da, 0.0029, 16, (t) => bezel(0.7 + 4.93 * t, 0.67, 0.003));
			seam(plate, 0x53e7da, 0.002, 2, (t) => bezel(1.2, 0.71 * t, 0.004));
		}
		for (const id of [2, 3]) {
			const gladiator = id === 2;
			if (gladiator && side > 0) continue;
			section('shoulders_' + id, upper.id);
			for (let layer = gladiator ? 2 : 1; layer >= 0; layer--) {
				const shell = (u, v, r = 0) => {
					const a = side * (PI / 2 + (u - 0.5) * (gladiator ? 3.91 : 3.29));
					const width = (0.117 - 0.006 * layer) * upper.scale;
					const along = layer === 0 ? -0.27 * cos(1.95 * v) + 0.118 * v : 0.118 * layer + 0.154 * v + 0.018;
					const dome = layer === 0 ? 0.101 + 0.91 * sin(1.83 * v) : 0.956;
					const radius =
						width * dome +
						r +
						0.007 * sin(PI * v) +
						0.009 * (gladiator ? cos(7 * PI * u) * sin(PI * v) : 0);
					return upper.surface(
						a,
						along - 0.069 * (u - 0.5) ** 2,
						radius,
						radius + 0.008,
						side * 0.007,
						-0.01,
						0.826
					);
				};
				grid(
					gladiator ? brass : plate,
					gladiator ? (layer ? 0x83603d : 0xc69352) : layer ? gunmetal : charcoal,
					16,
					6,
					shell
				);
				seam(plate, gladiator ? edge : steel, 0.0051, 16, (t) => shell(t, 1, 0.002));
				for (const s of [0.13, 0.87])
					stud(shell(s, 0.81, 0.002), 0.007, plate, gladiator ? gunmetal : steel);
				if (!gladiator) {
					section('shoulders_3_Glow', upper.id);
					seam(plate, 0x70e8e9, 0.0037, 10, (t) => shell(0.17 + t * 0.66, 0.721, 0.004));
					section('shoulders_3', upper.id);
				}
			}
		}
	}
}

export function equipment(k) {
	eyewear(k);
	necklaces(k);
	belts(k);
	guards(k);
	weapons(k);
	shields(k);
}
