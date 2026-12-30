import type { FallbackGround } from './fallback-earth.ts';
import { DirectionalLight } from '@babylonjs/core/Lights/directionalLight';
import { PointLight } from '@babylonjs/core/Lights/pointLight';
import { ShadowGenerator } from '@babylonjs/core/Lights/Shadows/shadowGenerator';
import '@babylonjs/core/Lights/Shadows/shadowGeneratorSceneComponent';
import { StandardMaterial } from '@babylonjs/core/Materials/standardMaterial';
import { ShaderMaterial } from '@babylonjs/core/Materials/shaderMaterial';
import { RawTexture } from '@babylonjs/core/Materials/Textures/rawTexture';
import { Texture } from '@babylonjs/core/Materials/Textures/texture';
import { Color3 } from '@babylonjs/core/Maths/math.color';
import { Vector2, Vector3 } from '@babylonjs/core/Maths/math.vector';
import { Mesh } from '@babylonjs/core/Meshes/mesh';
import { VertexData } from '@babylonjs/core/Meshes/mesh.vertexData';
import type { TransformNode } from '@babylonjs/core/Meshes/transformNode';
import type { Scene } from '@babylonjs/core/scene';
import { OceanFrames, type NativeOcean } from './fallback-ocean.ts';
import { HABITAT_SUN } from './fallback-water.ts';
import { HabitatSky, type NativeSky } from './fallback-sky.ts';
import { rendererScript, rendererWasm, type RendererBindings } from './renderer-assets.ts';

interface NativeMesh {
	positions(): Float32Array;
	colors(): Float32Array;
	indices(): Uint32Array;
	free(): void;
}
interface NativeRoom {
	soil(): Float32Array;
	stone(): NativeMesh;
	plants(): NativeMesh;
	hearths(): Float32Array;
	recut(cuts: Uint8Array): NativePatch;
	free(): void;
}
interface NativePatch {
	paving(): Uint32Array | undefined;
	roots(): Uint32Array | undefined;
	fragments(): NativeMesh;
	free(): void;
}
interface NativeSurface {
	size(): number;
	pigment(): Uint8Array;
	normal(): Uint8Array;
	free(): void;
}
interface NativeHabitat extends RendererBindings {
	FallbackOcean?: NativeOcean;
	FallbackSky?: NativeSky;
	fallbackRoom(seed: number, x: number, y: number, near: boolean, plants?: string): NativeRoom;
	fallbackGuardian(tier: number): NativeMesh;
	fallbackSword(): NativeMesh;
	fallbackSurface(): NativeSurface;
}

function rgba(colors: Float32Array): Float32Array {
	const result = new Float32Array(colors.length / 3 * 4);
	for (let i = 0, k = 0; i < colors.length; i += 3, k += 4) {
		result[k] = colors[i]!;
		result[k + 1] = colors[i + 1]!;
		result[k + 2] = colors[i + 2]!;
		result[k + 3] = 1;
	}
	return result;
}

/** The native authoring frame is the same local x/up/z frame as Babylon's
 * rooms. Reverse face winding when uploading its right-handed triangles. */
function mesh(name: string, native: NativeMesh, scene: Scene, material: StandardMaterial, verticalOffset = 0): Mesh | undefined {
	try {
		const positions = native.positions();
		const indices = native.indices();
		const colors = native.colors();
		if (indices.length === 0) return undefined;
		for (let i = 1; i < positions.length; i += 3) positions[i] = positions[i]! + verticalOffset;
		for (let i = 0; i < indices.length; i += 3) {
			const b = indices[i + 1]!;
			indices[i + 1] = indices[i + 2]!;
			indices[i + 2] = b;
		}
		const normals = new Float32Array(positions.length);
		VertexData.ComputeNormals(positions, indices, normals);
		const data = new VertexData();
		data.positions = positions;
		data.colors = rgba(colors);
		data.indices = indices;
		data.normals = normals;
		const output = new Mesh(name, scene);
		data.applyToMesh(output);
		output.material = material;
		output.isPickable = false;
		return output;
	} finally {
		native.free();
	}
}

