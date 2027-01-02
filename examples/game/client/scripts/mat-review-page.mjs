/** Runs in an isolated browser page; this module is never imported by the game. */
import { mount } from '../src/mobpit/sparring/assets.ts';
import { moves, sample } from '../src/mobpit/sparring/moves.ts';
import { weaponMoves } from '../src/mobpit/sparring/weapons.ts';
import { digitColors, drawSkeleton, projected } from '../src/mobpit/sparring/joints.ts';

const techniques = [...moves, ...weaponMoves];
const colors = ['#ffbf74', '#8bd1ff'];
const expected = ['hips', 'spine_1', 'spine_2', 'spine_3', 'neck', 'head'];
for (const side of ['left', 'right']) {
	expected.push(...['eye', 'shoulder', 'arm', 'elbow', 'hand', 'leg', 'knee', 'foot', 'toe_base'].map(joint => side + '_' + joint));
	for (const finger of Object.keys(digitColors)) for (let i = 1; i <= 4; i++) expected.push(`${side}_hand_${finger}_${i}`);
	for (const limb of ['arm', 'elbow', 'leg', 'knee']) for (let i = 1; i <= 3; i++) expected.push(`${side}_${limb}_twist_${i}`);
}
const closeups = [
	['Head & neck', /^(head|neck|spine_3|(?:left|right)_eye)$/, 0.23],
	['Spine & hips', /^(hips|spine_\d|neck|(?:left|right)_shoulder)$/, 0.3],
	['Right shoulder & elbow', /^right_(shoulder|arm|elbow|hand)(?:_twist_\d)?$/, 0.2],
	['Left shoulder & elbow', /^left_(shoulder|arm|elbow|hand)(?:_twist_\d)?$/, 0.2],
	['Right wrist & fingers', /^right_hand(?:_|$)/, 0.10],
	['Left wrist & fingers', /^left_hand(?:_|$)/, 0.10],
	['Right hip & knee', /^(hips|right_(leg|knee|foot)(?:_twist_\d)?)$/, 0.24],
	['Left hip & knee', /^(hips|left_(leg|knee|foot)(?:_twist_\d)?)$/, 0.24],
	['Right ankle & toes', /^right_(foot|toe)/, 0.10],
	['Left ankle & toes', /^left_(foot|toe)/, 0.10]
];

function canvas(width, height) {
	const el = document.createElement('canvas');
	el.width = width;
	el.height = height;
	return el;
}

function encoded(image) {
	return image.toDataURL('image/jpeg', 0.92).split(',')[1];
}

function extent(points) {
	const xs = points.map(j => j.x), ys = points.map(j => j.y);
	const loX = Math.min(...xs), hiX = Math.max(...xs);
	const loY = Math.min(...ys), hiY = Math.max(...ys);
	return { loX, hiX, loY, hiY, span: Math.max(hiX - loX, hiY - loY) };
}

/** Frame the anatomy using the actual projected body and target joint extents. */
function bounds(joints, pattern, margin, width, height) {
	const points = joints.filter(j => projected(j) && pattern.test(j.name));
	if (!points.length) return null;
	const body = extent(joints.filter(projected));
	const { loX, hiX, loY, hiY, span } = extent(points);
	const size = Math.min(width, height, Math.max(body.span * margin, span * 1.65, 28));
	const x = Math.max(0, Math.min(width - size, (loX + hiX - size) / 2));
	const y = Math.max(0, Math.min(height - size, (loY + hiY - size) / 2));
	return [x, y, size, size];
}

function contactSheet(clean, player, color) {
	const tile = Math.max(220, Math.min(320, Math.round(clean.height / 4)));
	const gap = 5, header = 43, row = tile + 30;
	const sheet = canvas(tile * 4 + gap * 3, header + row * Math.ceil(closeups.length / 2));
	const ctx = sheet.getContext('2d');
	ctx.fillStyle = '#10191b';
	ctx.fillRect(0, 0, sheet.width, sheet.height);
	ctx.font = 'bold 13px system-ui';
	ctx.fillStyle = color;
	ctx.fillText('○ Bend joint    ··· Twist helpers', 9, 16);
	ctx.fillStyle = '#ccdad5';
	ctx.fillText('Each pair: rendered mesh   /   joint overlay', 9, 34);
	let dx = tile * 2 + gap * 2;
	for (const [name, hue] of Object.entries(digitColors)) {
		const label = name[0].toUpperCase() + name.slice(1);
		ctx.fillStyle = hue;
		ctx.fillText(label, dx, 16);
		dx += ctx.measureText(label).width + 12;
	}
	for (const [i, [name, pattern, margin]] of closeups.entries()) {
		const x = (i % 2) * (tile * 2 + gap * 2), y = header + Math.floor(i / 2) * row;
		const crop = bounds(player.joints, pattern, margin, clean.width, clean.height);
		ctx.font = 'bold 14px system-ui';
		ctx.fillStyle = '#e4eae7';
		ctx.fillText(name, x + 7, y + 18);
		if (!crop) {
			ctx.fillStyle = '#a0afae';
			ctx.font = '14px system-ui';
			ctx.fillText('Joint outside frame / unavailable', x + 12, y + 65);
			continue;
		}
		const second = x + tile + gap;
		ctx.drawImage(clean, ...crop, x, y + 23, tile, tile);
		ctx.drawImage(clean, ...crop, second, y + 23, tile, tile);
		drawSkeleton(ctx, player, color, { region: { pattern, crop, tile, scale: tile / crop[2], x: second, y: y + 23 } });
	}
	return encoded(sheet);
}

