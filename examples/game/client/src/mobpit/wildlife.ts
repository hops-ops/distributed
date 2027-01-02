// Ambient wildlife. The animals, their motion and the population simulation
// are animaJS (MIT), loaded at run time from the renderer's `fauna/` folder,
// see examples/game/renderer/fauna. This file chooses animals for a room,
// runs the simulation and hands the renderer one bone palette per animal.
//
// animaJS works in a chart with X forward, Y up and Z across. The renderer's
// world is the focus room with y negated, so the chart is (x, up, -y) and a
// palette needs no conversion.
//
// Each client simulates its own animals. The species and their starting
// places come from the room seed and are the same for everybody. Where an
// animal walks afterwards is not shared.

export type FaunaView = {
	faunaModel(
		key: string, level: number, bones: number, positions: Float32Array, normals: Float32Array, colors: Float32Array,
		indices: Uint32Array, joints: Uint16Array, weights: Float32Array, surface: Float32Array,
		/** Two for each vertex of a textured model, with its decoded picture. The renderer closes it. */
		uvs: Float32Array, coat: unknown,
		/** The kind of coat that repeats over `uvs`, registered before. Empty without. */
		tiles: string
	): void;
	/** A kind of coat: two square RGBA pictures, its strands in grey and their normals. */
	faunaCoat(kind: string, pigment: Uint8Array, relief: Uint8Array): void;
	faunaSpawn(key: string): number;
	faunaPose(id: number, level: number, palette: Float32Array): boolean;
	faunaRemove(id: number): void;
	faunaClear(): void;
	/** `[floor, water]` heights at a room-local point. NaN where there is none. */
	faunaGround(x: number, y: number): Float32Array;
};

type Vec = { x: number; y: number; z: number };
type Matrix = { elements: ArrayLike<number> };
type Attribute = { array: ArrayLike<number> & { BYTES_PER_ELEMENT?: number }; itemSize: number; normalized?: boolean };
type Part = {
	part: string;
	copies: number;
	pivot: Vec;
	geo: { attributes: Record<string, Attribute | undefined>; index: { array: ArrayLike<number> } | null };
	mat: {
		roughness?: number; metalness?: number; transparent?: boolean;
		/** A groomed coat: its kind, its two tiles and how far the second tilts the light. */
		name?: string; map?: Tile | null; normalMap?: Tile | null; normalScale?: { x: number }; roughnessMap?: unknown;
	};
};
type Tile = { image: { data: Uint8Array } };
/** One level of an animaJS model. The near level links the far one. */
/** `foot` is the height of the soles under the body's origin, a negative number. */
export type Model = { key: string; span: number; foot: number; anchors: { skin?: number }; parts: Part[]; distant?: Model };
export type Pose = {
	position: Vec;
	contact?: Vec;
	scale?: number;
	aspect?: number;
	visible?: boolean;
	skin?: Matrix[];
	transforms?: Record<string, Matrix | Matrix[] | null | undefined>;
};
/** Unit body axes of a placed animal. */
export type Axes = { forward: Vec; up: Vec; across: Vec };

const NEAR = 0;
const FAR = 1;
const opaque = (part: Part): boolean => !part.mat.transparent;

/** A near level with animaJS's close detail, where it has any for the animal.
 * Strands of fur or feather join the coat's own vertices and joints, so they
 * cost no draw. A skin is groomed too: it gets tiles of strands to repeat
 * over it. A bird's tiles cover some of its parts, and one material draws
 * them all, so it gets the strands alone. `grow` is animaJS's `addCloseDetail`. */
export function fur(grow: (level: Model, options: { coat: boolean }) => { close?: Model }, level: Model): Model {
	const close = grow(level, { coat: (level.anchors.skin ?? 0) > 0 }).close;
	if (!close) return level;
	// A groomed coat keeps its roughness in a ramp for each vertex, which
	// the renderer's material has not. The skin's own stays.
	close.parts.forEach((part, i) => {
		if (part.mat.roughnessMap) part.mat.roughness = level.parts[i]!.mat.roughness;
	});
	return { ...level, parts: close.parts };
}

/** Bones of a level: the skin's joints, then one for each rigid part copy. */
export function bones(level: Model): number {
	const joints = level.anchors.skin ?? 0;
	return level.parts.reduce((sum, part, i) => sum + (joints && i === 0 ? 0 : part.copies), joints);
}

/** A level as one skinned mesh. A rigid part becomes a bone of its own, so a
 * bird with fifteen parts is one draw like a deer with one coat. */
