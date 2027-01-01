export interface Joint {
	name: string;
	parent: string | null;
	x: number;
	y: number;
	visible: boolean;
}
export interface PlayerJoints { joints: Joint[] }
export interface JointProjection {
	width: number;
	height: number;
	players: PlayerJoints[];
}
interface SkeletonRegion {
	pattern: RegExp;
	crop: [number, number, number, number];
	tile: number;
	scale: number;
	x: number;
	y: number;
}
interface SkeletonOptions {
	region?: SkeletonRegion;
	scaleX?: number;
	scaleY?: number;
	colorDigits?: boolean;
}

const jointPattern = /^(hips|spine_\d|neck|head|(?:left|right)_(?:shoulder|arm|elbow|hand|leg|knee|foot|toe_base))$/;
const bendPattern = /^(?:left|right)_(?:arm|elbow|hand|leg|knee|foot|toe_base)$/;
export const digitColors = { thumb: '#ffb777', index: '#5de3f1', middle: '#f9e481', ring: '#8aeea5', pinky: '#d9adff' };
const digit = (name: string) => name.match(/_hand_(thumb|index|middle|ring|pinky)_/i)?.[1] as keyof typeof digitColors | undefined;

export function projected(j: Joint) {
	return j.visible && Number.isFinite(j.x) && Number.isFinite(j.y);
}

// Populate from the projected rig so newly added helpers are inspectable too.
export function jointOptions(menu: HTMLSelectElement, player: PlayerJoints) {
	const groups = new Map<string, HTMLOptGroupElement>();
	for (const { name } of player.joints) {
		const side = name.startsWith('left_') ? 'Left' : 'Right';
		const group = name.includes('_twist_') ? side + ' twist helpers'
			: digit(name) ? side + ' fingers'
			: /_(shoulder|arm|elbow|hand)$/.test(name) ? side + ' arm'
			: /_(leg|knee|foot|toe_base)$/.test(name) ? side + ' leg'
			: 'Trunk and head';
		let section = groups.get(group);
		if (!section) {
			section = document.createElement('optgroup');
			section.label = group;
			groups.set(group, section);
		}
		section.append(new Option(name.replaceAll('_', ' '), name));
	}
	menu.append(...groups.values());
}

export function pickJoint(data: JointProjection, bounds: DOMRect, e: PointerEvent) {
	// Test in CSS pixels even when the backing buffer differs from the overlay.
	let best = e.pointerType === 'touch' ? 18 : 11;
	let pick: { player: number; name: string } | undefined;
	for (const [player, body] of data.players.entries()) {
		for (const joint of body.joints) {
			if (!projected(joint)) continue;
			const dx = joint.x * bounds.width / data.width - (e.clientX - bounds.left);
			const dy = joint.y * bounds.height / data.height - (e.clientY - bounds.top);
			const distance = Math.hypot(dx, dy);
			if (distance < best) {
				best = distance;
				pick = { player, name: joint.name };
			}
		}
	}
	return pick;
}

/** Draw at the destination resolution so lines and markers never grow with crop magnification. */
export function drawSkeleton(ctx: CanvasRenderingContext2D, player: PlayerJoints, color: string,
	{ region, scaleX = 1, scaleY = 1, colorDigits = !!region }: SkeletonOptions = {}) {
	const byName = new Map(player.joints.map(j => [j.name, j]));
	const allowed = (j: Joint) => projected(j) && (!region || region.pattern.test(j.name));
	const point = (j: Joint): [number, number] => region ? [region.x + (j.x - region.crop[0]) * region.scale,
		region.y + (j.y - region.crop[1]) * region.scale] : [j.x * scaleX, j.y * scaleY];
	const isHelper = (j: Joint) => j.name.includes('_twist_');
	const hue = (j: Joint) => {
		if (isHelper(j)) return '#dbe7e1';
		const finger = digit(j.name);
		return colorDigits && finger ? digitColors[finger] : color;
	};
	// Paint support/twist nodes underneath the main bones, with fine dotted lines.
	const joints = player.joints.filter(allowed).sort((a,b) => Number(isHelper(b)) - Number(isHelper(a)));
	ctx.save();
	ctx.lineCap = 'round';
	ctx.lineJoin = 'round';
	if (region) {
		ctx.beginPath();
		ctx.rect(region.x, region.y, region.tile, region.tile);
		ctx.clip();
	}
	for (const j of joints) {
		const parent = j.parent && byName.get(j.parent);
		if (!parent || !allowed(parent)) continue;
		const helper = isHelper(j), major = jointPattern.test(j.name);
		const width = helper ? 1 : major ? 2.2 : 1.6;
		ctx.globalAlpha = helper ? 0.65 : 1;
		ctx.setLineDash(helper ? [2,2] : []);
		ctx.beginPath();
		ctx.moveTo(...point(parent));
		ctx.lineTo(...point(j));
		ctx.strokeStyle = '#091214';
		ctx.lineWidth = width + 1.7;
		ctx.stroke();
		ctx.strokeStyle = hue(j);
		ctx.lineWidth = width;
		ctx.stroke();
	}
	ctx.setLineDash([]);
	for (const j of joints) {
		const helper = isHelper(j), bend = bendPattern.test(j.name), finger = digit(j.name);
		const radius = helper ? 1.65 : bend ? 3.5 : finger ? 2.2 : 2.65;
		ctx.globalAlpha = helper ? 0.75 : 1;
		ctx.beginPath();
		ctx.arc(...point(j), radius, 0, Math.PI * 2);
		// Dark centers leave the bend location visible without covering the mesh.
		ctx.fillStyle = bend ? '#101b1d' : hue(j);
		ctx.strokeStyle = bend ? hue(j) : '#132022';
		ctx.lineWidth = bend ? 1.6 : 0.85;
		ctx.fill();
		ctx.stroke();
	}
	ctx.restore();
}
