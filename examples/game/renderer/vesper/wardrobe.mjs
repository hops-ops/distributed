// Runs inside the Vesper studio. Garments fitted on the same rest shape can
// share one skeleton, expression bank and animation bank. Keep the studio
// independent of Mob Pit's item ownership, UI and combat conventions.
import * as T from 'three';
import { cutGarment, drape, waistline, bindings } from '/src/tee.js';
import { clamp } from '/complexion.mjs';
import { createAvatar, baseLayer, everyday, ranger, starters } from '/src/character.js';
import { shape, nearestIndex } from '/src/model.js';
import { complexion } from '/complexion.mjs';
import { eyes } from '/eyes.mjs';
import { hairOcclusion } from '/occlusion.mjs';
import { hairMaterials, hairDensity, guides, middle, far, styles } from '/fibre.mjs';
import { features } from '/strands.mjs';
import { fitRest } from '/proportions.mjs';
import { patternBook, subset } from '/patterns.mjs';
import { equipment } from '/equipment.mjs';
import { footwear } from '/footwear.mjs';
import { streetwear } from '/streetwear.mjs';
import { follow, tee } from '/tee.mjs';
import { armhole, dressed, tucked } from '/lining.mjs';
import { jackets } from '/jackets.mjs';
import { haircuts } from '/haircuts.mjs';
import { textiles } from '/textiles.mjs';
import { MeshoptSimplifier } from 'three/addons/libs/meshopt_simplifier.module.js';
export { BufferAttribute as Attribute } from 'three';

const TEE = 1,
	SHORTS = 2,
	JEANS = 4,
	SHOES = 8,
	BOOTS = 16,
	SLEEVES = 32,
	LOOSE = 128;

// Preserve eyelid contours and asymmetric mouth shapes. Lock the original
// boundary so the face and the modular body still share all neck vertices.
function portrait(ctx, g) {
	hairDensity(ctx, g);
	const { position, normal } = g.attributes;
	const [indices] = MeshoptSimplifier.simplifyWithAttributes(
		g.index.array,
		position.array,
		3,
		normal.array,
		3,
		[0.034, 0.034, 0.034],
		null,
		3 * Math.round((g.index.count * 0.57) / 3),
		0.02,
		['LockBorder', 'RegularizeLight']
	);
	ctx.group.getObjectByName('Face').geometry = subset(g, indices);
}

// The standard distance LOD simplifies by normals alone. Thin colored
// elastic can disappear completely. Give piping its own error weight.
function knit(ctx) {
	ctx.setDetail('portrait');
	const parts = ctx.group.children
		.filter((m) => /^(Sports_top|Boxers|Training_shorts)$/.test(m.name))
		.map((m) => [m, m.geometry]);
	ctx.setDetail('gameplay');
	for (const [mesh, g] of parts) {
		const { position, color, normal } = g.attributes;
		const attributes = new Float32Array(6 * position.count);
		for (let i = 0; i < position.count; i++) {
			attributes.set(normal.array.subarray(i * 3, i * 3 + 3), i * 6);
			attributes.set(color.array.subarray(i * 3, i * 3 + 3), i * 6 + 3);
		}
		const [indices] = MeshoptSimplifier.simplifyWithAttributes(
			g.index.array,
			position.array,
			3,
			attributes,
			6,
			[0.007, 0.007, 0.007, 0.09, 0.09, 0.09],
			null,
			3 * Math.round((g.index.count * 0.32) / 3),
			0.025,
			['RegularizeLight']
		);
		mesh.geometry = subset(g, indices);
	}
	return ctx;
}