export function mesh(level: Model) {
	const joints = level.anchors.skin ?? 0;
	const drawn = level.parts.map((part, i) => ({ part, skinned: joints > 0 && i === 0 })).filter(({ part }) => opaque(part));
	const count = (part: Part): number => part.geo.attributes.position!.array.length / 3;
	const vertices = drawn.reduce((sum, { part, skinned }) => sum + count(part) * (skinned ? 1 : part.copies), 0);
	const triangles = drawn.reduce((sum, { part, skinned }) => sum + (part.geo.index?.array.length ?? count(part) * 3) * (skinned ? 1 : part.copies), 0);
	const mapped = drawn.some(({ part }) => part.geo.attributes.uv);
	const coat = level.parts[0]?.mat;
	const tiled = !!(coat?.map && coat.normalMap);
	// One material draws the whole animal.
	if (tiled && drawn.length > 1) throw new TypeError(`${level.key} has tiles on one part of ${drawn.length}`);
	const out = {
		bones: bones(level),
		positions: new Float32Array(vertices * 3),
		normals: new Float32Array(vertices * 3),
		colors: new Float32Array(vertices * 3),
		indices: new Uint32Array(triangles),
		joints: new Uint16Array(vertices * 4),
		weights: new Float32Array(vertices * 4),
		/** Roughness, metalness and the relief of a tiled coat. */
		surface: new Float32Array([coat?.roughness ?? 0.8, coat?.metalness ?? 0, tiled ? coat!.normalScale?.x ?? 1 : 0]),
		/** Empty for a model without a picture or tiles. */
		uvs: new Float32Array(mapped ? vertices * 2 : 0),
		/** The coat that repeats over `uvs`. A textured model has a picture instead. */
		tiles: tiled ? { kind: coat!.name ?? 'coat', pigment: coat!.map!.image.data, relief: coat!.normalMap!.image.data } : undefined
	};
	let vertex = 0;
	let index = 0;
	let bone = joints;
	level.parts.forEach((part, i) => {
		const skinned = joints > 0 && i === 0;
		const copies = skinned ? 1 : part.copies;
		if (!opaque(part)) {
			if (!skinned) bone += copies;
			return;
		}
		const { position, normal, color, skinIndex, skinWeight, uv } = part.geo.attributes;
		// glTF may store them as fractions of the largest integer.
		const unit = uv?.normalized ? 1 / (2 ** (8 * (uv.array.BYTES_PER_ELEMENT ?? 4)) - 1) : 1;
		if (!position || !normal || !color || (skinned && (!skinIndex || !skinWeight))) throw new TypeError(`${level.key}/${part.part} lacks an attribute`);
		const n = count(part);
		for (let copy = 0; copy < copies; copy++) {
			out.positions.set(position.array, vertex * 3);
			out.normals.set(normal.array, vertex * 3);
			// Membranes carry alpha. Opaque parts use three channels.
			for (let v = 0; v < n; v++) for (let c = 0; c < 3; c++) out.colors[(vertex + v) * 3 + c] = color.array[v * color.itemSize + c]!;
			if (uv) for (let k = 0; k < n * 2; k++) out.uvs[vertex * 2 + k] = uv.array[k]! * unit;
			if (skinned) {
				out.joints.set(skinIndex!.array, vertex * 4);
				out.weights.set(skinWeight!.array, vertex * 4);
			} else {
				for (let v = 0; v < n; v++) {
					out.joints[(vertex + v) * 4] = bone;
					out.weights[(vertex + v) * 4] = 1;
				}
				bone++;
			}
			const source = part.geo.index?.array;
			for (let k = 0; k < (source?.length ?? n); k++) out.indices[index++] = vertex + (source ? source[k]! : k);
			vertex += n;
		}
	});
	return out;
}

/** `out[at..at+16] = placement * local`, both affine and column-major. */
function place(out: Float32Array, at: number, p: Float32Array, m: ArrayLike<number>): void {
	for (let c = 0; c < 4; c++) {
		const [x, y, z] = [m[c * 4]!, m[c * 4 + 1]!, m[c * 4 + 2]!];
		for (let r = 0; r < 3; r++) out[at + c * 4 + r] = p[r]! * x + p[4 + r]! * y + p[8 + r]! * z + (c === 3 ? p[12 + r]! : 0);
		out[at + c * 4 + 3] = c === 3 ? 1 : 0;
	}
}

/** Where an animal stands: its body, the middle of its soles, how far the
 * ground rises in a metre to its right, and how high its legs reach. */
export type Stance = { position: Vec; sole: Vec; rise: number; legs: number };
const stance: Stance = { position: { x: 0, y: 0, z: 0 }, sole: { x: 0, y: 0, z: 0 }, rise: 0, legs: 0 };

/** animaJS lays an animal's body against the ground, so across a slope it
 * leans like a post. A real one keeps its back level from side to side.
 * This turns `axes` upright about the middle of the soles. The animal
 * still tips with the ground along its length. `foot` is the model's. A
 * climber and a bat on a ceiling keep the pose they have. `axes` come
 * without the bank of a bird in a turn, which is put on last: over a slope
 * a bird rolls by its bank alone, in the air and as it lands. */
export function upright(axes: Axes, pose: Pose & { bank?: number }, foot: number): Stance {
	const { forward, up, across } = axes;
	const { position, sole } = stance;
	const under = foot * (pose.scale ?? 1);
	stance.legs = -under * 0.75;
	stance.rise = 0;
	[sole.x, sole.y, sole.z] = [pose.position.x + up.x * under, pose.position.y + up.y * under, pose.position.z + up.z * under];
	[position.x, position.y, position.z] = [pose.position.x, pose.position.y, pose.position.z];
	if (up.y > 0.6) {
		const level = Math.hypot(forward.x * forward.y, 1 - forward.y * forward.y, forward.z * forward.y);
		[up.x, up.y, up.z] = [-forward.x * forward.y / level, (1 - forward.y * forward.y) / level, -forward.z * forward.y / level];
		// The old across lies in the ground. The new one is level.
		const along = [across.x, across.y, across.z] as const;
		[across.x, across.y, across.z] = [forward.y * up.z - forward.z * up.y, forward.z * up.x - forward.x * up.z, forward.x * up.y - forward.y * up.x];
		stance.rise = (along[0] * up.x + along[1] * up.y + along[2] * up.z) / (along[0] * across.x + along[1] * across.y + along[2] * across.z);
		[position.x, position.y, position.z] = [sole.x - up.x * under, sole.y - up.y * under, sole.z - up.z * under];
	}
	if (pose.bank) {
		// As animaJS's `orient` banks: about `forward`, the body where it is.
		const [c, s] = [Math.cos(pose.bank), Math.sin(pose.bank)];
		const [x, y, z] = [up.x, up.y, up.z];
		[up.x, up.y, up.z] = [x * c + across.x * s, y * c + across.y * s, z * c + across.z * s];
		[across.x, across.y, across.z] = [across.x * c - x * s, across.y * c - y * s, across.z * c - z * s];
	}
	return stance;
}