/** Keep the original index buffer for restoration. Each update names
 * complete slabs or rooted plants, so every retained normal stays valid. */
function supported(part: Mesh | undefined) {
	const raw = part?.getIndices();
	const all = raw instanceof Uint32Array ? raw : new Uint32Array(raw ?? []);
	return (lost: Uint32Array | undefined) => {
		if (!part || !lost) return;
		let count = all.length;
		for (let i = 0; i < lost.length; i += 2) count -= lost[i + 1]! - lost[i]!;
		const visible = count === all.length ? all : new Uint32Array(count);
		if (visible !== all) {
			let src = 0, dst = 0;
			for (let i = 0; i < lost.length; i += 2) {
				const end = lost[i]!;
				visible.set(all.subarray(src, end), dst);
				dst += end - src;
				src = lost[i + 1]!;
			}
			visible.set(all.subarray(src), dst);
		}
		part.setIndices(visible);
		part.setEnabled(visible.length > 0);
	};
}

function sharedMaterial(scene: Scene, name: string, specular: number): StandardMaterial {
	const m = new StandardMaterial(name, scene);
	m.diffuseColor = Color3.White();
	m.ambientColor = new Color3(0.18, 0.17, 0.14);
	m.specularColor = new Color3(specular, specular * 0.88, specular * 0.75);
	m.specularPower = 28;
	m.maxSimultaneousLights = 4;
	return m;
}

function texture(scene: Scene, data: Uint8Array, size: number): RawTexture {
	const t = RawTexture.CreateRGBATexture(data, size, size, scene, true, false, Texture.TRILINEAR_SAMPLINGMODE);
	t.wrapU = t.wrapV = Texture.WRAP_ADDRESSMODE;
	t.uScale = t.vScale = 6;
	t.gammaSpace = false;
	t.anisotropicFilteringLevel = 4;
	return t;
}

