/** Mutable Babylon geometry lives outside the worker's immutable room cache. */
import { PIT_WORLD, type EarthSurvey, type RoomTerrain, type TunnelOrbit, type TunnelView } from '#mobpit';
import type { ArcRotateCamera } from '@babylonjs/core/Cameras/arcRotateCamera.js';
import { Vector3 } from '@babylonjs/core/Maths/math.vector.js';
import { Mesh } from '@babylonjs/core/Meshes/mesh.js';
import { VertexData } from '@babylonjs/core/Meshes/mesh.vertexData.js';
import type { TransformNode } from '@babylonjs/core/Meshes/transformNode.js';
import type { Material } from '@babylonjs/core/Materials/material.js';
import type { FallbackWater } from './fallback-water.ts';
import { visibleTerrain } from './presentation.ts';
import { poolLevels, poolLevel, type PoolLevels } from './pools.ts';
import { surveyPoint } from './map-topography.ts';

type Surface = ReturnType<typeof visibleTerrain>;

function samePosts(before: PoolLevels, after: PoolLevels) {
	for (const post of before.keys()) if (!after.has(post)) return false;
	return true;
}

/** Apply absolute samples once to the original grid. A dry hollow clips
 * water at the bank, matching DryCuts::water_bed in the simulation. */
export function excavation(original: RoomTerrain, survey: EarthSurvey, pools: PoolLevels = new Map()) {
	const { layers, layer, roofs, shelves } = survey;
	const tiles = new Map<number, Array<typeof roofs[number]>>();
	for (const tile of roofs) {
		const stack = tiles.get(tile.post);
		if (stack) stack.push(tile);
		else tiles.set(tile.post, [tile]);
	}
	if (!layers.length) return { bed: original, shore: original, tiles, layer };
	const heights = original.heights.map((h, i) =>
		h < -100 ? h : Math.fround(h - Math.fround(layer * Math.abs(layers[i]!))));
	const bed = { ...original, heights };
	const shore = !shelves.length && !layers.some(d => d < 0) ? bed : {
		...bed,
		heights: heights.map((h, i) => {
			if (layers[i]! < 0 && !pools.has(i)) return 0;
			// A pond can sit on the roof of a dry gallery. Keep the
			// clipping surface on that roof while the floor stays below.
			const top = shelves[2 * i + 1];
			if (top) return Math.fround(h + Math.fround(layer * top));
			return h;
		})
	};
	return { bed, shore, tiles, layer };
}

/** Closed faces in Babylon's left-handed winding. Adjacent cells share
 * the solid part of their wall, leaving just the exposed step at each end. */
export function roofGeometry({ bed, tiles, layer }: ReturnType<typeof excavation>, surface: Surface) {
	const positions: number[] = [], indices: number[] = [], colors: number[] = [];
	const turf: number[] = [];
	const { cell, nx } = bed;
	const face = (depth: number, shelter: number, ...corners: number[]) => {
		const first = positions.length / 3;
		positions.push(...corners);
		indices.push(first, first + 1, first + 2, first, first + 2, first + 3);
		for (let i = 0; i < 4; i++) colors.push(depth, shelter, 0, 1);
	};
	for (const [k, stack] of tiles) for (const tile of stack) {
		const x = bed.minX + k % nx * cell, y = bed.minY + Math.floor(k / nx) * cell;
		// Apron tiles occlude boundary walls but the neighbouring chunk
		// owns their geometry and vertex indices.
		if (x < -PIT_WORLD.half || y < -PIT_WORLD.half || x >= PIT_WORLD.half || y >= PIT_WORLD.half) continue;
		const lo = tile.base, hi = tile.top;
		const depth = tile.quarters * layer / 4;
		if (depth === 0) {
			// The road is still there. Copy the four original terrain UVs
			// and pigments onto the upper deck in the existing soil draw.
			const first = surface.positions.length / 3;
			for (const post of [k, k + 1, k + nx + 1, k + nx]) {
				const i = surface.vertex(post);
				turf.push(i);
				surface.positions.push(surface.positions[3 * i]!, hi, surface.positions[3 * i + 2]!);
				surface.uvs.push(surface.uvs[2 * i]!, surface.uvs[2 * i + 1]!);
			}
			surface.indices.push(first, first + 1, first + 2, first, first + 2, first + 3);
		} else {
			face(depth, 0, x, hi, y, x + cell, hi, y, x + cell, hi, y + cell, x, hi, y + cell);
		}
		face(depth + hi - lo, 1, x, lo, y, x, lo, y + cell, x + cell, lo, y + cell, x + cell, lo, y);
		for (const [dx, dy] of [[1, 0], [0, 1], [-1, 0], [0, -1]] as const) {
			const a = x + 0.5 * cell * (1 + dx - dy), b = y + 0.5 * cell * (1 + dy + dx);
			const c = a + dy * cell, d = b - dx * cell;
			const edge = (bottom: number, top: number) => {
				if (top > bottom) face(depth + hi - bottom, top < hi ? 1 : 0.25, a, bottom, b, a, top, b, c, top, d, c, bottom, d);
			};
			let ceiling = hi;
			for (const other of tiles.get(k + dx + dy * nx) ?? []) {
				if (other.base >= ceiling || other.top <= lo) continue;
				edge(Math.max(lo, other.top), ceiling);
				ceiling = Math.min(ceiling, other.base);
			}
			edge(lo, ceiling);
		}
	}
	return { positions, colors, indices, turf };
}