/** Where the vertices of each bone of a mesh lie at rest: `[x, y, z]` a
 * bone, by their weights. NaN for a bone without any. */
export function centres({ bones: count, positions, joints, weights }: { bones: number; positions: Float32Array; joints: Uint16Array; weights: Float32Array }): Float32Array {
	const out = new Float32Array(count * 3);
	const total = new Float32Array(count);
	for (let k = 0; k < joints.length; k++) {
		const [bone, weight, vertex] = [joints[k]!, weights[k]!, k >> 2];
		for (let c = 0; c < 3; c++) out[bone * 3 + c]! += positions[vertex * 3 + c]! * weight;
		total[bone]! += weight;
	}
	return out.map((sum, k) => sum / total[Math.floor(k / 3)]!);
}

/** The legs take up the slope that `upright` took from the body. Each bone
 * of a `palette` moves up or down with the ground under it: all the way in
 * the lower half of the legs, less above and not at all over them. So a leg
 * down the slope reaches further, and an animal that lies down lies on the
 * slope. `rest` is the `centres` of the mesh. */
export function settle(out: Float32Array, rest: Float32Array, axes: Axes, { sole, rise, legs }: Stance): void {
	if (!rise) return;
	const { up, across } = axes;
	for (let at = 0, bone = 0; at < out.length; at += 16, bone += 3) {
		const [x, y, z] = [rest[bone]!, rest[bone + 1]!, rest[bone + 2]!];
		// A hidden part is all zeros. A bone without vertices is NaN.
		const dx = out[at]! * x + out[at + 4]! * y + out[at + 8]! * z + out[at + 12]! - sole.x * out[at + 15]!;
		const dy = out[at + 1]! * x + out[at + 5]! * y + out[at + 9]! * z + out[at + 13]! - sole.y * out[at + 15]!;
		const dz = out[at + 2]! * x + out[at + 6]! * y + out[at + 10]! * z + out[at + 14]! - sole.z * out[at + 15]!;
		const share = Math.min(2 - 2 * (dx * up.x + dy * up.y + dz * up.z) / legs, 1) * out[at + 15]!;
		if (!(share > 0)) continue;
		const lift = (dx * across.x + dy * across.y + dz * across.z) * rise * share;
		out[at + 12]! += up.x * lift;
		out[at + 13]! += up.y * lift;
		out[at + 14]! += up.z * lift;
	}
}

const placement = new Float32Array(16);
const identity = new Float32Array([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]);
const translation = identity.slice();

/** World matrices of every bone of `level`, as animaJS's own drawing layer
 * composes them. A hidden part collapses to a point. */
export function palette(out: Float32Array, level: Model, pose: Pose, axes: Axes, at: Vec = pose.position): void {
	const height = pose.scale ?? 1;
	const length = height * (pose.aspect ?? 1);
	const { forward, up, across } = axes;
	placement.set([forward.x * length, forward.y * length, forward.z * length, 0, up.x * height, up.y * height, up.z * height, 0, across.x * height, across.y * height, across.z * height, 0]);
	const lift = pose.contact;
	placement[12] = at.x - (lift ? forward.x * lift.x + up.x * lift.y + across.x * lift.z : 0);
	placement[13] = at.y - (lift ? forward.y * lift.x + up.y * lift.y + across.y * lift.z : 0);
	placement[14] = at.z - (lift ? forward.z * lift.x + up.z * lift.y + across.z * lift.z : 0);
	const joints = level.anchors.skin ?? 0;
	out.fill(0);
	for (let i = 0; i < joints; i++) place(out, i * 16, placement, pose.skin?.[i]?.elements ?? identity);
	let bone = joints;
	level.parts.forEach((part, i) => {
		if (joints && i === 0) return;
		const transform = pose.transforms?.[part.part];
		for (let copy = 0; copy < part.copies; copy++, bone++) {
			if (transform === null) continue;
			if (transform === undefined) {
				translation.set([part.pivot.x, part.pivot.y, part.pivot.z], 12);
				place(out, bone * 16, placement, translation);
			} else if (!Array.isArray(transform)) {
				if (copy === 0) place(out, bone * 16, placement, (transform as Matrix).elements);
			} else if (transform[copy]) {
				place(out, bone * 16, placement, transform[copy]!.elements);
			}
		}
	});
}

/** The game's clock and sky. A `year` of 0 is the start of spring. */
export type Conditions = { hour: number; year: number; weather: string };
type Climate = { hour: number; month: number; weather: 'sun' | 'cloud' | 'rain' };
export type Site = Climate & { biome: string; nearWater: boolean };

/** The hour, month and weather as animaJS counts them. */
export function climate({ hour, year, weather }: Conditions): Climate {
	return {
		hour: ((hour % 24) + 24) % 24,
		month: ((2 + Math.floor((((year % 1) + 1) % 1) * 12)) % 12) + 1,
		weather: /rain|storm|drizzle|snow/.test(weather) ? 'rain' : /cloud|fog|overcast/.test(weather) ? 'cloud' : 'sun'
	};
}