function validateProjection(data, source) {
	if (data.width !== source.width || data.height !== source.height || data.players?.length !== 2) {
		throw new Error('Joint projection does not match the rendered canvas. Rebuild the Mob Pit renderer.');
	}
	for (const [i, player] of data.players.entries()) {
		const names = new Set(player.joints?.map(j => j.name));
		if (player.joints?.length !== expected.length || names.size !== expected.length) {
			throw new Error(`P${i + 1} projection must contain 88 unique joints; received ${names.size}`);
		}
		for (const name of expected) if (!names.has(name)) throw new Error(`P${i + 1} projection missing ${name}`);
		for (const joint of player.joints) {
			if (!Number.isFinite(joint.x) || !Number.isFinite(joint.y) || typeof joint.visible !== 'boolean' ||
				(joint.parent !== null && !names.has(joint.parent))) throw new Error(`Invalid projection for ${joint.name}`);
		}
	}
}

export async function prepare(source, customPrograms) {
	const entries = customPrograms ?? techniques.map(move => [move.id, weaponMoves.includes(move),
		Array.from({ length: move.duration }, (_, i) => sample(move, i))]);
	const programs = new Map(entries.map(([id, armed, inputs]) => [id, { armed, inputs }]));
	const mat = await mount(source, () => {});
	if (typeof mat.joints !== 'function') throw new Error('Renderer is missing mat.joints(). Rebuild it before visual review.');
	let current, swapped = false;
	const state = () => JSON.parse(mat.status());
	const select = (id, cast) => {
		const program = programs.get(id);
		if (!program) throw new Error(`Unknown input program ${id}`);
		current = program;
		swapped = cast;
	};
	const reset = () => mat.reset(3, swapped, current.armed);
	const replay = (tick) => {
		reset();
		for (let i = 0; i < tick; i++) mat.step(...current.inputs[i]);
	};
	return {
		/** Find actual feedback and hit-stop ticks from the deterministic input program. */
		inspect(id, cast) {
			select(id, cast);
			reset();
			const events = [], freezes = [];
			let serial = state().event.serial, stopped = false;
			for (let i = 0; i < current.inputs.length; i++) {
				mat.step(...current.inputs[i]);
				const s = state();
				if (s.event.serial !== serial) {
					serial = s.event.serial;
					events.push({ ...s.event, tick: i + 1 });
				}
				if (s.hitStop > 0 && !stopped) freezes.push(i + 1);
				stopped = s.hitStop > 0;
			}
			return { events, freezes };
		},
		capture(id, cast, tick, alpha, yaw) {
			select(id, cast);
			replay(tick);
			mat.draw(alpha, 0, false, yaw);
			const projection = JSON.parse(mat.joints());
			validateProjection(projection, source);
			// Copy the real rendered mesh before another GPU frame replaces it.
			const clean = canvas(source.width, source.height);
			clean.getContext('2d').drawImage(source, 0, 0);
			// Detect a failed WebGPU readback before producing misleading empty crops.
			const probe = canvas(12, 8).getContext('2d');
			probe.drawImage(clean, 0, 0, 12, 8);
			const pixels = probe.getImageData(0, 0, 12, 8).data;
			const shades = new Set();
			for (let i = 0; i < pixels.length; i += 4) {
				if (pixels[i + 3]) shades.add((pixels[i] << 16) | (pixels[i + 1] << 8) | pixels[i + 2]);
			}
			if (shades.size < 2) throw new Error('WebGPU produced an empty or uniform frame');
			const combined = canvas(source.width, source.height);
			const ctx = combined.getContext('2d');
			ctx.drawImage(clean, 0, 0);
			projection.players.forEach((p, i) => drawSkeleton(ctx, p, colors[i]));
			const crops = projection.players.map((p, i) => contactSheet(clean, p, colors[i]));
			return { clean: encoded(clean), skeleton: encoded(combined), crops, projection, status: state() };
		},
		free() { mat.free(); }
	};
}