/** Partition the original triangles. No coplanar overlay and no stretched
 * grass on vertical walls. Leave the full bed available for water clipping. */
export function splitBanks(surface: Surface, slab: ReturnType<typeof excavation>, survey: EarthSurvey) {
	const { bed, tiles } = slab;
	const { positions, indices } = surface;
	const bank = { positions: [] as number[], indices: [] as number[], colors: [] as number[] };
	const grid: number[] = [];
	const source = surface.post;
	const used = new Map<number, number>();
	const vertex = (i: number) => {
		const old = used.get(i);
		if (old !== undefined) return old;
		const k = source(i), h = positions[i * 3 + 1]!;
		const count = survey.layers[k]!;
		const covered = tiles.has(k) || tiles.has(k - 1) || tiles.has(k - bed.nx) || tiles.has(k - bed.nx - 1);
		const id = used.size;
		used.set(i, id);
		bank.positions.push(positions[i * 3]!, h, positions[i * 3 + 2]!);
		bank.colors.push(Math.abs(count) * survey.layer, covered ? 1 : 0, count > 0 && h < PIT_WORLD.waterLevel ? 1 : 0, 1);
		return id;
	};
	for (let i = 0; i < indices.length; i += 3) {
		const a = indices[i]!, b = indices[i + 1]!, c = indices[i + 2]!;
		if (survey.layers[source(a)] || survey.layers[source(b)] || survey.layers[source(c)])
			bank.indices.push(vertex(a), vertex(b), vertex(c));
		else grid.push(a, b, c);
	}
	return { grid, bank };
}

function sameShelves(a: Uint8Array, b: Uint8Array): boolean {
	return a === b || (a.length === b.length && a.every((s, i) => s === b[i]));
}

function sameSurface(a: EarthSurvey, b: EarthSurvey): boolean {
	return a.layer === b.layer && a.layers.length === b.layers.length && a.roofs.length === b.roofs.length &&
		sameShelves(a.shelves, b.shelves) &&
		a.layers.every((d, i) => d === b.layers[i]) && a.roofs.every((r, i) => {
			const t = b.roofs[i]!;
			return r.post === t.post && r.base === t.base && r.top === t.top && r.quarters === t.quarters;
		});
}

/** A dry post only affects the clipped shoreline if it shares a triangle
 * with a wet one. Check both ends of a cut for flooding or drainage.
 * The grid and the diagonal in visibleTerrain never change during play. */
export function changesWater(before: RoomTerrain, after: RoomTerrain): boolean {
	const { heights: old, nx } = before;
	const level = PIT_WORLD.waterLevel;
	const wet = (i: number) => old[i]! < level && old[i]! >= -100;
	for (let i = 0; i < old.length; i++) {
		if (old[i] === after.heights[i]) continue;
		// A newly submerged neighbour will itself be visited in this loop.
		if (after.heights[i]! < level || wet(i) || wet(i - nx) || wet(i + nx)) return true;
		const x = i % nx;
		if (x > 0 && (wet(i - 1) || wet(i - nx - 1))) return true;
		if (x + 1 < nx && (wet(i + 1) || wet(i + nx + 1))) return true;
	}
	return false;
}

const empty: EarthSurvey = { layer: 0, layers: [], shelves: new Uint8Array(), roofs: [], next: 0 };

/** The chunk's transform owns all the meshes. A new excavation replaces
 * the bed, the clipped water and the shell as a unit before the next draw. */
export class FallbackGround {
	readonly #mesh: Mesh;
	readonly original: RoomTerrain;
	readonly #water: FallbackWater;
	readonly #room: readonly [number, number];
	readonly #rock: Material;
	readonly #key: string;
	#waterMesh?: Mesh;
	#pools: PoolLevels = new Map();
	#bank?: Mesh;
	#roof?: Mesh;
	#turf: number[] = [];
	#pigment?: Float32Array;
	#survey = empty;
	#slab: ReturnType<typeof excavation>;
	cuts?: Uint8Array;