/** The animaJS habitat of a room. `pick` in [0, 1) varies the open country,
 * which is where the farm animals live. */
export function site(room: { biome: number; city: boolean; wet: number; pick: number }, conditions: Conditions): Site {
	// Mob Pit's biomes are highlands, steppe, forest and meadow.
	const open = room.biome === 1 ? ['farmland', 'meadow'] : ['meadow', 'hedgerow', 'farmland', 'garden'];
	const biome = room.city ? 'town' : room.wet > 0.45 ? 'pond' : room.biome === 0 ? 'alpine' : room.biome === 2 ? 'woodland' : open[Math.floor(room.pick * open.length)]!;
	return { biome, nearWater: room.wet > 0.03, ...climate(conditions) };
}

/** Every animaJS habitat `site` can name. */
const HABITATS = ['woodland', 'meadow', 'hedgerow', 'farmland', 'garden', 'alpine', 'pond', 'town'];

/** A small repeatable generator (mulberry32). */
export function dice(seed: number): () => number {
	let state = seed >>> 0;
	return () => {
		state = (state + 0x6d2b79f5) >>> 0;
		let t = state;
		t = Math.imul(t ^ (t >>> 15), t | 1);
		t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
		return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
	};
}

export const roomSeed = (seed: number, x: number, y: number): number => (Math.imul(seed ^ 0x9e3779b9, 0x85ebca6b) ^ Math.imul(x, 0xc2b2ae35) ^ Math.imul(y, 0x27d4eb2f)) >>> 0;

type Species = { kind: string; motion: string };
// What a room holds of each guild: how many species, and how many animals of
// each. Grazers come in herds, a hunter alone.
const GUILDS: [name: string, species: [number, number], animals: [number, number]][] = [
	['grazer', [1, 2], [2, 4]],
	['hunter', [0, 1], [1, 1]],
	['small', [1, 2], [1, 3]],
	['bird', [2, 3], [1, 3]],
	['creeper', [0, 1], [1, 2]]
];

function guild({ kind, motion }: Species): string | undefined {
	if (kind === 'bird') return 'bird';
	if (kind === 'reptile' || kind === 'amphibian' || kind === 'mollusc') return 'creeper';
	if (kind !== 'mammal') return undefined;
	return motion === 'hoof' ? 'grazer' : motion === 'stride' || motion === 'prowl' ? 'hunter' : 'small';
}

/** The animals of a room: a few species of each guild among `keys`, the
 * species animaJS finds active at the site. `young` names the young of a
 * mother. They never appear alone. Half the mothers bring one. A guild takes
 * its `favoured` species first. */
export function cast(
	seed: number, keys: readonly string[], species: Record<string, Species | undefined>, young: Record<string, string | undefined> = {},
	favoured: (key: string) => boolean = () => false
): { key: string; count: number; young?: string }[] {
	const random = dice(seed);
	const between = ([low, high]: [number, number]): number => low + Math.floor(random() * (high - low + 1));
	const orphans = new Set(Object.values(young));
	return GUILDS.flatMap(([name, kinds, animals]) => {
		const pool = keys.filter((key) => species[key] && guild(species[key]) === name && !orphans.has(key));
		return Array.from({ length: Math.min(between(kinds), pool.length) }, () => {
			const best = pool.filter(favoured);
			const from = best.length ? best : pool;
			const key = from[Math.floor(random() * from.length)]!;
			pool.splice(pool.indexOf(key), 1);
			return { key, count: between(animals), ...(young[key] && random() < 0.5 ? { young: young[key] } : {}) };
		});
	});
}

/** Metres of water that count as deep. */
const WADE = 0.25;
/** Metres animals keep from the walls. */
const EDGE = 1.5;
/** Players walk up slopes of 37 degrees, and so do animals. Metres a metre. */
const STEEP = 0.75;

/** Floor and water heights of a room on a half-metre grid. */
export function terrain(size: number, sample: (x: number, y: number) => ArrayLike<number>) {
	const half = size / 2;
	const side = size * 2 + 1;
	const floor = new Float32Array(side * side);
	const level = new Float32Array(side * side);
	const solid = new Uint8Array(side * side);
	/** Sample one row again. Players dig, and water rises and freezes. */
	function row(j: number): void {
		for (let i = 0; i < side; i++) {
			const at = j * side + i;
			const [ground, water] = sample(i / 2 - half, j / 2 - half) as [number, number];
			solid[at] = Number.isFinite(ground) ? 1 : 0;
			// A hole takes the height beside it, so its rim stays level.
			floor[at] = solid[at] ? ground : i ? floor[at - 1]! : j ? floor[at - side]! : 0;
			level[at] = Number.isFinite(water) ? Math.max(water, floor[at]!) : floor[at]!;
		}
	}
	for (let j = 0; j < side; j++) row(j);
	const wet = level.reduce((count, water, at) => count + (water - floor[at]! > WADE ? 1 : 0), 0);
	const node = (value: number): number => Math.min(Math.max(Math.round((value + half) * 2), 0), side - 1);
	const blend = (grid: Float32Array, x: number, y: number): number => {
		const u = Math.min(Math.max((x + half) * 2, 0), side - 1);
		const v = Math.min(Math.max((y + half) * 2, 0), side - 1);
		const [i, j] = [Math.min(Math.floor(u), side - 2), Math.min(Math.floor(v), side - 2)];
		const [a, b] = [u - i, v - j];
		const at = j * side + i;
		return (grid[at]! * (1 - a) + grid[at + 1]! * a) * (1 - b) + (grid[at + side]! * (1 - a) + grid[at + side + 1]! * a) * b;
	};
	return {
		rows: side,
		row,
		/** Share of the room under deep water when it was first sampled. */
		wet: wet / floor.length,
		/** Whether there is a floor here at all. */
		solid: (x: number, y: number): boolean => solid[node(y) * side + node(x)] === 1,
		floor: (x: number, y: number): number => blend(floor, x, y),
		/** The water surface, or the floor where it is dry. */
		water: (x: number, y: number): number => blend(level, x, y),
		depth: (x: number, y: number): number => blend(level, x, y) - blend(floor, x, y),
		/** The steepest floor within `reach` of a point, in metres a metre. */
		steep: (x: number, y: number, reach: number): number => {
			const cell = (value: number): number => Math.min(Math.max(Math.floor((value + half) * 2), 0), side - 2);
			let most = 0;
			for (let j = cell(y - reach); j <= cell(y + reach); j++) {
				for (let i = cell(x - reach); i <= cell(x + reach); i++) {
					const at = j * side + i;
					const [a, b, c, d] = [floor[at]!, floor[at + 1]!, floor[at + side]!, floor[at + side + 1]!];
					// Cells are half a metre wide. The steeper edge counts each way.
					most = Math.max(most, 2 * Math.hypot(Math.max(Math.abs(b - a), Math.abs(d - c)), Math.max(Math.abs(c - a), Math.abs(d - b))));
				}
			}
			return most;
		}
	};
}