const flameVertex = /* glsl */ `
precision highp float;
attribute vec3 position;
attribute vec2 uv;
attribute vec4 color;
uniform mat4 world;
uniform mat4 view;
uniform mat4 projection;
uniform vec2 fogRange;
uniform float seconds;
varying float visibility;
varying vec2 flame;
varying float phase;
varying float sparkAlpha;
varying float sparkMode;
float hash(vec2 p){
	vec3 q=fract(vec3(p.xyx)*0.1031);
	q+=dot(q,q.yzx+33.33);
	return fract((q.x+q.y)*q.z);
}
void main(void){
	// The radius is the shared Rust aperture, with headroom for the sparks
	// and a soft perimeter that can glow above the bowl lip.
	vec4 p=view*world*vec4(position,1.0);
	visibility = 1.0 - clamp((length(p.xyz) - fogRange.x) / max(1., fogRange.y - fogRange.x), 0., 1.);
	float radius=color.r;
	phase=color.g;
	sparkMode=step(0.5,color.b);
	sparkAlpha=0.0;
	if(sparkMode>0.5){
		float id=color.b+phase;
		float speed=0.21+0.19*hash(vec2(id,4.0));
		float clock=seconds*speed+hash(vec2(id,5.0));
		float life=fract(clock),event=floor(clock);
		float origin=hash(vec2(id,event))*1.15-0.575;
		float drift=(hash(vec2(id,event+8.0))-0.5)*0.85;
		vec2 center=vec2(origin+life*drift+0.12*sin(10.0*life+id),0.66+life*3.1);
		float size=0.055+0.04*hash(vec2(id,event+1.0));
		flame=vec2(uv.x,uv.y*2.0-1.0);
		p.xy+=(center+flame*size*vec2(1.0,1.7))*radius;
		sparkAlpha=smoothstep(0.0,0.10,life)*(1.0-smoothstep(0.38,1.0,life));
	}else{
		flame=vec2(uv.x*1.85,uv.y*2.65-0.25);
		p.xy+=flame*radius;
	}
	gl_Position=projection*p;
}`;
const flameFragment = /* glsl */ `
precision highp float;
varying float visibility;
varying vec2 flame;
varying float phase;
varying float sparkAlpha;
varying float sparkMode;
uniform float seconds;

float hash(vec2 p){
	vec3 q=fract(vec3(p.xyx)*0.1031);
	q+=dot(q,q.yzx+33.33);
	return fract((q.x+q.y)*q.z);
}
float noise(vec2 p){
	vec2 i=floor(p),f=fract(p);
	f=f*f*(3.0-2.0*f);
	return mix(mix(hash(i),hash(i+vec2(1.0,0.0)),f.x),
		mix(hash(i+vec2(0.0,1.0)),hash(i+vec2(1.0,1.0)),f.x),f.y);
}
// Each tongue has an independently moving spine, narrowing tip and
// internal heat field. Composite the layers in premultiplied space.
vec4 tongue(vec2 p,float id,float t,float turbulence){
	float seed=id*13.73+phase;
	float base=(id-2.0)*0.30;
	float h=(1.18+0.72*hash(vec2(seed,1.0)))*(0.80+0.21*noise(vec2(seed,t)));
	h*=1.0-0.12*abs(id-2.0);
	float y=p.y/h;
	float lift=smoothstep(0.0,0.65,y);
	float curl=(0.21*sin(t*1.35-y*7.0+seed)+0.18*(turbulence-0.5))*lift;
	float meander=(0.13*sin(t*0.83-y*12.0+seed)+0.10*sin(t*1.7+y*16.0-seed))*lift;
	float spine=base*(1.0-0.24*lift)+curl+meander;
	float w=(0.27+0.12*hash(vec2(seed,2.0)))*pow(max(0.0,1.0-y),0.67)+0.015;
	w*=0.87+0.33*turbulence;
	float d=abs(p.x-spine)/w;
	float edge=(1.0-smoothstep(0.64,1.0,d))*smoothstep(-0.07,0.10,p.y)*(1.0-smoothstep(0.88,1.0,y));
	float fold=noise(vec2(p.x*13.0+seed-y*2.0,p.y*6.0-t*2.3));
	float hot=clamp(1.05-0.53*d-0.43*y+0.36*(fold-0.5),0.0,1.0);
	vec3 c=mix(vec3(1.0,0.105,0.008),vec3(1.0,0.68,0.11),smoothstep(0.08,0.70,hot));
	c=mix(c,vec3(1.0,0.98,0.72),smoothstep(0.65,1.0,hot));
	float alpha=edge*(0.70+0.20*fold);
	return vec4(c*alpha,alpha);
}
void main(void){
	vec2 p=flame;
	if(sparkMode>0.5){
		float r=length(p);
		float inner=1.0-smoothstep(0.08,0.36,r);
		float glow=(1.0-smoothstep(0.2,1.0,r))*0.30;
		gl_FragColor=vec4(mix(vec3(1.0,0.41,0.025),vec3(1.0,0.90,0.42),inner),sparkAlpha*min(1.0,glow+inner));
		return;
	}
	float t=seconds*4.2+phase*1.2;
	float halo=0.16*exp(-1.60*p.x*p.x-1.7*(p.y-0.45)*(p.y-0.45));
	halo*=smoothstep(-0.25,0.0,p.y);
	vec4 acc=vec4(vec3(1.0,0.25,0.018)*halo,halo);
	if(p.y<2.13&&p.y>-0.08&&abs(p.x)<1.5){
		float n=noise(vec2(p.x*6.2,p.y*5.2-t*1.6)+phase)*0.68
			+0.32*noise(vec2(p.x*13.1+1.3,p.y*11.0-t*2.7));
		// Outer/back tongues, then central jets, obscure one another with
		// fluctuating hot ribbons instead of a single flat silhouette.
		for(int i=0;i<5;i++){
			float id=mod(float(i)*2.0,5.0);
			vec4 layer=tongue(p,id,t,n);
			acc=layer+acc*(1.0-layer.a);
		}
		float bed=exp(-3.8*p.x*p.x-46.0*(p.y-0.10)*(p.y-0.10))*(0.75+0.20*n);
		acc=vec4(vec3(1.0,0.88,0.29)*bed,bed)+acc*(1.0-bed);
	}
	if(acc.a<0.005)discard;
	gl_FragColor=vec4(acc.rgb/max(acc.a,0.001),clamp(acc.a,0.0,1.0)*visibility);
}`;

