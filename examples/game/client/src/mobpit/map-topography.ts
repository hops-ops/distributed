import { poolLevel } from './pools.ts';
import { PIT_WORLD, type MobpitPures, type PitRoomContext, type RoomTerrain } from '#mobpit';
import { MARKET } from './coppercross.ts';
import { iceAt, waterLevel, type RoomSurvey, type SoilRoof, type SurfacePool } from './map-survey.ts';

export const MAP_TILE_SIZE = 128;
const HALF = PIT_WORLD.half;

// Printed names from the atlas. These only label sites on its original seed.
// They have no effect on terrain, spawning, climate or where routes lead.
const namedSites = new Map<string, string>([
	['22,-16', 'Meadow Ford'], ['-16,29', 'Reef Garden'], ['4,-17', 'Ember Foundry'],
	['-3,1', 'Storm Road'], ['-12,18', 'Kitchen Garden'], ['6,-8', 'Reedwater Falls'],
	['-9,-16', 'Ice Crossing'], ['10,-7', 'Shell Strand'], ['-18,10', 'Market Street'],
	['7,3', 'The Blue House'], ['-11,-12', 'Squall Reach'], ['-16,16', 'Wild Orchard'],
	['-88,-94', 'Cinder Grove'], ['-6,0', 'Molten Ravine'], ['6,-3', 'Dawn Grove'],
	['6,8', 'Open Channel'], ['-4,1', 'Copper Pass'], ['-9,-11', 'Snowline'],
	['10,-17', 'Frozen Spring'], ['2,-7', 'Wildflower Meadow'],
	['-4,-5', 'Northern Lights'], ['-7,2', 'Glowing Lagoon'], ['0,-10', 'Fallen Star'],
	['-4,11', 'Rippled Dunes'], ['4,-4', 'Crystal Hollow'], ['0,-7', 'Living Stones'],
	// The cards of these worlds and caverns start next door.
	['-3,-1', 'Ink World'], ['-4,-3', 'Neon World'], ['9,-1', 'Crystal Cavern'], ['10,-2', 'Neon Cavern'],
	['-3,-13', 'Basalt Pass'], ['-1,-20', 'Slate Pass'], ['-3,20', 'Sandstone Pass'], ['60,-4', 'Granite Pass'],
	['4,0', 'Old Wood'], ['4,-1', 'Temple Portal'], ['1,-1', 'Mason’s Wall'],
	['2,-2', 'Mason’s Cottage'], [`${MARKET.x},${MARKET.y}`, 'Coppercross'], ['428,-106', 'Kestrel Sound']
]);

export function atlasName({ seed, x, y }: PitRoomContext): string | undefined {
	// The layer of rooms that `portal::temple` sets apart in every world.
	if (Math.floor((x + 200_000) / 400_000) === -1) return 'Fractal Temple';
	return seed === PIT_WORLD.defaultSeed ? namedSites.get(x + ',' + y) : undefined;
}

/** Use the permanent bed, so a tide, storm or freeze cannot rename a place.
 * Coverage describes the view and does not classify the source of the water. */
function landscapeName(biome: number, coverage: number, deepest: number) {
	if (coverage >= 90) return deepest >= 1 ? 'Open Water' : 'Shallows';
	if (coverage >= 40) return deepest >= 1 ? 'Shoreline' : 'Wetlands';
	if (coverage >= 20 && deepest >= 1) return 'Waterfront';
	const land = PIT_WORLD.biomes[biome] ?? 'wilds';
	return land.charAt(0).toUpperCase() + land.slice(1);
}

export function surveyableRoom(x: number, y: number): boolean {
	return Math.max(Math.abs(x), Math.abs(y)) <= PIT_WORLD.maxRoom;
}

export type Survey = Omit<RoomTerrain, 'heights'> & { readonly heights: ArrayLike<number> };
type RGB = readonly [number, number, number];
const groundColors: readonly RGB[] = [
	[102, 116, 109], // highlands
	[139, 124, 82],  // steppe
	[60, 93, 69],    // forest
	[91, 117, 72]    // meadow
];
const deepWater: RGB = [19, 65, 91];
const shallowWater: RGB = [43, 151, 154];
const shore: RGB = [112, 198, 175];
const hole: RGB = [12, 21, 25];
const packedIce: RGB = [167, 207, 218];
const iceLead: RGB = [91, 148, 174];

/** The exact planar triangles used by visibleTerrain and the simulation's
 * bed survey. A cell bordering a missing sample has no visible floor. */