export type Room = {
	seed: number;
	x: number;
	y: number;
	/** Side of the square room in metres. Local coordinates are centred. */
	size: number;
	biome: number;
	city: boolean;
	/** Trees, boulders and columns. */
	obstacles: readonly { x: number; y: number; r: number }[];
};
export type Observer = { id: string; x: number; y: number };
type Actor = { id: string; key: string; x: number; z: number; removed?: boolean; state?: string; gy?: number; patch?: unknown; aloft?: unknown };
type World = {
	actors: Actor[];
	/** Seconds stepped, and those waiting for the next whole tick. */
	elapsed: number;
	/** Where an actor is between its last two steps, written into `out`. */
	interpolate(id: string, out: object): unknown;
	step(dt: number, context: { eye?: Vec; players?: { id: string; x: number; z: number; radius: number; noise: number }[] }): number;
	setSite(site: Climate): void;
};
type Runtime = {
	species: Record<string, Species | undefined>;
	/** `coat` is the size of a textured species' picture. */
	shipped: Record<string, { coat?: number } | undefined>;
	profiles: Record<string, { water?: boolean; juvenile?: boolean; mother?: string; adultMale?: string; adultFemale?: string; aloft?: boolean } | undefined>;
	library(near: unknown, far?: unknown): Map<string, Model>;
	surface(options: { height(x: number, z: number): number; epsilon?: number }): unknown;
	orient(out: Axes, up: Vec, forward: Vec, bank?: number, pitch?: number): Axes;
	frame(): Axes;
	select(site: Site): string[];
	world(options: object): World;
	sampler(options: { world: World; actor: Actor; model: Model; ground: unknown; water: unknown }): (seconds: number) => (Pose & { up: Vec; forward: Vec; bank?: number; pitch?: number }) | null;
	parse(glb: ArrayBuffer): Promise<unknown>;
	fur(level: Model): Model;
};

export type Read = (url: string) => Promise<ArrayBuffer>;
const download: Read = async (url) => {
	const response = await fetch(url);
	if (!response.ok) throw new Error(`${url} returned HTTP ${response.status}`);
	return response.arrayBuffer();
};
/** A coat picture as the renderer takes it: colours as stored, alpha apart. */
const decode = (jpeg: ArrayBuffer): Promise<unknown> =>
	createImageBitmap(new Blob([jpeg], { type: 'image/jpeg' }), { colorSpaceConversion: 'none', premultiplyAlpha: 'none' });
/** Models ship gzipped. */
const unzip = (bytes: ArrayBuffer): Promise<ArrayBuffer> =>
	new Response(new Blob([bytes]).stream().pipeThrough(new DecompressionStream('gzip'))).arrayBuffer();

async function runtime(root: string, read: Read): Promise<Runtime> {
	const load = (path: string) => import(/* @vite-ignore */ root + path);
	const [anima, world, motion, ecology, frame, detail, loader, index] = await Promise.all([
		load('anima/index.js'), load('anima/wildlife.js'), load('anima/wildlife-motion.js'), load('anima/ecology.js'),
		load('anima/frame.js'), load('anima/detail.js'), load('three/loaders/GLTFLoader.js'), read(root + 'index.json')
	]);
	return {
		species: anima.animalSpecies,
		shipped: JSON.parse(new TextDecoder().decode(index)).species,
		profiles: world.wildlifeProfiles,
		library: anima.animalLibrary,
		surface: anima.makeSurface,
		orient: frame.orient,
		frame: frame.makeFrame,
		select: ecology.selectAnimals,
		world: world.createWildlife,
		sampler: motion.makeWildlifePose,
		parse: (glb) => new loader.GLTFLoader().parseAsync(glb, ''),
		fur: (level) => fur(detail.addCloseDetail, level)
	};
}

