// Runs inside the Vesper studio. Garments fitted on the same rest shape can
// share one skeleton, expression bank and animation bank. Keep the studio
// independent of Mob Pit's item ownership, UI and combat conventions.
import { createAvatar, baseLayer, everyday, ranger, starters } from '/src/character.js';
import { shape, nearestIndex } from '/src/model.js';
import { MeshoptSimplifier } from 'three/addons/libs/meshopt_simplifier.module.js';
export { BufferAttribute as Attribute } from 'three';

const TEE = 1, SHORTS = 2, JEANS = 4, SHOES = 8, BOOTS = 16;

function subset(g, indices) {
	const used = [...new Set(indices)];
	const remap = new Map(used.map((id, j) => [id, j]));
	const out = new g.constructor();
	out.setIndex(Array.from(indices, id => remap.get(id)));
	for (const [key, src] of Object.entries(g.attributes)) {
		const n = src.itemSize;
		const values = new src.array.constructor(used.length * n);
		used.forEach((id, j) => values.set(src.array.subarray(id * n, id * n + n), j * n));
		out.setAttribute(key, new src.constructor(values, n, src.normalized));
	}
	return out;
}

// The standard distance LOD simplifies by normals alone. Thin colored
// elastic can disappear completely. Give piping its own error weight.
function knit(ctx) {
	ctx.setDetail('portrait');
	const parts = ctx.group.children.filter(m => /^(Sports_top|Boxers|Training_shorts)$/.test(m.name))
		.map(m => [m, m.geometry]);
	ctx.setDetail('gameplay');
	for (const [mesh, g] of parts) {
		const { position, color, normal } = g.attributes;
		const attributes = new Float32Array(6 * position.count);
		for (let i = 0; i < position.count; i++) {
			attributes.set(normal.array.subarray(i*3, i*3+3), i*6);
			attributes.set(color.array.subarray(i*3, i*3+3), i*6+3);
		}
		const [indices] = MeshoptSimplifier.simplifyWithAttributes(
			g.index.array, position.array, 3, attributes, 6, [.007,.007,.007, .09,.09,.09],
			null, 3 * Math.round(g.index.count * .32 / 3), .025, ['RegularizeLight']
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
	const cards = fringe.geometry;
	knit(ctx);
	const { normal, position, uv } = g.attributes;
	const attrs = new Float32Array(5 * position.count);
	for (let i = 0; i < position.count; i++) {
		attrs.set(normal.array.subarray(i * 3, i * 3 + 3), i * 5);
		attrs.set(uv.array.subarray(i * 2, i * 2 + 2), i * 5 + 3);
	}
	const [triangles] = MeshoptSimplifier.simplifyWithAttributes(
		g.index.array, position.array, 3, attrs, 5, [.012, .012, .012, .005, .005],
		null, 3 * Math.round(g.index.count * .39 / 3), .04, ['RegularizeLight']
	);
	locks.geometry = subset(g, triangles);
	const strands = [];
	let last = -1, strip = -1;
	for (let i = 0; i < cards.index.count; i += 3) {
		const [a, b, c] = cards.index.array.subarray(i, i + 3);
		if (Math.min(a, b, c) > last) strip++;
		last = Math.max(last, a, b, c);
		if (strip % 3 === 0) strands.push(a, b, c);
	}
	fringe.geometry = subset(cards, strands);
	fringe.visible = true;
	fringe.name = 'Flyaways_' + index;
	ctx.group.getObjectByName('Hairline').name = 'Hairline_' + index;
	return ctx;
}

// Meshoptimizer retains whole attribute tuples. Map each surviving vertex
// back to the neutral template so the coverage borders follow physique.
// Split at *triangle* boundaries after simplification. Adjacent parts retain
// identical normals and weights and cannot open a crack during animation.
function regions(ctx, mesh) {
	const key = (a, i) => [0, 1, 2].map(k => Math.fround(a[3 * i + k])).join(',');
	const source = new Map();
	for (let i = 0; i < ctx.positions.length / 3; i++) source.set(key(ctx.positions, i), i);
	const g = mesh.geometry;
	const masks = Array.from({ length: g.attributes.position.count }, (_, i) => {
		const base = source.get(key(g.attributes.position.array, i));
		if (base === undefined) throw Error('Missing ' + mesh.name + ' template vertex ' + i);
		const x = Math.abs(ctx.template[base * 3]);
		const y = ctx.template[base * 3 + 1];
		if (x > 0.28) return 0;
		let mask = 0;
		if (y < 0.953 && y > 0.124) mask |= JEANS;
		if (y < 0.95 && y > 0.606) mask |= SHORTS;
		if (y < 0.103) mask |= SHOES;
		if (y < 0.358) mask |= BOOTS;
		if (x < 0.158 && y > 1.024 && y < 1.292) mask |= TEE;
		return mask;
	});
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
	const shapes = [
		['Jaw contour', { jaw: ctx.options.jaw + 78, chin: ctx.options.chin + 31, cheeks: ctx.options.cheeks + 36 }],
		['Nose length', { nose: ctx.options.nose + 96 }]
	].map(([label, patch]) => [label, shape(ctx.data, { ...ctx.options, ...patch })[0]]);
	for (const name of ['Face', 'Mouth', 'Beard']) {
		const mesh = ctx.group.getObjectByName(name);
		const g = mesh.geometry;
		const p = g.attributes.position;
		const ids = Array.from({ length: p.count }, (_, i) => nearest(p.getX(i), p.getY(i), p.getZ(i)));
		g.morphTargetsRelative = true;
		const targets = g.morphAttributes.position ??= [];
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
		for (const clip of ctx.clips) for (const track of clip.tracks) {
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
		createAvatar(data, { ...starters[name], hairStyle, beard }, {
			equipment, learned: ['Combo', 'Slash', 'Flight'], level: 'gameplay', performance: 'natural'
		});
	// A clean-shaven face can take a separate beard mesh. Baking the studio's
	// distant beard pigment into the face would leave stubble when removed.
	const ctx = groom(make(baseLayer, 'swept'), 'Windswept', 0);
	for (const name of ['Lash', 'Brow_strands']) ctx.group.getObjectByName(name).visible = true;
	const borrow = (donor, include, rename = s => s) => {
		for (const mesh of [...donor.group.children]) {
			if (!mesh.isSkinnedMesh || !mesh.visible || !include.test(mesh.name)) continue;
			mesh.name = rename(mesh.name);
			mesh.bind(ctx.skeleton, mesh.bindMatrix);
			ctx.group.add(mesh);
		}
		donor.dispose();
	};
	borrow(groom(make(everyday, 'braid', true), 'Braided_knot', 1),
		/^(Jeans|Sneakers|Crew neck|Plait_cuff|Hairline|Braided_knot|Flyaways|Beard$)/);
	const coat = groom(make({ ...ranger, drawn: true, shield: true }, 'bob'), 'Side_part', 2);
	ctx.clips.push(coat.clips.find(clip => clip.name === 'Slash'));
	regions(coat, coat.group.getObjectByName('Underlayer'));
	borrow(coat, /^(Underlayer|Tunic_|Harness_|Belt_|Scarf_|Vambraces_|Greaves_|Boots_|Pauldron_|Side_part|Hairline|Flyaways|Blade_|Shield_)/);
	borrow(knit(make({ ...baseLayer, shorts: true }, 'swept')), /^Training_shorts/);
	borrow(make({ ...baseLayer, jeans: true, boots: true }, 'swept'), /^Jeans/, () => 'Tucked_jeans');
	regions(ctx, ctx.group.getObjectByName('Body'));
	sculpt(ctx);
	// Scene zero is the portable, fully dressed starting character.
	Object.assign(ctx.options, everyday, { hairStyle: starters[name].hairStyle, beard: starters[name].beard });
	return ctx;
}
