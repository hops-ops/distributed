import { ShaderMaterial } from '@babylonjs/core/Materials/shaderMaterial.js';
import { Vector3 } from '@babylonjs/core/Maths/math.vector.js';
import { Mesh } from '@babylonjs/core/Meshes/mesh.js';
import { VertexData } from '@babylonjs/core/Meshes/mesh.vertexData.js';
import type { Scene } from '@babylonjs/core/scene.js';
import type { FallbackHabitat } from './fallback-habitats.ts';
import type { PoolLevels } from './pools.ts';
import { panorama } from './fallback-panorama.ts';

/** The collision floor triangles are already cropped to the owning room and omit holes. */
export type TerrainSurface = { positions: readonly number[]; indices: readonly number[]; uvs: readonly number[]; post?(i: number): number };
type Room = readonly [number, number];

const PHASE_ROOMS = 32;
/** World direction toward the light shared by terrain shadows and reflected sun. */
export const HABITAT_SUN = [-0.32, 0.72, 0.61] as const;
const MAX_CONTACTS = 12;
const CONTACT_LIFETIME = 3.2;
const PLAYER_RADIUS = 0.34;
const wrap = (value: number, period: number) => ((value % period) + period) % period;
const phase = (room: number, local: number, half: number) => wrap(room, PHASE_ROOMS) + (local + half) / (2 * half);

export type WaterWalkerSample = {
	room: Room;
	x: number;
	y: number;
	depth: number;
	lift: number;
};
type TimedSample = WaterWalkerSample & { time: number };
type PoolVertices = Map<number, { post?: number; adjacent: Set<number> }>;
type Contact = { x: number; y: number; born: number; strength: number; vx: number; vy: number; radius: number };

/** Presentation-only analogue of the native water Walker. The player keeps
 * one gait across authority handoffs, including the negative phase wrap. */
export class WaterWalker {
	private previous?: TimedSample;
	private stride = 0;
	private lastContact = -Infinity;
	private side = 1;

	observe(sample: WaterWalkerSample | undefined, time: number, half: number): Contact | undefined {
		const previous = this.previous;
		this.previous = sample && { ...sample, time };
		if (!sample || !previous) {
			this.stride = 0;
			return;
		}
		const size = 2 * half;
		// Use adjacent-room displacement to reject even a teleport of exactly
		// 32 rooms, which would otherwise be invisible on the periodic lattice.
		const dx = (sample.room[0] - previous.room[0]) * size + sample.x - previous.x;
		const dy = (sample.room[1] - previous.room[1]) * size + sample.y - previous.y;
		const travel = Math.hypot(dx, dy);
		const elapsed = time - previous.time;
		if (!(elapsed > 0 && elapsed <= 0.35 && travel <= 1.25)) {
			this.stride = 0;
			return;
		}
		const wet = (s: WaterWalkerSample) => s.depth > 0.018 && s.lift <= 0.19 && s.lift <= s.depth + 0.025;
		if (!wet(sample)) {
			this.stride = 0;
			return;
		}
		const entering = !wet(previous);
		if (entering) this.stride = 0;
		this.stride += travel;
		const landing = entering && previous.lift > 0.19 && previous.lift > sample.lift;
		if (!landing && !(entering && travel > 0.022) &&
			(travel < 0.001 || this.stride < PLAYER_RADIUS * 0.87 + 0.12 || time - this.lastContact < 0.11)) return;
		this.stride = 0;
		this.lastContact = time;
		this.side *= -1;
		const speed = Math.min(7, travel / elapsed);
		const ux = travel > 0.001 ? dx / travel : 0;
		const uy = travel > 0.001 ? dy / travel : 0;
		const offset = PLAYER_RADIUS * 0.35 * this.side;
		const strength = Math.min(2.4, 0.42 + sample.depth * 1.23 + speed * 0.105 + (landing ? 0.46 : 0));
		return {
			x: wrap(phase(sample.room[0], sample.x, half) * size - uy * offset, size * PHASE_ROOMS),
			y: wrap(phase(sample.room[1], sample.y, half) * size + ux * offset, size * PHASE_ROOMS),
			born: time, strength, vx: ux * speed, vy: uy * speed, radius: PLAYER_RADIUS * 0.79 + 0.09
		};
	}
}

/** Clip each authoritative terrain triangle against the physical water table.
 * Shore intersections lie on the exact same edges as the rendered ground. */