// Hair cards are separate strips. Decimate them by whole strands, never
// by individual triangles. Keep the original smooth normals of the locks
// and account for UVs, so a parting doesn't turn into a hard black facet.
function groom(ctx, style, index) {
	ctx.setDetail('portrait');
	const locks = ctx.group.getObjectByName(style);
	const g = locks.geometry;
	const fringe = ctx.group.getObjectByName('Flyaways');
	const face = ctx.group.getObjectByName('Face').geometry;
	const eyes = ctx.group.getObjectByName('Eyes').geometry;
	const tee = ctx.group.getObjectByName('Crew neck T-shirt')?.geometry;
	knit(ctx);
	if (index === 0) {
		portrait(ctx, face);
		ctx.group.getObjectByName('Eyes').geometry = eyes;
	}
	if (tee) {
		const { position, normal, color } = tee.attributes;
		const features = new Float32Array(4 * position.count);
		for (let i = 0; i < position.count; i++) {
			features.set(normal.array.subarray(i * 3, i * 3 + 3), i * 4);
			features[i * 4 + 3] = color.getX(i);
		}
		const [indices] = MeshoptSimplifier.simplifyWithAttributes(
			tee.index.array,
			position.array,
			3,
			features,
			4,
			[0.021, 0.021, 0.021, 0.064],
			null,
			3 * Math.round((tee.index.count * 0.42) / 3),
			0.01,
			['LockBorder', 'RegularizeLight']
		);
		ctx.group.getObjectByName('Crew neck T-shirt').geometry = subset(tee, indices);
	}
	const { normal, position, uv } = g.attributes;
	const p = new T.Vector3(),
		from = new T.Vector3(),
		strands = new Set();
	for (let i = 0, end; i < position.count; i = end) {
		for (end = i + 1; end < position.count && uv.getY(end) >= uv.getY(end - 1); ) end++;
		let length = 0;
		from.fromBufferAttribute(position, i);
		for (let k = i + 1; k < end; k++) {
			if (uv.getY(k) === uv.getY(k - 1)) continue;
			length += p.fromBufferAttribute(position, k).distanceTo(from);
			from.copy(p);
		}
		// Short tufts at the temples, which stand there like the teeth of a comb.
		if (length < 0.11) for (let k = i; k < end; k++) uv.setX(k, uv.getX(k) + far);
		// What falls before the face from hair that is combed back is a few hairs (src/hair.rs).
		// As a lock it is a strap.
		if (index < 2 && position.getZ(end - 1) > 0.05 && position.getY(end - 1) < position.getY(i))
			for (let k = i; k < end; k++) strands.add(k);
	}
	// No triangle is a part of two locks.
	const solid = g.index.array.filter((_, k, all) => !strands.has(all[k - (k % 3)]));
	const attrs = new Float32Array(5 * position.count);
	for (let i = 0; i < position.count; i++) {
		attrs.set(normal.array.subarray(i * 3, i * 3 + 3), i * 5);
		attrs.set(uv.array.subarray(i * 2, i * 2 + 2), i * 5 + 3);
	}
	const [triangles] = MeshoptSimplifier.simplifyWithAttributes(
		solid,
		position.array,
		3,
		attrs,
		5,
		[0.012, 0.012, 0.012, 0.005, 0.005],
		null,
		3 * Math.round((solid.length * (index === 2 ? 0.6 : 0.48)) / 3),
		0.028,
		['RegularizeLight']
	);
	locks.geometry = subset(g, triangles);
	const name = 'Flyaways_' + index;
	guides(ctx, name, g.attributes, fringe, {
		hair: [0.075, 1, 0.17][index],
		center: middle(ctx),
		strands
	});
	fringe.removeFromParent();
	fringe.geometry.dispose();
	hairMaterials(ctx, locks, ctx.group.getObjectByName(name));
	ctx.group.getObjectByName('Hairline').name = 'Hairline_' + index;
	return ctx;
}