	constructor(key: string, room: readonly [number, number], root: TransformNode, original: RoomTerrain,
		material: Material | null, rock: Material, water: FallbackWater) {
		this.original = original;
		this.#room = room;
		this.#water = water;
		this.#rock = rock;
		this.#key = key;
		this.#slab = excavation(original, empty);
		this.#mesh = new Mesh(`${key}-terrain`, root.getScene());
		this.#mesh.parent = root;
		this.#mesh.material = material;
		this.#mesh.isPickable = false;
		this.#build();
	}

	get bed() { return this.#slab.bed; }

	get gridSize() { return this.#mesh.getTotalVertices() - this.#turf.length; }

	dress(pigment: Float32Array, material: Material) {
		this.#pigment = pigment;
		this.#mesh.material = material;
		this.#mesh.receiveShadows = true;
		this.#applyPigment();
	}

	#applyPigment() {
		const base = this.#pigment;
		if (!base) return;
		const colors = this.#turf.length ? new Float32Array(base.length + this.#turf.length * 4) : base;
		if (colors !== base) {
			colors.set(base);
			this.#turf.forEach((v, i) => colors.set(base.subarray(v * 4, v * 4 + 4), base.length + 4 * i));
		}
		this.#mesh.setVerticesData('color', colors);
	}

	recut(cuts: Uint8Array, survey: EarthSurvey, pools: Uint8Array) {
		// A vehicle can change just the track prefix in the same packet.
		if (sameSurface(this.#survey, survey)) {
			this.wet(pools);
			return false;
		}
		this.cuts = survey.layers.length ? cuts : undefined;
		this.#survey = survey;
		const previous = this.#slab.shore;
		const active = this.#pools.size > 0;
		this.#pools = poolLevels(pools, this.original.heights.length);
		this.#slab = excavation(this.original, survey, this.#pools);
		this.#build(active || this.#pools.size > 0 || changesWater(previous, this.#slab.shore));
		return true;
	}

	wet(bytes: Uint8Array, readShelves?: (cuts: Uint8Array) => Uint8Array) {
		const before = this.#pools;
		const levels = poolLevels(bytes, this.original.heights.length);
		this.#pools = levels;
		// A pool can change floors under an intact deck without an edit.
		// Only a room with low slabs needs the predictor's support sample.
		const shelves = this.cuts && this.#survey.shelves.length && readShelves
			? readShelves(this.cuts) : this.#survey.shelves;
		const moved = !sameShelves(this.#survey.shelves, shelves);
		if (moved) this.#survey = { ...this.#survey, shelves };
		if (moved || before.size !== levels.size || !samePosts(before, levels)) {
			this.#slab = excavation(this.original, this.#survey, levels);
			this.#buildWater(visibleTerrain(this.#slab.shore));
		} else if (this.#waterMesh) this.#water.fill(this.#waterMesh, levels);
	}

	get altered() { return this.cuts !== undefined || this.#pools.size > 0; }

	waterLevel(x: number, y: number, z: number) {
		const { minX, minY, nx, cell } = this.original;
		const u = (x - minX) / cell, v = (y - minY) / cell;
		const post = Math.round(u) + Math.round(v) * nx;
		const base = this.#survey.shelves[2 * post];
		if (base && z < this.bed.heights[post]! + this.#survey.layer * base) return -Infinity;
		const i = Math.floor(u), j = Math.floor(v);
		const k = i + j * nx;
		const bed = this.#slab.shore.heights;
		const local = poolLevel(this.#pools, k, nx, u - i, v - j, [bed[k]!, bed[k+1]!, bed[k+nx]!, bed[k+nx+1]!]);
		if (local !== undefined) return local ?? -Infinity;
		const shore = surveyPoint(this.#slab.shore, x, y);
		return shore && shore.height < PIT_WORLD.waterLevel ? PIT_WORLD.waterLevel : -Infinity;
	}

	#buildWater(surface: Surface) {
		this.#waterMesh?.dispose();
		this.#waterMesh = this.#water.mesh(`${this.#key}-water`, surface, this.#room, this.#pools);
		if (this.#waterMesh) this.#waterMesh.parent = this.#mesh.parent;
	}

	#build(updateWater = true) {
		const { bed, shore, tiles } = this.#slab;
		const surface = visibleTerrain(bed);
		type Rock = ReturnType<typeof splitBanks>['bank'];
		const fill = (target: Mesh, geometry: Surface | Rock) => {
			const data = new VertexData();
			data.positions = geometry.positions;
			data.indices = geometry.indices;
			if ('uvs' in geometry) data.uvs = geometry.uvs;
			if ('colors' in geometry) data.colors = geometry.colors;
			const normals: number[] = [];
			VertexData.ComputeNormals(geometry.positions, geometry.indices, normals);
			data.normals = normals;
			data.applyToMesh(target);
		};
		if (updateWater) this.#buildWater(shore === bed ? surface : visibleTerrain(shore));
		const rock = (name: string, geometry: Rock) => {
			const mesh = new Mesh(`${this.#key}-${name}`, this.#mesh.getScene());
			fill(mesh, geometry);
			mesh.isPickable = false;
			mesh.material = this.#rock;
			mesh.parent = this.#mesh.parent;
			return mesh;
		};
		this.#roof?.dispose();
		this.#roof = undefined;
		this.#turf = [];
		this.#bank?.dispose();
		this.#bank = undefined;
		if (this.#survey.layers.length) {
			const { grid, bank } = splitBanks(surface, this.#slab, this.#survey);
			surface.indices = grid;
			if (bank.indices.length) this.#bank = rock('bank', bank);
		}
		if (tiles.size) {
			const shell = roofGeometry(this.#slab, surface);
			this.#turf = shell.turf;
			this.#roof = rock('roof', shell);
		}
		fill(this.#mesh, surface);
		this.#applyPigment();
	}

	/** Suppress splash effects on a sealed bed or on the road above it. */
	waterBed(x: number, y: number, feet: number) {
		const tile = this.#tile(x, y)?.find(t => feet > t.base);
		if (tile) return tile.top;
		return surveyPoint(this.#slab.shore, x, y)?.height ?? NaN;
	}

	#tile(x: number, y: number) {
		const { minX, minY, cell, nx, ny } = this.original;
		const i = Math.floor((x - minX) / cell), j = Math.floor((y - minY) / cell);
		if (i < 0 || i >= nx - 1 || j < 0 || j >= ny - 1) return;
		return this.#slab.tiles.get(i + j * nx);
	}

	blocked(x: number, y: number, z: number, radius: number) {
		return this.#tile(x, y)?.some(tile => z + radius > tile.base && z - radius < tile.top) ||
			z - radius < (surveyPoint(this.bed, x, y)?.height ?? -Infinity);
	}

	get covered() { return this.#slab.tiles.size > 0; }

	chart() {
		const { layers, layer, roofs } = this.#survey;
		const earth: [number, number][] = [];
		layers.forEach((d, i) => { if (d) earth.push([i, Math.fround(layer * d)]); });
		return {
			x: this.#room[0], y: this.#room[1], earth,
			roofs: roofs.map(tile => [tile.post, tile.base, tile.top]),
			pools: Array.from(this.#pools),
			levels: Array(4).fill(PIT_WORLD.waterLevel), ice: '0'.repeat(64)
		};
	}
}

/** Apply the fitted lens after the orbit controls run. Restore the user's
 * radius and pitch after rendering so mouse and stick input never inherit
 * a wall's constraints. First person uses its own camera. */
export function tunnelCamera(camera: ArcRotateCamera, fit: (q: TunnelOrbit) => TunnelView | undefined,
	clearSight: (eye: Vector3, target: Vector3) => () => void) {
	const scene = camera.getScene();
	let focus: Pick<TunnelOrbit, 'room' | 'x' | 'y' | 'z'> | undefined;
	let restore: (() => void) | undefined;
	scene.onBeforeRenderObservable.add(() => {
		if (!focus || scene.activeCamera !== camera) return;
		const { alpha, beta, radius, minZ, target, fov } = camera;
		const flat = radius * Math.sin(beta);
		const v = fit({ ...focus, dx: flat * Math.cos(alpha), dy: flat * Math.sin(alpha),
			dz: radius * Math.cos(beta), aspect: scene.getEngine().getAspectRatio(camera) });
		if (!v) return;
		const body = new Vector3(focus.x, focus.z, focus.y);
		const look = body.add(new Vector3(v.shiftX, v.shiftZ, v.shiftY));
		const reveal = clearSight(look.add(new Vector3(v.dx, v.dz, v.dy)), body);
		restore = () => {
			reveal();
			camera.setTarget(target, false, false, true);
			camera.minZ = minZ;
			camera.alpha = alpha;
			camera.beta = beta;
			camera.radius = radius;
			camera.fov = fov;
		};
		camera.setTarget(look, false, false, true);
		camera.minZ = 0.05;
		camera.beta = Math.atan2(Math.hypot(v.dx, v.dy), v.dz);
		camera.radius = Math.hypot(v.dx, v.dy, v.dz);
		camera.fov = 0.93;
	});
	scene.onAfterRenderObservable.add(() => { restore?.(); restore = undefined; });
	return (next: typeof focus) => { focus = next; };
}