export function waterGeometry(surface: TerrainSurface, room: Room, level: number, half: number, pools?: PoolLevels) {
	const controls: PoolVertices = new Map();
	const active = (i: number) => pools?.has(surface.post?.(i) ?? i);
	const positions: number[] = [];
	const indices: number[] = [];
	const uvs: number[] = [];
	const colors: number[] = [];
	const count = surface.positions.length / 3;
	const owned = new Int32Array(count).fill(-1);
	const shoreline = new Map<number, number>();
	const depth = (index: number) => level - surface.positions[index * 3 + 1]!;
	const point = (x: number, y: number, d: number) => {
		const index = positions.length / 3;
		positions.push(x, level, y);
		uvs.push(phase(room[0], x, half), phase(room[1], y, half));
		colors.push(d, 0, 0, 1);
		return index;
	};
	const wet = (i: number, d: number) => {
		if (owned[i]! >= 0) return owned[i]!;
		const index = point(surface.positions[3 * i]!, surface.positions[3 * i + 2]!, d);
		owned[i] = index;
		return index;
	};
	const edge = (i: number, j: number) => {
		// Canonical endpoint order makes adjacent triangles share the very same vertex.
		const a = Math.min(i, j), b = Math.max(i, j);
		const key = a * count + b;
		const existing = shoreline.get(key);
		if (existing !== undefined) return existing;
		const da = depth(a), db = depth(b);
		if (da === 0) return wet(a, 0);
		if (db === 0) return wet(b, 0);
		const t = da / (da - db);
		const x = surface.positions[3 * a]!;
		const y = surface.positions[3 * a + 2]!;
		const index = point(x + t * (surface.positions[3 * b]! - x), y + t * (surface.positions[3 * b + 2]! - y), 0);
		shoreline.set(key, index);
		return index;
	};
	for (let i = 0; i < surface.indices.length; i += 3) {
		const triangle = [surface.indices[i]!, surface.indices[i + 1]!, surface.indices[i + 2]!];
		const d = triangle.map(depth);
		// Retain the whole triangle for a moving shoreline. The shader
		// clips it against the local bed without another mesh upload.
		if (pools?.size && triangle.some(active)) {
			const vertices = triangle.map((v, j) => wet(v, d[j]!));
			indices.push(...vertices);
			// Extend the surface into the high bank. Leaving that vertex
			// at datum would pull a deep pool up the side of the crater.
			for (const [j, v] of triangle.entries()) {
				if (!active(v) && d[j]! > 0) continue;
				const vertex = vertices[j]!;
				const control = controls.get(vertex) ?? { adjacent: new Set<number>() };
				if (active(v)) control.post = surface.post?.(v) ?? v;
				for (const n of triangle) {
					if (n !== v && active(n)) control.adjacent.add(surface.post?.(n) ?? n);
				}
				controls.set(vertex, control);
			}
			continue;
		}
		if (d.every((v) => v <= 0)) continue;
		const polygon: number[] = [];
		const add = (index: number) => { if (polygon[polygon.length - 1] !== index) polygon.push(index); };
		for (let n = 0; n < 3; n++) {
			const next = (n + 1) % 3;
			if (d[n]! > 0) add(wet(triangle[n]!, d[n]!));
			if ((d[n]! > 0) !== (d[next]! > 0)) add(edge(triangle[n]!, triangle[next]!));
		}
		if (polygon[0] === polygon[polygon.length - 1]) polygon.pop();
		for (let n = 1; n + 1 < polygon.length; n++) {
			indices.push(polygon[0]!, polygon[n]!, polygon[n + 1]!);
		}
	}
	return { positions, indices, uvs, colors, controls };
}

const vertex = /* glsl */ `
precision highp float;
attribute vec3 position;
attribute vec2 uv;
attribute vec4 color;
uniform mat4 world;
uniform mat4 worldViewProjection;
uniform float flowTime;
varying vec2 roomUV;
varying vec3 worldPoint;
varying float depth;
varying float rush;
void main(void) {
	float age = flowTime - color.a;
	float offset = mix(color.g, color.b, clamp(age * 10.0, 0.0, 1.0));
	rush = smoothstep(0.003, 0.065, abs(color.g - color.b)) * (1.0 - smoothstep(0.1, 0.5, age));
	vec3 p = position + vec3(0.0, offset, 0.0);
	worldPoint = (world * vec4(p, 1.0)).xyz;
	roomUV = uv;
	depth = color.r + offset;
	gl_Position = worldViewProjection * vec4(p, 1.0);
}`;

