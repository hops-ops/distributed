import { Constants } from '@babylonjs/core/Engines/constants';
import { ShaderMaterial } from '@babylonjs/core/Materials/shaderMaterial';
import { RawTexture } from '@babylonjs/core/Materials/Textures/rawTexture';
import { Texture } from '@babylonjs/core/Materials/Textures/texture';
import { Color3 } from '@babylonjs/core/Maths/math.color';
import { Vector3, Vector4 } from '@babylonjs/core/Maths/math.vector';
import { CreateBox } from '@babylonjs/core/Meshes/Builders/boxBuilder';
import type { Scene } from '@babylonjs/core/scene';
import { panorama } from './fallback-panorama.ts';
import { seasons } from './sky-settings.ts';

interface Clock {
	hour(): number;
	setHour(hour: number): void;
	daylight(): Uint8Array;
	cover(): Uint8Array;
	relief(seed: number): Uint8Array;
	advance(weather: number, dt: number, flashes: boolean, frame: Float32Array): void;
	free(): void;
}
export type NativeSky = new (hour: number, season: number, rate: number) => Clock;

const vertex = /* glsl */ `
attribute vec3 position;
uniform mat4 worldViewProjection;
varying vec3 direction;
void main() {
	direction = position;
	vec4 p = worldViewProjection * vec4(position, 1.0);
	gl_Position = vec4(p.xy, p.w * 0.999999, p.w);
}`;
const fragment = /* glsl */ `
precision highp float;
varying vec3 direction;
${panorama}
void main() {
	gl_FragColor = vec4(panorama(normalize(direction)), 1.);
}`;

/** The dome and the water sample the same solar table, moving cloud
 * cover and seeded mountain silhouettes. They follow the camera through
 * an origin change without rotating or rebuilding the panorama. */
export class HabitatSky {
	private readonly clock: Clock;
	private readonly frame = new Float32Array(24);
	private readonly scene: Scene;
	private readonly dome: ShaderMaterial;
	private readonly air: RawTexture;
	private readonly clouds: RawTexture;
	private readonly flashes: boolean;
	private relief?: RawTexture;
	private seed?: number;
	private drift = 0;
	private readonly solar = new Vector4();
	private readonly lunar = new Vector4();
	private readonly haze = new Vector4();
	private readonly weather = new Vector4();
	readonly horizon = new Color3();
	readonly key = new Vector3();
	readonly direct = new Color3();
	readonly fill = new Color3();
	strength = 1;
	ambient = 1;
	flash = 0;

	constructor(scene: Scene, Native: NativeSky, params: URLSearchParams) {
		this.scene = scene;
		const hour = Number(params.get('hour') ?? 17.95);
		const season = seasons.indexOf(params.get('season') ?? '');
		const rate = Number(params.get('rate'));
		this.flashes = params.get('flashes') !== '0';
		this.clock = new Native(hour >= 0 && hour < 24 ? hour : 17.95, season >= 0 && season < 4 ? season / 4 : 0.25, Number.isFinite(rate) ? rate : 0);
		scene.onDisposeObservable.addOnce(() => this.clock.free());
		this.air = this.map(this.clock.daylight(), 40, 45 * 16, Constants.TEXTUREFORMAT_RGBA);
		this.clouds = this.map(this.clock.cover(), 256, 256, Constants.TEXTUREFORMAT_RG);
		this.clouds.wrapU = this.clouds.wrapV = Texture.WRAP_ADDRESSMODE;
		this.dome = new ShaderMaterial('Habitat sky', scene, { vertexSource: vertex, fragmentSource: fragment }, {
			attributes: ['position'], uniforms: ['worldViewProjection']
		});
		this.dome.backFaceCulling = false;
		this.dome.disableDepthWrite = true;
	}
	private map(data: Uint8Array, width: number, height: number, format: number) {
		const map = new RawTexture(data, width, height, format, this.scene, false, false, Texture.BILINEAR_SAMPLINGMODE);
		map.gammaSpace = false;
		map.wrapU = map.wrapV = Texture.CLAMP_ADDRESSMODE;
		return map;
	}
	get hour(): number { return this.clock.hour(); }
	setHour(hour: number): void { this.clock.setHour(hour); }
	advance(seed: number, mode: number, seconds: number, reduced: boolean): void {
		if (this.seed !== seed) {
			const field = this.clock.relief(seed);
			if (this.relief) this.relief.update(field);
			else {
				this.relief = this.map(field, 2048, 144, Constants.TEXTUREFORMAT_RGBA);
				this.relief.wrapU = Texture.WRAP_ADDRESSMODE;
				const sky = CreateBox('Habitat sky', { size: 2 }, this.scene);
				sky.material = this.dome;
				sky.infiniteDistance = true;
				sky.alwaysSelectAsActiveMesh = true;
				sky.isPickable = false;
			}
			this.seed = seed;
		}
		const f = this.frame;
		this.clock.advance(mode, seconds, this.flashes && !reduced, f);
		Vector4.FromArrayToRef(f, 0, this.solar);
		Vector4.FromArrayToRef(f, 4, this.lunar);
		Vector4.FromArrayToRef(f, 12, this.haze);
		Vector4.FromArrayToRef(f, 16, this.weather);
		const night = this.lunar.w;
		const sunset = this.haze.w * (1 - this.weather.y);
		const cloud = (1 - f[11]!) * (1 - night);
		const source = night > 0.55 ? this.lunar : this.solar;
		this.key.set(source.x, Math.max(source.y, 0.22), source.z).normalize();
		this.horizon.set(this.haze.x, this.haze.y, this.haze.z);
		this.flash = reduced ? 0 : f[20]!;
		this.direct.set(f[8]!, f[9]!, f[10]!);
		Color3.LerpToRef(this.direct, dusk, 0.48 * sunset, this.direct);
		Color3.LerpToRef(this.direct, moon, night, this.direct);
		Color3.LerpToRef(skyBlue, evening, 0.43 * sunset, this.fill);
		Color3.LerpToRef(this.fill, twilight, night, this.fill);
		this.strength = 1.18 * f[11]! + 0.48 * cloud + 0.66 * f[21]! + 0.84 * this.flash;
		this.ambient = 0.29 + 1.46 * f[22]! + 0.33 * cloud + 0.7 * this.flash;
		if (!reduced) this.drift = (this.drift + seconds * (0.0015 + 0.006 * this.weather.y)) % 2;
		this.bind(this.dome);
	}
	bind(material: ShaderMaterial): void {
		if (!this.relief) return;
		material.setTexture('ridgeMap', this.relief).setTexture('cloudMap', this.clouds).setTexture('airLut', this.air);
		material.setVector4('solar', this.solar).setVector4('lunar', this.lunar);
		material.setVector4('weather', this.weather).setVector4('haze', this.haze);
		material.setFloat('drift', this.drift);
	}
}
const skyBlue = Color3.FromHexString('#c3e3ff');
const evening = Color3.FromHexString('#f3b79f');
const twilight = Color3.FromHexString('#8ab2fe');
const dusk = Color3.FromHexString('#ff924a');
const moon = Color3.FromHexString('#96caff');