// Meshoptimizer retains whole attribute tuples. Map each surviving vertex
// back to the neutral template so the coverage borders follow physique.
// Sample and skin alternate cuts directly on the body. Keeping the
// shoulder-to-cuff topology continuous prevents gaps during a punch.
function jerseys(ctx) {
	for (const id of [2, 3]) {
		const tank = id === 2;
		const stencil = ({ x, y, z }) => {
			const side = Math.abs(x);
			const hem = y - (tank ? 0.925 : 0.929) + 0.006 * Math.cos(x * 17 + z * 3);
			const cuff = tank
				? Math.min(0.236 - side, Math.max(0.149 - side + 0.005 * Math.cos(y * 26), 1.184 - y))
				: Math.max(0.23 - side, 0.38 - 0.7 * side + 0.714 * (y - 1.04));
			const front = Math.max(0, Math.min(1, (z + 0.02) / 0.1));
			const collar =
				Math.hypot(x, (1.476 - y) * (1.58 - (tank ? 0.82 : 0.39) * front)) - (tank ? 0.105 : 0.084);
			const d = Math.min(cuff, hem, collar, 1.476 - y);
			return { d, edge: d === hem ? 'hem' : d === cuff ? 'cuff' : 'collar' };
		};
		const { nodes, faces, rims } = cutGarment(
			ctx,
			stencil,
			(x, y) => y >= 0.83 && y <= 1.51 && Math.abs(x) < (tank ? 0.38 : 0.68),
			false
		);
		// The studio drape pass estimates the hip section from a short
		// sleeve pattern. Keep long sleeves out of that measurement.
		const armHeights = new Map();
		for (const n of nodes)
			if (Math.abs(n.p.x) > 0.277 && n.p.y < 1.145) {
				armHeights.set(n, n.p.y);
				n.p.y = 1.152;
			}
		drape(nodes, faces);
		for (const [n, h] of armHeights) n.p.y = h;
		const hips = nodes.filter((v) => Math.abs(v.p.x) < 0.254);
		const jeans = ctx.group.children.find((o) => o.name.startsWith('Jeans'));
		waistline({ ...ctx, group: { children: [jeans] } }, hips);
		bindings(nodes, faces, rims);
		const g = new T.BufferGeometry();
		const p = [],
			colors = [],
			joints = [],
			weights = [];
		for (const v of nodes) {
			const { x, y, z } = v.q;
			p.push(x, y, z);
			const tint = tank
				? Math.abs(v.p.x) > 0.126 && v.p.y < 1.214 && Math.abs(z) < 0.04
				: Math.abs(v.p.x) > 0.45 && v.p.y < 1.119;
			const shade = v.shade * (tint ? 0.38 : 1);
			colors.push(shade, shade, shade);
			const skin = [...v.weights.entries()].sort((a, b) => b[1] - a[1]).slice(0, 4);
			const total = skin.reduce((sum, [, w]) => sum + w, 0);
			for (let i = 0; i < 4; i++) {
				joints.push(skin[i]?.[0] ?? 0);
				weights.push((skin[i]?.[1] ?? 0) / total);
			}
		}
		g.setIndex(faces.flat());
		g.setAttribute('position', new T.Float32BufferAttribute(p, 3));
		g.setAttribute('color', new T.Float32BufferAttribute(colors, 3));
		g.setAttribute('skinIndex', new T.Uint16BufferAttribute(joints, 4));
		g.setAttribute('skinWeight', new T.Float32BufferAttribute(weights, 4));
		g.computeVertexNormals();
		const { position, normal } = g.attributes;
		const [reduced] = MeshoptSimplifier.simplifyWithAttributes(
			g.index.array,
			position.array,
			3,
			normal.array,
			3,
			[0.014, 0.014, 0.014],
			null,
			3 * Math.round((g.index.count * 0.27) / 3),
			0.014,
			['RegularizeLight']
		);
		const tee = ctx.group.getObjectByName('Crew neck T-shirt');
		const shirt = new T.Mesh(subset(g, reduced), tee.material);
		shirt.name = 'shirt_' + id + '_Knit';
		ctx.bind(shirt);
		if (!tank) {
			const sleeve = [];
			// On a broad waist the fitted hem can extend past the armhole.
			// Reject the lower torso in template space before testing the
			// sleeve seam so a vest never reveals loose scraps of the shirt.
			const shows = armhole(ctx.joints.left_arm);
			const arm = (i) => {
				const { x, y } = nodes[i].p;
				return (Math.abs(x) > 0.254 || y > 1.18) && shows(position.getX(i), position.getY(i), position.getZ(i));
			};
			for (let j = 0; j < reduced.length; j += 3) {
				const tri = reduced.subarray(j, j + 3);
				if (tri.some(arm)) sleeve.push(...tri);
			}
			const exposed = new T.Mesh(subset(g, sleeve), tee.material);
			exposed.name = 'Thermal_Knit';
			ctx.bind(exposed);
		}
	}
}

// The middle hem clears ankle-height boot leather but still overlaps
// the opening on a running stride. Preserve the original skin weights.
function bootCut(ctx, source, name) {
	const mesh = ctx.group.getObjectByName(source);
	const g = mesh.geometry.clone();
	const { position: p } = g.attributes;
	for (let i = 0; i < p.count; i++) {
		const x = p.getX(i),
			y = p.getY(i);
		const foot = ctx.joints[(x < 0 ? 'right_' : 'left_') + 'foot'];
		const knee = ctx.joints[(x < 0 ? 'right_' : 'left_') + 'knee'];
		const h = foot.y / 0.079;
		if (y > 0.279 * h) continue;
		const u = clamp((0.264 * h - y) / (0.113 * h));
		const weight = 0.49 * u * u * (3 - 2 * u);
		const at = foot.clone().lerp(knee, (y - foot.y) / (knee.y - foot.y));
		p.setXYZ(i, x + weight * (at.x - x), Math.max(y, 0.117 * h), p.getZ(i) + weight * (at.z - p.getZ(i)));
	}
	const part = new T.Mesh(g, mesh.material);
	part.name = name;
	ctx.bind(part);
}