const fragment = /* glsl */ `
precision highp float;
varying vec2 roomUV;
varying vec3 worldPoint;
varying float depth;
varying float rush;
uniform float seconds;
uniform float wind;
uniform float rain;
uniform float daylight;
uniform vec3 eye;
uniform vec3 horizon;
uniform float fogNear;
uniform float fogFar;
uniform float roomSize;
uniform int contactCount;
uniform vec4 contacts[${MAX_CONTACTS}]; // phase metres, age, strength
uniform vec4 momentum[${MAX_CONTACTS}]; // horizontal velocity, radius, unused
#ifdef WATER_SKY
${panorama}
#endif
#ifdef SPECTRAL_WATER
uniform sampler2D seaA;
uniform sampler2D seaB;
uniform float bandSize;
uniform vec4 bandPeriods;
uniform vec4 bandGains;
uniform float seaMix;
// As in the Rust packer, every tile includes the two wrapped neighbours.
// Wrap the lookup after interpolation in room coordinates, even at -1 -> 0.
vec4 sampleBand(vec2 metres, float period, float band, float gain) {
	vec2 texel = fract(metres / period) * (bandSize - 2.0) + 1.5;
	vec2 uv = (texel / bandSize + vec2(0.0, band)) * vec2(1.0, 0.25);
	vec4 frame = mix(texture2D(seaA, uv), texture2D(seaB, uv), seaMix);
	return vec4((frame.xyz * 255.0 - 128.0) / (255.0 * gain), frame.w);
}
#endif
void main(void) {
	float t = seconds;
	vec2 site = roomUV * 6.28318530718;
	vec2 point = roomUV * roomSize;
	// Distinct, integer wave vectors retain the same phase at wrapped room cuts.
	float a = dot(site, vec2(9.0, 5.0)) - 2.2 * t;
	float b = dot(site, vec2(-5.0, 17.0)) + 1.7 * t;
	float c = dot(site, vec2(29.0, -18.0)) - 3.9 * t;
	float dist = length(eye - worldPoint);
	float detail = 1.0 - smoothstep(15.0, 52.0, dist);
	float ripple = 0.035 + 0.035 * wind;
	vec2 slope = ripple * vec2(cos(a) + 0.5 * cos(b) + 0.18 * cos(c) * detail,
		0.7 * sin(b) - 0.42 * cos(a) + 0.16 * sin(c) * detail);
	float compression = 0.0;
	float froth = 0.0;
#ifdef SPECTRAL_WATER
	vec4 swell = sampleBand(point, bandPeriods.x, 0.0, bandGains.x);
	vec4 waves = sampleBand(point, bandPeriods.y, 1.0, bandGains.y);
	vec4 shortSea = sampleBand(point, bandPeriods.z, 2.0, bandGains.z);
	vec4 capillary = sampleBand(point, bandPeriods.w, 3.0, bandGains.w);
	float fine = (1.0 - smoothstep(9.0, 27.0, dist)) * detail;
	vec2 gradient = swell.xy + waves.xy + shortSea.xy * detail + capillary.xy * fine * 0.76;
	slope = 0.26 * slope - gradient * mix(0.43, 1.0, smoothstep(0.0, 0.26, depth));
	compression = 1.0 - (1.0 - swell.z) * (1.0 - waves.z) * (1.0 - shortSea.z * detail);
	froth = swell.w + waves.w + shortSea.w * detail + capillary.w * fine * 0.37;
#endif
	float wetFade = smoothstep(0.0, 0.06, depth) * detail;
	// Same sheared spill front as inlet() in the WebGPU water material.
	float spill = 0.;
	if (rush * wetFade > 0.) {
		vec2 curl = sin(vec2(dot(site, vec2(31., -11.)) + 1.6*t, dot(site, vec2(8., 19.)) - 1.3*t));
		vec2 wave = vec2(dot(site, vec2(72., 39.)) - 7.*t, dot(site, vec2(-35., 94.)) + 4.*t);
		vec2 movement = sin(wave + 2.36*curl + 1.18*curl.yx);
		float seam = abs(movement.x + .72*movement.y + .42*curl.y);
		spill = (1.-smoothstep(.04, .58, seam)) * (.44 + .27*curl.x + .23*movement.y);
		slope += rush * wetFade * .095 * movement;
	}
	float wakeFoam = 0.0;
	float wakeHeight = 0.0;
	if (contactCount > 0 && detail > 0.0) {
		float period = roomSize * 32.0;
		for (int i = 0; i < ${MAX_CONTACTS}; ++i) {
			if (i >= contactCount) break;
			vec4 event = contacts[i];
			float age = event.z;
			vec2 d = point - event.xy;
			d -= period * floor(d / period + 0.5);
			float front = age * 2.5;
			// A compact envelope avoids evaluating distant contacts.
			float reach = front + 2.0;
			if (dot(d, d) > reach * reach) continue;
			vec2 velocity = momentum[i].xy;
			d -= velocity * (0.043 * age / (age + 0.18));
			vec2 metric = d - velocity * (0.29 * dot(d, velocity) / (8.0 + dot(velocity, velocity)));
			float distance = sqrt(max(dot(d, metric), 0.0001));
			float r = distance - front;
			float fade = smoothstep(0.0, 0.05, age) * (1.0 - smoothstep(2.4, 3.2, age));
			float envelope = event.w * fade * exp(-age * 1.98 - r * r * 3.0);
			float wave = r * 12.0;
			float crest = cos(wave);
			wakeHeight += envelope * crest;
			// Analytic derivative of the packet's displaced surface.
			slope += 0.031 * wetFade * envelope * (6.0 * r * crest + 12.0 * sin(wave)) * metric / distance;
			float broken = smoothstep(-0.5, 0.6, sin(dot(d, vec2(13.0, 19.0)) + age * 4.0));
			wakeFoam += envelope * smoothstep(0.72, 1.0, crest) * broken;
		}
	}
	vec3 normal = normalize(vec3(slope.x, 1.0, slope.y));
	vec3 view = normalize(eye - worldPoint);
	float facing = clamp(dot(view, normal), 0.0, 1.0);
	float fresnel = 0.021 + 0.979 * pow(1.0 - facing, 5.0);
#ifdef WATER_SKY
	vec3 sun = lunar.w > 0.55 ? lunar.xyz : solar.xyz;
	float direct = mix(solar.w, 0.27 * smoothstep(0., 0.17, lunar.y), lunar.w);
#else
	vec3 sun = normalize(vec3(${HABITAT_SUN.join(', ')}));
	float direct = 1.;
#endif
	vec3 ray = refract(-view, normal, 1.0 / 1.333);
	float path = max(0.0, depth) / max(0.26, -ray.y);
	float column = 1.0 - exp(-path * 3.55);
	vec3 shallows = vec3(0.18, 0.73, 0.61);
	vec3 deep = vec3(0.018, 0.33, 0.45);
	vec3 color = mix(shallows, deep, column);
	color *= 1.0 + 0.042 * sin(a) + 0.035 * sin(b) + clamp(0.46 * compression, -0.22, 0.35);
	// Follow the refracted ray to the bed. Light gathers most strongly
	// where the Fourier displacement is compressing the surface.
	vec3 incident = refract(-sun, normal, 1.0 / 1.333);
	vec2 bed = site + (ray.xz * path - incident.xz * depth / max(0.26, -incident.y)) * (6.28318530718 / roomSize);
	vec2 warp = bed + 0.23 * vec2(sin(dot(bed, vec2(3.0, 5.0)) + t * 0.65), sin(dot(bed, vec2(4.0, -2.0)) - t * 0.75));
	float k = sin(dot(warp, vec2(21.0, 13.0)) + t * 0.85);
	float l = sin(dot(warp, vec2(-11.0, 26.0)) - t * 0.65);
	float m = sin(dot(warp, vec2(11.0, -17.0)) + t * 0.4);
	float fold = min(abs(k + 0.64*l + 0.28*m), abs(l + 0.55*m - 0.23*k));
	float caustic = 1.0 - smoothstep(0.015, 0.31, fold);
	float focus = caustic * caustic * (0.51 + clamp(compression, -0.28, 0.85));
	color += vec3(0.42, 0.86, 0.57) * focus * exp(-depth * 2.55) * detail * direct * (1.0 - 0.71 * rain);
	vec3 reflected = reflect(-view, normal);
#ifdef WATER_SKY
	color *= mix(vec3(1.), vec3(0.23, 0.36, 0.46), lunar.w);
	vec3 sky = panorama(reflected);
#else
	vec3 sky = mix(horizon * 1.18, vec3(0.09, 0.33, 0.60), smoothstep(0.0, 0.83, reflected.y));
#endif
	color = mix(color, sky, 0.88 * fresnel);
	float shine = max(dot(reflected, sun), 0.0);
	float glint = (0.19 * pow(shine, 20.0) + 1.65 * pow(shine, 260.0) * detail) * direct;
	color += vec3(1.0, 0.93, 0.74) * glint * (1.0 - 0.91 * rain);
	// A narrow broken wave front follows the actual terrain contour.
	float lace = 0.45 + 0.55 * smoothstep(-0.2, 0.7, sin(a * 1.5 + sin(b)) + 0.32 * cos(c));
	float bankOffset = (depth - 0.025 - 0.008 * sin(a + t)) / 0.014;
	float bank = exp(-bankOffset * bankOffset);
	float churn = rush * wetFade * 0.73 * lace * spill;
	float foam = min(1.0, bank * lace + froth * (0.28 + 0.42 * lace) + churn) * smoothstep(0.0, 0.008, depth);
	color = mix(color, vec3(0.73, 0.89, 0.84), foam * 0.64);
	color *= 1.0 + clamp(wakeHeight * 0.17 * wetFade, -0.22, 0.28);
	color = mix(color, vec3(0.76, 0.93, 0.89), clamp(wakeFoam * wetFade * 0.30, 0.0, 0.62));
	color += vec3(0.07, 0.11, 0.15) * rain * detail * pow(max(0.0, sin(c * 2.0 + b) * sin(a * 3.0 - b)), 4.0);
	color *= mix(0.62, 1.05, clamp(daylight, 0.0, 1.0));
	float fog = clamp((dist - fogNear) / max(1.0, fogFar - fogNear), 0.0, 1.0);
	color = mix(color, horizon, fog);
	// Keep the combat grid visible through shallow water. The shoreline is
	// transparent exactly at the clipped border, with no floating decal.
	float alpha = smoothstep(0.0, 0.018, depth) * clamp(0.23 + 0.45 * column + 0.3 * fresnel + 0.28 * foam + 0.17 * glint, 0.0, 0.91);
	gl_FragColor = vec4(color, alpha);
}`;