export function surveyPoint(terrain: Survey, x: number, y: number, earth?: RoomSurvey['earth']):
	{ height: number; dx: number; dy: number; cut?: number; dry?: boolean; water?: number; roof?: SoilRoof; above?: SurfacePool } | undefined {
	if (terrain.cell <= 0 || terrain.nx < 2 || terrain.ny < 2) return undefined;
	const u = (x - terrain.minX) / terrain.cell;
	const v = (y - terrain.minY) / terrain.cell;
	if (!(u >= 0 && v >= 0 && u <= terrain.nx - 1 && v <= terrain.ny - 1)) return undefined;
	const i = Math.min(Math.floor(u), terrain.nx - 2), j = Math.min(Math.floor(v), terrain.ny - 2);
	const k = j * terrain.nx + i;
	if (k + terrain.nx + 1 >= terrain.heights.length) return undefined;
	let a = terrain.heights[k]!;
	let b = terrain.heights[k + 1]!;
	let c = terrain.heights[k + terrain.nx]!;
	let d = terrain.heights[k + terrain.nx + 1]!;
	if (a < -100 || b < -100 || c < -100 || d < -100) return undefined;
	const fx = u - i, fy = v - j;
	// The authority and visible bed split the quad from SW to NE. For
	// each pixel only its three incident vertices can seal the water out.
	let cut = 0, dry = false;
	if (earth) {
		const sw = earth.cuts.get(k) ?? 0;
		const se = earth.cuts.get(k + 1) ?? 0;
		const nw = earth.cuts.get(k + terrain.nx) ?? 0;
		const ne = earth.cuts.get(k + terrain.nx + 1) ?? 0;
		const side = fx > fy ? se : nw;
		dry = sw < 0 || ne < 0 || side < 0;
		cut = Math.abs(sw) * (1 - Math.max(fx, fy)) + Math.abs(ne) * Math.min(fx, fy) + Math.abs(side) * Math.abs(fx - fy);
		a = Math.fround(a - Math.fround(Math.abs(sw)));
		b = Math.fround(b - Math.fround(Math.abs(se)));
		c = Math.fround(c - Math.fround(Math.abs(nw)));
		d = Math.fround(d - Math.fround(Math.abs(ne)));
	}
	const east = fx > fy ? b - a : d - c;
	const north = fx > fy ? d - b : c - a;
	const surface = { height: a + east * fx + north * fy, dx: east / terrain.cell, dy: north / terrain.cell };
	const roof = earth?.roofs?.get(k);
	if (earth?.pools?.size) {
		const level = poolLevel(earth.pools, k, terrain.nx, fx, fy, [a, b, c, d]);
		if (level !== undefined) {
			// A finite pool uses the highest supporting deck below its head.
			// Its liquid cannot occupy the passage below that intact rock.
			const support = roof && level !== null && [roof, ...(roof.below ?? [])]
				.find(deck => deck.top > surface.height && deck.top <= level);
			if (support && level !== null) return {
				...surface, cut, dry: true, water: surface.height, roof,
				above: { level, bed: support.top }
			};
			return {
				...surface, cut, dry: level === null, water: level ?? surface.height,
				...(roof && roof.top > surface.height ? { roof } : {})
			};
		}
	}
	if (roof && roof.top > surface.height) return { ...surface, cut, dry: true, roof };
	return cut > 0 || dry ? { ...surface, cut, dry } : surface;
}

const clamp = (n: number) => Math.max(0, Math.min(1, n));
const blend = (a: RGB, b: RGB, f: number): RGB => [
	a[0] + (b[0] - a[0]) * f,
	a[1] + (b[1] - a[1]) * f,
	a[2] + (b[2] - a[2]) * f
];

/** A north-up, uniformly spaced survey of the room's exact visible triangles.
 * The shoreline is the intersection with the same water table as both 3D
 * renderers. Relief and contour strokes come from the measured floor only. */