// Split at triangle boundaries after simplification. Adjacent parts retain
// identical normals and weights so they cannot open a crack during animation.
function regions(ctx, mesh) {
	const key = (a, i) => [0, 1, 2].map((k) => Math.fround(a[3 * i + k])).join(',');
	const source = new Map();
	for (let i = 0; i < ctx.positions.length / 3; i++) source.set(key(ctx.positions, i), i);
	const g = mesh.geometry;
	const limb = [];
	const masks = Array.from({ length: g.attributes.position.count }, (_, i) => {
		const base = source.get(key(g.attributes.position.array, i));
		if (base === undefined) throw Error('Missing ' + mesh.name + ' template vertex ' + i);
		const x = Math.abs(ctx.template[base * 3]);
		const y = ctx.template[base * 3 + 1];
		// A sleeve fitted to the arm cannot also clear every elbow in
		// motion, nor can its cap clear a deltoid that rises with the
		// collarbone. A long sleeve ends in a cuff above the wrist. The
		// loose sleeve of a T-shirt is open, so the arm starts 6 cm up
		// inside it, cut square.
		// The rest pose holds the arms out and down, clear of the hips.
		limb[i] = (x > 0.18 && y > 1.33 - x) || (x > 0.158 && y > 1.26);
		if (limb[i]) return (x < 0.465 ? SLEEVES : 0) | (x < 0.22 || x - y < -1.055 ? LOOSE : 0);
		let mask = 0;
		if (y < 0.953 && y > 0.124) mask |= JEANS;
		if (y < 0.95 && y > 0.606) mask |= SHORTS;
		if (y < 0.103) mask |= SHOES;
		if (y < 0.358) mask |= BOOTS;
		// With a bit in common, no strip of skin is left between this and the sides.
		if (x < 0.158 && y > 1.024 && y < 1.292) mask |= TEE | LOOSE;
		// A coat's yoke lies on the shoulder from the collar outward, and
		// its side seam closes the armpit. So does a T-shirt.
		if ((x > 0.158 && y > 1.024) || (x > 0.11 && y > 1.3)) mask |= SLEEVES | LOOSE;
		return mask;
	});
	// The seam between the trunk and an arm goes with the arm.
	for (let i = 0; i < g.index.count; i += 3) {
		const corners = [...g.index.array.subarray(i, i + 3)];
		const arm = corners.filter((id) => limb[id]).reduce((mask, id) => mask & masks[id], -1);
		if (arm !== -1) for (const id of corners) if (!limb[id]) masks[id] |= arm;
	}
	if (masks.some((mask) => mask & (SLEEVES | LOOSE) && mask & (SHORTS | JEANS | SHOES | BOOTS)))
		throw Error(mesh.name + ' has a leg under a sleeve');
	const groups = new Map();
	for (let i = 0; i < g.index.count; i += 3) {
		const [a, b, c] = g.index.array.subarray(i, i + 3);
		const mask = masks[a] & masks[b] & masks[c];
		if (!groups.has(mask)) groups.set(mask, []);
		groups.get(mask).push(a, b, c);
	}
	for (const [mask, indices] of groups) {
		const part = mesh.clone();
		part.name = mesh.name + '_' + mask;
		part.geometry = subset(g, indices);
		part.bind(ctx.skeleton, mesh.bindMatrix);
		ctx.group.add(part);
	}
	mesh.removeFromParent();
}