export type HabitatDressing = {
	root: TransformNode;
	stone?: Mesh;
	plants?: Mesh;
	flame?: Mesh;
	hearths: Float32Array;
	triangles: number;
	recut(cuts: Uint8Array): void;
	/** This room's soil stays colored if the expensive scenery is evicted. */
	dispose(): void;
};

/** Optional GPU-independent Wasm geometry transport. A missing artifact is
 * normal on a Babylon-only build and silently leaves the grid client intact. */
export async function loadFallbackHabitat(scene: Scene, params: URLSearchParams): Promise<FallbackHabitat | undefined> {
	try {
		const response = await fetch(rendererScript, { method: 'HEAD' });
		if (!response.ok || !response.headers.get('content-type')?.includes('javascript')) return undefined;
		// The renderer is a public Wasm-pack artifact. Vite's import rewrite
		// cannot transform it. Use the same native module loader as WebGPU.
		const importGlue = new Function('url', 'return import(url)') as (url: string) => Promise<NativeHabitat>;
		const native = await importGlue(rendererScript);
		if (typeof native.fallbackRoom !== 'function' || typeof native.fallbackSurface !== 'function') return undefined;
		await native.default({ module_or_path: rendererWasm });
		if (scene.isDisposed) return undefined;
		return new FallbackHabitat(scene, native, params);
	} catch {
		return undefined;
	}
}