export function rasterTopography(terrain: Survey, biome: number, size = MAP_TILE_SIZE, live?: RoomSurvey): Uint8ClampedArray<ArrayBuffer> {
	const pixels = new Uint8ClampedArray(size * size * 4);
	const land = groundColors[biome] ?? groundColors[0]!;
	const metre = 2 * HALF / size;
	for (let row = 0; row < size; row++) {
		const y = HALF - (row + 0.5) * metre;
		for (let col = 0; col < size; col++) {
			const x = -HALF + (col + 0.5) * metre;
			const sample = surveyPoint(terrain, x, y, live?.earth);
			let color = hole;
			let light = 1;
			if (sample) {
				const depth = (sample.water ?? (live ? waterLevel(live, x, y) : PIT_WORLD.waterLevel)) - sample.height;
				const slope = Math.hypot(sample.dx, sample.dy);
				if (sample.roof) {
					// The upper surface remains walkable. Hatch the ground over
					// the lower route in gold, leaving any open cut brown.
					const roof = sample.roof;
					const clear = (roof.below?.at(-1) ?? roof).base - sample.height;
					color = sample.above && sample.above.bed === roof.top && sample.above.level > sample.above.bed
						? blend(shallowWater, deepWater, 1 - Math.exp(-(sample.above.level - sample.above.bed) * 2.4))
						: blend(land, [175, 164, 125], clamp(roof.top * 0.19));
					const stripe = (row + col) % 5 < 2;
					const shade: RGB = depth > 0 && !sample.dry || sample.above && sample.above.level > sample.above.bed
						? deepWater : [43, 53, 41];
					color = blend(color, stripe ? [244, 201, 122] : shade, clamp(clear * 0.33));
				} else if (depth > 0 && !sample.dry) {
					// Pale, thin shoreline and depth-dependent teal. Darker basin
					// tones and subtle 25 cm bathymetric contours reveal crossings.
					color = blend(shallowWater, deepWater, 1 - Math.exp(-depth * 2.4));
					color = blend(color, shore, 1 - clamp(depth / 0.10));
					const line = Math.abs(depth - 0.25 * Math.round(depth / 0.25));
					light = 1 - 0.16 * (1 - clamp(line / 0.045)) * clamp(slope * 3) * clamp(depth / 0.25);
					if (live && iceAt(live, x, y)) {
						// The ice survey is a load-bearing cell mask, clipped against
						// the same wet bed as water. Thin fracture leads stay visible.
						const u = (x + HALF) / (2 * HALF) * 8, v = (y + HALF) / (2 * HALF) * 8;
						const edge = Math.min(u % 1, 1 - u % 1, v % 1, 1 - v % 1);
						color = blend(iceLead, packedIce, clamp(edge / 0.055));
						light = 0.92 + 0.08 * clamp(depth / 0.5);
					}
				} else {
					// Northwest-lit relief and 0.5 m contour lines, suppressing
					// outlines on level ground so paths remain clearly legible.
					const facing = (0.82 + 0.41 * sample.dx - 0.39 * sample.dy) / Math.sqrt(1 + slope * slope);
					light = 0.76 + 0.36 * clamp(facing);
					color = blend(land, [175, 164, 125], clamp(Math.max(0, sample.height) * 0.19));
					if (sample.cut) color = blend(color, [139, 80, 49], clamp(sample.cut * 4));
					const contour = Math.abs(sample.height - 0.5 * Math.round(sample.height / 0.5));
					light *= 1 - 0.18 * (1 - clamp(contour / 0.056)) * clamp(slope * 2.5);
				}
			}
			const k = (row * size + col) * 4;
			pixels[k] = Math.round(color[0] * light);
			pixels[k + 1] = Math.round(color[1] * light);
			pixels[k + 2] = Math.round(color[2] * light);
			pixels[k + 3] = 255;
		}
	}
	return pixels;
}

/** Keep the original half-metre samples for depth readings at the pointer.
 * The transferred copy never aliases Wasm memory or the prediction cache. */
export function chartTile(terrain: RoomTerrain, biome: number) {
	return {
		pixels: rasterTopography(terrain, biome),
		biome,
		bed: { ...terrain, heights: new Float32Array(terrain.heights) }
	};
}

/** The atlas and the in-game chart share the same terrain and worker. Only
 * the atlas pays for landmark searches outside the resident rooms. */
export function chartRoom(pures: MobpitPures, job: PitRoomContext, guide = false) {
	const terrain = pures.terrain(job);
	const { biome, open, obstacles, danger, boss, city } = pures.pitRoom(job);
	const tile = chartTile(terrain, biome);
	// Area from cell centres, excluding neighbouring overlap samples and holes.
	let wet = 0, surveyed = 0, deepest = 0;
	for (let y = -HALF + terrain.cell / 2; y < HALF; y += terrain.cell) {
		for (let x = -HALF + terrain.cell / 2; x < HALF; x += terrain.cell) {
			const point = surveyPoint(terrain, x, y);
			if (!point) continue;
			surveyed++;
			const depth = PIT_WORLD.waterLevel - point.height;
			if (depth > 0) wet++;
			deepest = Math.max(deepest, depth);
		}
	}
	const coverage = surveyed ? Math.round(wet * 100 / surveyed) : 0;
	const name = atlasName(job) ?? (city.length ? 'Market Quarter' : landscapeName(biome, coverage, deepest));
	// Pick out the street plan on the atlas. The in-game minimap draws
	// these same walls as vectors over its changing weather raster.
	if (guide) {
		const pixel = (v: number) => Math.round((v + HALF) * MAP_TILE_SIZE / (2 * HALF));
		for (const wall of city) {
			if (wall.base > 0) continue;
			const x = pixel(wall.x0), y = pixel(-wall.y1);
			for (let j = y; j < Math.max(y + 1, pixel(-wall.y0)); j++) {
				for (let i = x; i < Math.max(x + 1, pixel(wall.x1)); i++) {
					tile.pixels.set([236, 191, 120, 255], (j * MAP_TILE_SIZE + i) * 4);
				}
			}
		}
	}
	if (!guide) return { ...tile, name, guide: undefined };
	const { places } = pures.fieldGuide(job);
	return { ...tile, name, guide: { name, biome, open, obstacles, places, coverage, deepest, danger, boss } };
}
export type RoomGuide = NonNullable<ReturnType<typeof chartRoom>['guide']>;