// Preserve the twelve live expressions. Add two rest-shape controls sampled
// from GNM itself. Transfer the jaw displacement to the beard and teeth as
// well, so blinking, smiling and opening the mouth remain additive.
function sculpt(ctx) {
	const nearest = nearestIndex(ctx.positions);
	// The clean-shaven donor doesn't author beard keyframes. The imported
	// bristles have the same 12 GNM expressions as the skin beneath them.
	for (const clip of ctx.clips) {
		const source = clip.tracks.find((t) => t.name === 'Face.morphTargetInfluences');
		if (!source) continue;
		const track = source.clone();
		track.name = 'Beard.morphTargetInfluences';
		clip.tracks.push(track);
	}
	const shapes = [
		[
			'Jaw contour',
			{ jaw: ctx.options.jaw + 78, chin: ctx.options.chin + 31, cheeks: ctx.options.cheeks + 36 }
		],
		['Nose length', { nose: ctx.options.nose + 96 }]
	].map(([label, patch]) => [label, shape(ctx.data, { ...ctx.options, ...patch })[0]]);
	for (const name of ['Face', 'Mouth', 'Beard']) {
		const mesh = ctx.group.getObjectByName(name);
		const g = mesh.geometry;
		const p = g.attributes.position;
		const ids = Array.from({ length: p.count }, (_, i) => nearest(p.getX(i), p.getY(i), p.getZ(i)));
		g.morphTargetsRelative = true;
		const targets = (g.morphAttributes.position ??= []);
		for (const [label, next] of shapes) {
			const delta = new Float32Array(p.count * 3);
			ids.forEach((id, i) => {
				const y = ctx.template[3 * id + 1];
				const weight = Math.max(0, Math.min(1, (y - 1.45) / 0.05, (1.665 - y) / 0.06));
				for (let j = 0; j < 3; j++) {
					const k = 3 * id + j;
					delta[3 * i + j] = weight * (next[k] - ctx.positions[k]);
				}
			});
			const target = new p.constructor(delta, 3);
			target.name = label;
			targets.push(target);
		}
		mesh.updateMorphTargets();
		for (const clip of ctx.clips)
			for (const track of clip.tracks) {
				if (track.name !== name + '.morphTargetInfluences') continue;
				const width = track.getValueSize();
				const padded = new Float32Array(track.times.length * targets.length);
				for (let i = 0; i < track.times.length; i++)
					padded.set(track.values.subarray(i * width, i * width + width), i * targets.length);
				track.values = padded;
			}
	}
}

export function assemble(data, name) {
	const make = (equipment, hairStyle, beard = false) =>
		createAvatar(
			data,
			{ ...starters[name], hairStyle, beard },
			{
				equipment,
				learned: ['Combo', 'Slash', 'Flight'],
				level: 'gameplay',
				performance: 'natural'
			}
		);
	// A clean-shaven face can take a separate beard mesh. Baking the studio's
	// distant beard pigment into the face would leave stubble when removed.
	const ctx = groom(make(baseLayer, 'swept'), 'Windswept', 0);
	const borrow = (donor, include, rename = (s) => s) => {
		for (const mesh of [...donor.group.children]) {
			if (!mesh.isSkinnedMesh || !mesh.visible || !include.test(mesh.name)) continue;
			mesh.name = rename(mesh.name);
			mesh.bind(ctx.skeleton, mesh.bindMatrix);
			ctx.group.add(mesh);
		}
		donor.dispose();
	};
	borrow(
		groom(make(everyday, 'braid', true), 'Braided_knot', 1),
		/^(Jeans|Sneakers|Crew neck|Hairline|Braided_knot|Flyaways|Beard$)/
	);
	const coat = groom(make({ ...ranger, drawn: true, shield: true }, 'bob'), 'Side_part', 2);
	ctx.clips.push(coat.clips.find((clip) => clip.name === 'Slash'));
	regions(coat, coat.group.getObjectByName('Underlayer'));
	borrow(
		coat,
		/^(Underlayer|Tunic_|Harness_|Belt_|Scarf_|Vambraces_|Greaves_|Boots_|Pauldron_|Side_part|Hairline|Flyaways|Blade_|Shield_)/
	);
	borrow(knit(make({ ...baseLayer, shorts: true }, 'swept')), /^Training_shorts/);
	borrow(make({ ...baseLayer, jeans: true, boots: true }, 'swept'), /^Jeans/, () => 'Tucked_jeans');
	regions(ctx, ctx.group.getObjectByName('Body'));
	features(ctx);
	sculpt(ctx);
	complexion(ctx, name);
	eyes(ctx, name);
	styles(ctx, name);
	haircuts(ctx, name);
	hairOcclusion(ctx, name);
	// Prints are laid on the shirt, so it hangs before they are cut.
	tee(ctx, name);
	const book = patternBook(ctx);
	streetwear(book);
	footwear(book);
	equipment(book);
	book.finish();
	follow(ctx, /^shirt_[45]_Front/);
	const worn = dressed(ctx, name);
	jackets(ctx, name, worn);
	jerseys(ctx);
	bootCut(ctx, 'Jeans · indigo', 'Ankle_jeans');
	bootCut(ctx, 'Trousers_Leather', 'Trousers_ankle_Leather');
	textiles(ctx, name);
	fitRest(ctx, name);
	tucked(ctx, name, worn.figure);
	// Scene zero is the portable, fully dressed starting character.
	Object.assign(ctx.options, everyday, {
		hairStyle: starters[name].hairStyle,
		beard: starters[name].beard
	});
	return ctx;
}