/** One small shader shared by every streamed fallback room. */
export class FallbackWater {
	private readonly material: ShaderMaterial;
	private readonly scene: Scene;
	private readonly level: number;
	private readonly half: number;
	private readonly walker = new WaterWalker();
	private readonly contacts: Contact[] = [];
	private readonly contactUniform = new Array<number>(MAX_CONTACTS * 4).fill(0);
	private readonly momentumUniform = new Array<number>(MAX_CONTACTS * 4).fill(0);
	private seconds = 0;
	private elapsed = 0;
	private readonly uploads = new WeakMap<Mesh, { controls: PoolVertices; colors: Float32Array }>();
	private wind = 0.2;
	private rain = 0;
	private skyBound = false;
	constructor(scene: Scene, level: number, half: number) {
		this.scene = scene;
		this.level = level;
		this.half = half;
		this.material = new ShaderMaterial('pit-water', scene, { vertexSource: vertex, fragmentSource: fragment }, {
			attributes: ['position', 'uv', 'color'],
			uniforms: ['world', 'worldViewProjection', 'flowTime', 'seconds', 'wind', 'rain', 'daylight', 'eye', 'horizon', 'fogNear', 'fogFar', 'roomSize', 'contactCount', 'contacts', 'momentum'],
			needAlphaBlending: true
		});
		this.material.backFaceCulling = false;
		this.material.disableDepthWrite = true;
		this.material.setFloat('roomSize', 2 * half);
		this.material.setInt('contactCount', 0);
		this.material.setArray4('contacts', this.contactUniform);
		this.material.setArray4('momentum', this.momentumUniform);
		this.material.setFloat('seconds', 0);
		this.material.setFloat('wind', this.wind);
		this.material.setFloat('rain', this.rain);
		this.material.setFloat('daylight', 1);
		this.material.setVector3('eye', Vector3.ZeroReadOnly);
		this.material.setColor3('horizon', scene.fogColor);
		this.material.setFloat('fogNear', scene.fogStart);
		this.material.setFloat('fogFar', scene.fogEnd);
	}
	mesh(name: string, surface: TerrainSurface, room: Room, pools?: PoolLevels): Mesh | undefined {
		const geometry = waterGeometry(surface, room, this.level, this.half, pools);
		if (geometry.indices.length === 0) return undefined;
		const data = new VertexData();
		data.positions = geometry.positions;
		data.indices = geometry.indices;
		data.uvs = geometry.uvs;
		data.colors = geometry.colors;
		const mesh = new Mesh(name, this.scene);
		data.applyToMesh(mesh);
		if (pools && geometry.controls.size) {
			const colors = Float32Array.from(geometry.colors);
			mesh.setVerticesData('color', colors, true);
			// Displacement is in the vertex shader, potentially metres
			// below the original bounding box when the player is diving.
			mesh.alwaysSelectAsActiveMesh = true;
			this.uploads.set(mesh, { controls: geometry.controls, colors });
			this.fill(mesh, pools, true);
		}
		mesh.material = this.material;
		mesh.isPickable = false;
		// Combat markers and attack warnings are drawn over the water.
		mesh.alphaIndex = -10;
		return mesh;
	}
	fill(mesh: Mesh, pools: PoolLevels, first = false) {
		const data = this.uploads.get(mesh);
		if (!data) return;
		const { colors, controls } = data;
		for (const [vertex, { post, adjacent }] of controls) {
			const i = 4 * vertex;
			let h = post === undefined ? undefined : pools.get(post);
			if (h == null) {
				// Reach the slope at the neighbouring wet head. A low
				// dry post cannot emit a sheet ahead of the advancing front.
				h = post === undefined ? this.level : this.level - colors[i]! - 0.012;
				for (const n of adjacent) {
					const head = pools.get(n);
					if (head != null) h = Math.min(h, head);
				}
			}
			const next = h - this.level;
			colors[i + 1] = first ? next : colors[i + 2]!;
			colors[i + 2] = next;
			colors[i + 3] = this.elapsed;
		}
		mesh.updateVerticesData('color', colors);
	}