// Near meshes have about fifty thousand triangles with their strands. Only
// the closest few animals use them, and only inside this many body spans.
const NEAR_SPANS = 8;
/** Seconds in a step of animaJS. */
const TICK = 1 / 30;
const NEAR_ANIMALS = 6;
const LIMIT = 24;
/** Milliseconds before a failed near model is asked for again. */
const RETRY = 10_000;

/** Where to look for a finished floor, in room sizes from the centre. */
const PROBES = [[0, 0], [0.25, 0.25], [-0.25, 0.25], [0.25, -0.25], [-0.25, -0.25]] as const;

/** `between` is the actor as it is drawn: where it is between its steps. */
type Animal = { actor: Actor; between: Actor; id: number; level: Model; sample: ReturnType<Runtime['sampler']>; shown: number; up: number; lean: number; pitch: number };
type Stage = { key: string; world: World; animals: Animal[]; climate: string; land: ReturnType<typeof terrain>; ground(level: Model): unknown; water: unknown };

/** Wildlife for the focus room. `frame` is called once per rendered frame.
 * `only` replaces the animals a room would choose with two of each species
 * named, to look at them. */
export function wildlife(root: string, { read = download, picture = decode, only }: { read?: Read; picture?: typeof decode; only?: readonly string[] } = {}) {
	const base = root.replace(/\/?$/, '/');
	const ready = runtime(base, read);
	// The folder is optional. Without it the rooms stay as they were.
	ready.catch((error) => console.warn('Wildlife is unavailable.', error));
	let live: Runtime | undefined;
	void ready.then((value) => (live = value), () => {});
	const loading = new Map<string, Promise<Model>>();
	// The best level that has arrived for each species.
	const models = new Map<string, Model>();
	const refining = new Map<string, () => Promise<void>>();
	const registered = new WeakMap<FaunaView, Set<string>>();
	const rest = new WeakMap<Model, Float32Array>();
	/** Where the bones of a level lie at rest. A near level brings a far one
	 * of its own, which the renderer already has under the same name. */
	const lie = (level: Model): Float32Array => rest.get(level) ?? rest.set(level, centres(mesh(level))).get(level)!;
	// The pictures of textured species as downloaded, and decoded for one
	// renderer. A renderer closes the ones it took, so each has its own.
	const coats = new Map<string, ArrayBuffer>();
	const decoded = new WeakMap<FaunaView, Map<string, unknown>>();
	let stage: Stage | undefined;
	let entering: string | undefined;
	let visit = 0;
	let mounted: FaunaView | undefined;
	let tick = 0;
	const palettes = new Map<number, Float32Array>();
	const buffer = (count: number): Float32Array => palettes.get(count) ?? palettes.set(count, new Float32Array(count * 16)).get(count)!;
	const empty = new Float32Array(0);
	let axes: Axes | undefined;

	/** The far level of a species, about 24 kB. */
	function model(run: Runtime, key: string): Promise<Model> {
		let found = loading.get(key);
		if (!found) {
			found = read(`${base}glb/${key}-far.glbz`).then(unzip).then(run.parse).then((coarse) => {
				const level = run.library(coarse).get(key)!;
				models.set(key, level);
				refining.set(key, async () => {
					const [fine, coat] = await Promise.all([read(`${base}glb/${key}.glbz`).then(unzip).then(run.parse), run.shipped[key]?.coat ? read(`${base}glb/${key}.jpg`) : undefined]);
					if (coat) coats.set(key, coat);
					models.set(key, run.fur(run.library(fine, coarse).get(key)!));
				});
				return level;
			});
			loading.set(key, found);
			// A failed download is tried again on the next visit.
			found.catch(() => loading.delete(key));
		}
		return found;
	}

	/** Fetch the near level of a species, about 450 kB, once somebody is close.
	 * A textured one is 1.2 MB with its picture. */
	function refine(key: string): void {
		const load = refining.get(key);
		if (!load) return;
		refining.delete(key);
		void load().catch((error) => {
			console.warn(`No near model for ${key}.`, error);
			setTimeout(() => refining.set(key, load), RETRY);
		});
	}

	/** Whether `view` can draw the near level of a species. Starts decoding
	 * its picture if it has one. The far level is drawn until then. */
	function dressed(view: FaunaView, key: string): boolean {
		const jpeg = coats.get(key);
		if (!jpeg) return true;
		const mine = decoded.get(view) ?? decoded.set(view, new Map()).get(view)!;
		if (!mine.has(key)) {
			mine.set(key, undefined);
			void Promise.resolve(jpeg).then(picture).then((image) => mine.set(key, image), (error) => console.warn(`No coat for ${key}.`, error));
		}
		return mine.get(key) !== undefined;
	}

	function register(view: FaunaView, level: Model, index: number): void {
		const seen = registered.get(view) ?? registered.set(view, new Set()).get(view)!;
		const name = `${level.key}/${index}`;
		if (seen.has(name)) return;
		seen.add(name);
		const m = mesh(level);
		rest.set(level, centres(m));
		const coat = m.tiles && `coat ${m.tiles.kind}`;
		if (coat && !seen.has(coat)) {
			seen.add(coat);
			view.faunaCoat(m.tiles!.kind, m.tiles!.pigment, m.tiles!.relief);
		}
		view.faunaModel(level.key, index, m.bones, m.positions, m.normals, m.colors, m.indices, m.joints, m.weights, m.surface, m.uvs, m.uvs.length && !m.tiles ? decoded.get(view)?.get(level.key) : undefined, m.tiles?.kind ?? '');
	}

	async function enter(run: Runtime, view: FaunaView, room: Room, conditions: Conditions, key: string, players: readonly Observer[], current: () => boolean): Promise<void> {
		const half = room.size / 2;
		const land = terrain(room.size, (x, y) => view.faunaGround(x, y));
		const random = dice(roomSeed(room.seed, room.x, room.y));
		let here = site({ biome: room.biome, city: room.city, wet: land.wet, pick: random() }, conditions);
		if (only) {
			// A species away from its habitat walks off. Take the one most of them share.
			const at = (biome: string): number => run.select({ ...here, biome }).filter((name) => only.includes(name)).length;
			here = { ...here, biome: [here.biome, ...HABITATS].reduce((best, biome) => (at(biome) > at(best) ? biome : best)) };
		}
		const active = run.select(here).filter((name) => run.shipped[name]);
		const young = Object.fromEntries(Object.entries(run.profiles).flatMap(([name, profile]) => (profile?.juvenile && profile.mother && run.shipped[name] ? [[profile.mother, name]] : [])));
		// The textured species look best, so a room shows them where they live.
		const textured = (name: string): boolean => !!(run.shipped[name]?.coat || run.shipped[young[name] ?? '']?.coat);
		const chosen = only?.filter((name) => run.shipped[name]).map((name) => ({ key: name, count: 2, young: undefined }))
			?? cast(roomSeed(room.seed, room.x, room.y) ^ 0x51ed, active, run.species, young, textured);
		const levels = new Map<string, Model>();
		// What is young grows up while somebody watches, and is another species then.
		const grown = (name: string): string[] => [run.profiles[name]?.adultMale, run.profiles[name]?.adultFemale].filter((adult) => adult !== undefined && run.shipped[adult] !== undefined) as string[];
		const names = chosen.flatMap((c) => [c.key, ...(c.young ? [c.young] : [])]);
		await Promise.all([...new Set(names.flatMap((name) => [name, ...grown(name)]))].map((name) =>
			model(run, name).then((level) => levels.set(name, level), (error) => console.warn(`No model for ${name}.`, error))));
		// The player may have walked on, or back in, while the models came in.
		if (!current()) return;

		const swims = (name = ''): boolean => !!run.profiles[name]?.water;
		// An animal wades to half the length of its legs. Only swimmers go deeper.
		const wade = (name = ''): number => -(levels.get(name)?.foot ?? 0) / 2;
		// animaJS sets each foot on the ground under it. With a cliff under the
		// body the feet are metres apart in height and the animal is drawn out.
		const reach = (name = ''): number => (levels.get(name)?.span ?? 0) / 2;
		const walkable = (x: number, z: number, subject?: { key?: string }): boolean =>
			Math.abs(x) < half - EDGE && Math.abs(z) < half - EDGE && land.solid(x, -z) &&
			// A swimmer floats over any bed. On its feet an animal keeps off the steep.
			(land.depth(x, -z) > wade(subject?.key) ? swims(subject?.key) : land.steep(x, -z, reach(subject?.key)) <= STEEP) &&
			// Nothing enters a tree.
			!room.obstacles.some((o) => Math.hypot(o.x - x, o.y + z) < o.r + 0.4);
		const animals: { id: string; key: string; x: number; z: number; heading: number; leader?: string }[] = [];
		for (const [herd, { key: name, count, young: child }] of chosen.entries()) {
			if (!levels.has(name)) continue;
			// Each herd has its own dice, so one herd's place never moves another's.
			const random = dice(roomSeed(room.seed, room.x, room.y) ^ Math.imul(herd + 1, 0x9e3779b1));
			const spots = Array.from({ length: 40 }, () => [(random() - 0.5) * (room.size - 8), (random() - 0.5) * (room.size - 8)] as const)
				// Waterfowl start afloat where the room has water.
				.filter(([x, z]) => (!swims(name) || !land.wet || land.depth(x, -z) > WADE) && walkable(x, z, { key: name }));
			// A herd starts together, away from where the players stand if it can.
			const centre = spots.find(([x, z]) => players.every((p) => Math.hypot(p.x - x, -p.y - z) > 7)) ?? spots[0];
			if (!centre) continue;
			const mother = `${name}/0`;
			for (const member of [...Array<string>(count).fill(name), ...(child && levels.has(child) ? [child] : [])]) {
				for (let attempt = 0; attempt < 12 && animals.length < LIMIT; attempt++) {
					const [x, z] = [centre[0] + (random() - 0.5) * 5, centre[1] + (random() - 0.5) * 5];
					if (!walkable(x, z, { key: member })) continue;
					const id = member === name ? `${name}/${animals.filter((a) => a.key === name).length}` : `${member}/0`;
					animals.push({ id, key: member, x, z, heading: random() * Math.PI * 2, ...(member !== name && animals.some((a) => a.id === mother) ? { leader: mother } : {}) });
					break;
				}
			}
		}
		const world = run.world({
			seed: roomSeed(room.seed, room.x, room.y), limit: LIMIT, site: here, animals, walkable,
			bounds: { minX: EDGE - half, maxX: half - EDGE, minZ: EDGE - half, maxZ: half - EDGE },
			// Nothing walks in through a wall. A room keeps the animals it starts with.
			immigration: 1e9, calm: 0.5,
			// animaJS steps an animal 7 m from everybody ten times a second and
			// one 26 m away twice, and it jumps when it is woken between two such
			// steps. A room is in sight from end to end: all step at the full rate.
			near: 2 * room.size, far: 2 * room.size
		});
		// A standing animal takes the slope of the ground between its feet,
		// not of the half metre under its middle.
		const ground = (level: Model): unknown => run.surface({ height: (x, z) => land.floor(x, -z), epsilon: level.span / 5 });
		const water = run.surface({ height: (x, z) => land.water(x, -z) });
		view.faunaClear();
		stage = {
			key, world, land, ground, water, climate: JSON.stringify({ ...climate(conditions), hour: Math.floor(here.hour) }),
			animals: world.actors.map((actor) => {
				const level = levels.get(actor.key)!;
				const between = Object.create(actor) as Actor;
				return { actor, between, level, id: view.faunaSpawn(actor.key), sample: run.sampler({ world, actor: between, model: level, ground: ground(level), water }), shown: -1, up: 0, lean: 0, pitch: 0 };
			})
		};
	}

	return {
		/** The animals of the room and where they are in it, for tests. `lean` and
		 * `pitch` are how far the right side and the nose point up, as sines. */
		animals: (): { key: string; x: number; y: number; up: number; lean: number; pitch: number; drawn: boolean }[] =>
			stage?.animals.map(({ actor, shown, up, lean, pitch }) => ({ key: actor.key, x: actor.x, y: -actor.z, up, lean, pitch, drawn: shown >= 0 })) ?? [],
		/** `room` undefined empties the stage. Observers are room-local. */
		frame(view: FaunaView, room: Room | undefined, conditions: Conditions, dt: number, eye: Observer | undefined, observers: readonly Observer[]): void {
			const run = live;
			if (!run) return;
			const key = room ? `${room.seed}/${room.x}/${room.y}` : undefined;
			// A remounted renderer has none of the animals.
			if (view !== mounted) entering = stage = undefined;
			mounted = view;
			if (key !== entering) {
				if (stage || entering) view.faunaClear();
				entering = stage = undefined;
				// The renderer may still be building the room.
				if (room && key && PROBES.some(([x, y]) => Number.isFinite(view.faunaGround(x * room.size, y * room.size)[0]))) {
					entering = key;
					const mine = ++visit;
					void enter(run, view, room, conditions, key, observers, () => mine === visit && entering === key && view === mounted).catch((error) => console.warn('Wildlife could not enter the room.', error));
				}
			}
			if (!stage || stage.key !== key) return;
			// Animals wake, shelter and sleep by the hour, the month and the rain.
			const now = climate(conditions);
			const changed = JSON.stringify({ ...now, hour: Math.floor(now.hour) });
			if (changed !== stage.climate) {
				stage.climate = changed;
				stage.world.setSite(now);
			}
			stage.world.step(Math.min(dt, 0.1), {
				eye: eye && { x: eye.x, y: 1.6, z: -eye.y },
				players: observers.map((o) => ({ id: o.id, x: o.x, z: -o.y, radius: 0.4, noise: 0.8 }))
			});
			// A bird that fled watches from the perch it fled to. A room names no
			// perches, and animaJS brings only its small birds down without one: a
			// grouse or a pigeon would watch from where it stopped in the air. It
			// lands. A bird that lives on the wing stays up.
			for (const { actor } of stage.animals)
				if (actor.state === 'watch' && actor.patch == null && !actor.aloft && actor.gy! > 0 && !run.profiles[actor.key]?.aloft) actor.gy = 0;
			tick++;
			stage.land.row(tick % stage.land.rows);
			axes ??= run.frame();
			const distance = (animal: Animal): number => (eye ? Math.hypot(animal.actor.x - eye.x, animal.actor.z + eye.y) : 0);
			const near = new Set(stage.animals.filter((animal) => distance(animal) < NEAR_SPANS * animal.level.span).sort((a, b) => distance(a) - distance(b)).slice(0, NEAR_ANIMALS));
			for (const animal of stage.animals) {
				// The near level arrived, or it grew up. Its sampler starts from the actor's state.
				const arrived = models.get(animal.actor.key) ?? animal.level;
				if (arrived !== animal.level) {
					if (arrived.key !== animal.level.key) {
						view.faunaRemove(animal.id);
						animal.id = view.faunaSpawn(arrived.key);
					}
					animal.level = arrived;
					animal.sample = run.sampler({ world: stage.world, actor: animal.between, model: arrived, ground: stage.ground(arrived), water: stage.water });
				}
				// animaJS steps thirty times a second. Drawn at its last step an
				// animal would move in jumps, so it is drawn on its way there, one
				// tick behind, as animaJS's own layer draws it.
				const pose = animal.actor.removed || !stage.world.interpolate(animal.actor.id, animal.between) ? null : animal.sample(Math.max(0, stage.world.elapsed - TICK));
				if (!pose || pose.visible === false) {
					if (animal.shown >= 0) view.faunaPose(animal.id, FAR, empty);
					animal.shown = -1;
					continue;
				}
				if (near.has(animal)) refine(animal.actor.key);
				const fine = animal.level.distant && near.has(animal) && dressed(view, animal.actor.key);
				const level = fine ? animal.level : animal.level.distant ?? animal.level;
				register(view, level, fine ? NEAR : FAR);
				const out = buffer(bones(level));
				const stood = upright(run.orient(axes, pose.up, pose.forward, 0, pose.pitch), pose, level.foot);
				palette(out, level, pose, axes, stood.position);
				settle(out, lie(level), axes, stood);
				animal.up = pose.position.y;
				animal.lean = axes.across.y;
				animal.pitch = axes.forward.y;
				animal.shown = view.faunaPose(animal.id, fine ? NEAR : FAR, out) ? tick : -1;
			}
		}
	};
}