export class FallbackHabitat {
	readonly waves?: OceanFrames;
	readonly sky?: HabitatSky;
	readonly soil: StandardMaterial;
	readonly actors: StandardMaterial;
	readonly stone: StandardMaterial;
	readonly leaves: StandardMaterial;
	private readonly scene: Scene;
	private readonly api: NativeHabitat;
	private readonly flame: ShaderMaterial;
	private readonly fogRange = new Vector2();
	private readonly lamps: PointLight[];
	private readonly templates = new Map<string, Mesh>();
	private readonly shadow?: ShadowGenerator;
	private readonly sun?: DirectionalLight;
	private time = 0;
	constructor(scene: Scene, api: NativeHabitat, params: URLSearchParams) {
		this.scene = scene;
		this.api = api;
		if (api.FallbackOcean) this.waves = new OceanFrames(scene, api.FallbackOcean);
		if (api.FallbackSky && scene.getEngine().getCaps().maxTextureSize >= 2048) {
			this.sky = new HabitatSky(scene, api.FallbackSky, params);
		}
		this.soil = sharedMaterial(scene, 'habitat-soil', 0.025);
		this.stone = sharedMaterial(scene, 'habitat-stone', 0.035);
		this.leaves = sharedMaterial(scene, 'habitat-foliage', 0.012);
		this.leaves.backFaceCulling = false;
		this.leaves.twoSidedLighting = true;
		this.actors = sharedMaterial(scene, 'habitat-actors', 0.15);
		this.stone.backFaceCulling = false;
		this.stone.twoSidedLighting = true;
		const maps = api.fallbackSurface();
		try {
			const size = maps.size();
			this.soil.diffuseTexture = texture(scene, maps.pigment(), size);
			this.soil.bumpTexture = texture(scene, maps.normal(), size);
			this.soil.bumpTexture.level = 0.42;
		} finally {
			maps.free();
		}
		this.flame = new ShaderMaterial('habitat-hearth-flame', scene, { vertexSource: flameVertex, fragmentSource: flameFragment }, {
			attributes: ['position', 'uv', 'color'], uniforms: ['world', 'view', 'projection', 'seconds', 'fogRange'], needAlphaBlending: true
		});
		this.flame.backFaceCulling = false;
		this.flame.disableDepthWrite = true;
		this.flame.setFloat('seconds', 0);
		this.lamps = Array.from({ length: 2 }, (_, i) => {
			const lamp = new PointLight(`habitat-lamp-${i}`, Vector3.Zero(), scene);
			lamp.diffuse = new Color3(1, 0.53, 0.14);
			lamp.specular = new Color3(1, 0.75, 0.3);
			lamp.range = 7.5;
			lamp.intensity = 0;
			return lamp;
		});
		const sun = scene.lights.find((light): light is DirectionalLight => light instanceof DirectionalLight);
		if (sun !== undefined && scene.getEngine().getCaps().maxTextureSize >= 512) {
			this.sun = sun;
			sun.direction = new Vector3(...HABITAT_SUN).normalize().negateInPlace();
			sun.shadowFrustumSize = 48;
			sun.shadowMinZ = 0.1;
			sun.shadowMaxZ = 100;
			this.shadow = new ShadowGenerator(512, sun);
			this.shadow.usePoissonSampling = true;
			this.shadow.bias = 0.0014;
			this.shadow.normalBias = 0.035;
			this.shadow.darkness = 0.28;
		}
	}
	private fire(name: string, hearths: Float32Array): Mesh | undefined {
		if (!hearths.length) return undefined;
		const positions: number[] = [], indices: number[] = [], colors: number[] = [], uvs: number[] = [];
		for (let i = 0; i < hearths.length; i += 4) {
			// Each aperture draws a flame quad and eight tiny ember quads.
			// Their flight is computed in the vertex shader, keeping fragment work local.
			for (let particle = 0; particle <= 8; particle++) {
				const start = positions.length / 3;
				for (const [x, y] of [[-1, 0], [1, 0], [-1, 1], [1, 1]]) {
					positions.push(hearths[i]!, hearths[i + 1]!, hearths[i + 2]!);
					colors.push(hearths[i + 3]!, hearths[i]! * 1.13 + hearths[i + 2]! * 0.91 + i * 0.73, particle, 1);
					uvs.push(x!, y!);
				}
				indices.push(start, start + 1, start + 2, start + 1, start + 3, start + 2);
			}
		}
		const data = new VertexData();
		data.positions = positions;
		data.uvs = uvs;
		data.colors = colors;
		data.indices = indices;
		const visual = new Mesh(name, this.scene);
		data.applyToMesh(visual);
		visual.material = this.flame;
		visual.isPickable = false;
		visual.alphaIndex = 2;
		return visual;
	}
	room(name: string, seed: number, room: readonly [number, number], root: TransformNode, ground: FallbackGround, near: boolean, planting?: string): HabitatDressing | undefined {
		const native = this.api.fallbackRoom(seed, room[0], room[1], near, planting);
		const parts: Mesh[] = [];
		let fragments: Mesh | undefined;
		const dispose = () => {
			fragments?.dispose();
			for (const part of parts) part.dispose();
			native.free();
		};
		try {
			const soil = native.soil();
			if (soil.length !== ground.gridSize * 3) {
				dispose();
				return undefined;
			}
			const stone = mesh(`${name}-habitat-stone`, native.stone(), this.scene, this.stone);
			if (stone) parts.push(stone);
			const plants = mesh(`${name}-habitat-plants`, native.plants(), this.scene, this.leaves);
			if (plants) parts.push(plants);
			const hearths = native.hearths();
			const flame = this.fire(`${name}-habitat-flames`, hearths);
			if (flame) parts.push(flame);
			ground.dress(rgba(soil), this.soil);
			for (const part of parts) {
				part.parent = root;
				part.receiveShadows = part === stone;
			}
			const paving = supported(stone), roots = supported(plants);
			const recut = (cuts: Uint8Array) => {
				const patch = native.recut(cuts);
				try {
					paving(patch.paving());
					roots(patch.roots());
					fragments?.dispose();
					fragments = mesh(`${name}-habitat-fragments`, patch.fragments(), this.scene, this.stone);
					if (fragments) {
						fragments.parent = root;
						fragments.receiveShadows = true;
					}
				} finally {
					patch.free();
				}
			};
			if (ground.cuts) recut(ground.cuts);
			return {
				root, stone, plants, flame, hearths,
				get triangles() {
					return ((stone?.getTotalIndices() ?? 0) + (plants?.getTotalIndices() ?? 0) +
						(fragments?.getTotalIndices() ?? 0)) / 3;
				},
				recut, dispose
			};
		} catch (error) {
			dispose();
			throw error;
		}
	}
	guardian(name: string, tier: number): Mesh | undefined {
		const key = String(tier);
		let template = this.templates.get(key);
		if (!template) {
			const height = [0.9, 0.9, 1.5, 2.0, 2.8][tier] ?? 0.9;
			template = mesh(`habitat-template-${key}`, this.api.fallbackGuardian(tier), this.scene, this.actors, -height / 2);
			if (!template) return undefined;
			template.setEnabled(false);
			this.templates.set(key, template);
			if (this.templates.size > 24) {
				const oldest = this.templates.keys().next().value;
				if (oldest !== undefined) {
					this.templates.get(oldest)?.dispose();
					this.templates.delete(oldest);
				}
			}
		}
		const body = template.clone(name, null, true);
		body.setEnabled(true);
		body.receiveShadows = true;
		return body;
	}
	sword(name: string): Mesh | undefined {
		let template = this.templates.get('sword');
		if (!template) {
			template = mesh('habitat-template-sword', this.api.fallbackSword(), this.scene, this.actors);
			if (!template) return undefined;
			template.setEnabled(false);
			this.templates.set('sword', template);
		}
		const blade = template.clone(name, null, true);
		blade.setEnabled(true);
		return blade;
	}
	advance(dtMs: number, player: Vector3, rooms: readonly HabitatDressing[], daylight: number): void {
		this.time = (this.time + Math.min(100, Math.max(0, dtMs)) * 0.001) % 1000;
		this.flame.setFloat('seconds', this.time);
		this.flame.setVector2('fogRange', this.fogRange.set(this.scene.fogStart, this.scene.fogEnd));
		const lamps: { position: Vector3; d: number; radius: number }[] = [];
		for (const room of rooms) {
			for (let i = 0; i < room.hearths.length; i += 4) {
				const position = new Vector3(
					room.root.position.x + room.hearths[i]!,
					room.hearths[i + 1]! + 0.28,
					room.root.position.z + room.hearths[i + 2]!
				);
				lamps.push({ position, d: Vector3.DistanceSquared(position, player), radius: room.hearths[i + 3]! });
			}
		}
		lamps.sort((a, b) => a.d - b.d);
		for (let i = 0; i < this.lamps.length; i++) {
			const lamp = this.lamps[i]!;
			const source = lamps[i];
			lamp.intensity = source && source.d < 64
				? (1.25 + 0.20 * Math.sin(this.time * 8 + i * 2)) * Math.min(1.0, source.radius * 1.65) * (1.45 - 0.42 * daylight)
				: 0;
			if (source) lamp.position.copyFrom(source.position);
		}
		// The single 512² map covers nearby architecture and ground.
		if (this.shadow && this.sun) {
			if (this.sky) this.sky.key.negateToRef(this.sun.direction);
			this.sun.position.copyFrom(player.subtract(this.sun.direction.scale(35)));
			const sorted = rooms.filter(r => r.stone !== undefined)
				.sort((a, b) => Vector3.DistanceSquared(a.root.position, player) - Vector3.DistanceSquared(b.root.position, player));
			const shadowMap = this.shadow.getShadowMap();
			if (shadowMap) shadowMap.renderList = sorted.slice(0, 2).flatMap(r => r.stone ? [r.stone] : []);
		}
	}
}