	/** Real monotonic time keeps contact age independent of weather and frame rate. */
	observePlayer(sample: WaterWalkerSample | undefined, now: number, reducedMotion: boolean): void {
		const time = now / 1000;
		const contact = this.walker.observe(reducedMotion ? undefined : sample, time, this.half);
		while (this.contacts.length && (reducedMotion || time - this.contacts[0]!.born >= CONTACT_LIFETIME)) this.contacts.shift();
		if (contact) {
			if (this.contacts.length === MAX_CONTACTS) this.contacts.shift();
			this.contacts.push(contact);
		}
		this.contactUniform.fill(0);
		this.momentumUniform.fill(0);
		for (const [i, impact] of this.contacts.entries()) {
			const at = i * 4;
			this.contactUniform[at] = impact.x;
			this.contactUniform[at + 1] = impact.y;
			this.contactUniform[at + 2] = time - impact.born;
			this.contactUniform[at + 3] = impact.strength;
			this.momentumUniform[at] = impact.vx;
			this.momentumUniform[at + 1] = impact.vy;
			this.momentumUniform[at + 2] = impact.radius;
		}
		this.material.setInt('contactCount', this.contacts.length);
		this.material.setArray4('contacts', this.contactUniform);
		this.material.setArray4('momentum', this.momentumUniform);
	}
	advance(dtMs: number, weather: number, light: number, seed: number | undefined, habitats: FallbackHabitat | undefined, reducedMotion: boolean): void {
		const dt = Math.min(0.1, Math.max(0, dtMs * 0.001));
		const k = 1 - Math.exp(-dt * 1.8);
		this.rain += (([1, 0.63, 0.07, 0, 0, 0, 0, 0.25, 0][weather] ?? 0) - this.rain) * k;
		this.wind += ((0.22 + 0.65 * this.rain) - this.wind) * k;
		this.elapsed += dt;
		this.material.setFloat('flowTime', this.elapsed);
		const motion = reducedMotion ? 0 : dt;
		this.seconds = (this.seconds + motion * (0.65 + 0.5 * this.wind)) % (40 * Math.PI);
		if (seed !== undefined && habitats) {
			habitats.waves?.advance(this.material, seed, motion, this.wind, this.rain);
			if (habitats.sky) {
				habitats.sky.bind(this.material);
				if (!this.skyBound) {
					this.material.setDefine('WATER_SKY', true);
					this.skyBound = true;
				}
			}
		}
		this.material.setFloat('seconds', this.seconds);
		this.material.setFloat('wind', this.wind);
		this.material.setFloat('rain', this.rain);
		this.material.setFloat('daylight', light);
		this.material.setVector3('eye', this.scene.activeCamera?.globalPosition ?? Vector3.ZeroReadOnly);
		this.material.setColor3('horizon', this.scene.fogColor);
		this.material.setFloat('fogNear', this.scene.fogStart);
		this.material.setFloat('fogFar', this.scene.fogEnd);
	}
}
