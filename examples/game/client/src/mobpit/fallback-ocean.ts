import { RawTexture } from '@babylonjs/core/Materials/Textures/rawTexture';
import { Texture } from '@babylonjs/core/Materials/Textures/texture';
import type { ShaderMaterial } from '@babylonjs/core/Materials/shaderMaterial';
import type { Scene } from '@babylonjs/core/scene';

interface Spectrum {
	size(): number;
	periods(): Float32Array;
	gains(): Float32Array;
	advance(dt: number, wind: number, rain: number, destination: Uint8Array): void;
	free(): void;
}
export type NativeOcean = new (seed: number) => Spectrum;
type Frame = { data: Uint8Array; texture: RawTexture };

/** Two filtered RGBA8 images for a whole view. Each consists of four 32²
 * Fourier bands, padded on every edge for hardware bilinear interpolation.
 * The same source, history and textures survive a room authority change. */
export class OceanFrames {
	private readonly scene: Scene;
	private readonly native: NativeOcean;
	private ocean?: Spectrum;
	private seed?: number;
	private previous?: Frame;
	private current?: Frame;
	private elapsed = 0;
	private interval = 1 / 20;
	private slowFrames = 0;
	private failed = false;
	updates = 0;

	constructor(scene: Scene, native: NativeOcean) {
		this.scene = scene;
		this.native = native;
		scene.onDisposeObservable.addOnce(() => this.release());
	}

	private release(): void {
		this.ocean?.free();
		this.ocean = undefined;
		this.previous?.texture.dispose();
		this.current?.texture.dispose();
		this.previous = this.current = undefined;
	}

	private frame(size: number, data: Uint8Array): Frame {
		const texture = RawTexture.CreateRGBATexture(data, size, size * 4, this.scene, false, false, Texture.BILINEAR_SAMPLINGMODE);
		texture.name = 'Fourier water';
		texture.wrapU = texture.wrapV = Texture.CLAMP_ADDRESSMODE;
		texture.gammaSpace = false;
		return { data, texture };
	}

	advance(material: ShaderMaterial, seed: number, dt: number, wind: number, rain: number): void {
		if (this.failed) return;
		try {
			if (seed !== this.seed) {
				this.release();
				this.ocean = new this.native(seed);
				const size = this.ocean.size();
				const data = new Uint8Array(size * size * 4 * 4);
				this.ocean.advance(0, wind, rain, data);
				this.previous = this.frame(size, data);
				this.current = this.frame(size, data.slice());
				this.seed = seed;
				this.elapsed = 0;
				material.setTexture('seaA', this.previous.texture).setTexture('seaB', this.current.texture);
				material.setFloat('bandSize', size);
				material.setArray4('bandPeriods', Array.from(this.ocean.periods()));
				material.setArray4('bandGains', Array.from(this.ocean.gains()));
				material.setDefine('SPECTRAL_WATER', true);
			}
			this.elapsed += dt;
			if (this.elapsed >= this.interval) {
				// A late frame advances time with one transform. Never replay a
				// backlog of FFTs after a hitch or a background tab resumes.
				const step = Math.floor(this.elapsed / this.interval) * this.interval;
				this.elapsed -= step;
				const frame = this.previous!;
				const start = performance.now();
				this.ocean!.advance(step, wind, rain, frame.data);
				frame.texture.update(frame.data);
				this.previous = this.current!;
				this.current = frame;
				this.updates++;
				material.setTexture('seaA', this.previous.texture).setTexture('seaB', frame.texture);
				this.slowFrames = performance.now() - start > 2.5 ? this.slowFrames + 1 : 0;
				if (this.slowFrames >= 3) this.interval = 1 / 10;
			}
			material.setFloat('seaMix', this.elapsed / this.interval);
		} catch (error) {
			// A missing or incompatible optional renderer must leave the
			// analytic surface, clipped shoreline and step packets intact.
			this.failed = true;
			material.setDefine('SPECTRAL_WATER', false);
			material.removeTexture('seaA');
			material.removeTexture('seaB');
			this.release();
			console.warn('Water spectrum unavailable, using analytic waves', error);
		}
	}
}
