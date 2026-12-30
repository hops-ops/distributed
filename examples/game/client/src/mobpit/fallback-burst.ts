import { ShaderMaterial } from '@babylonjs/core/Materials/shaderMaterial.js';
import { Mesh } from '@babylonjs/core/Meshes/mesh.js';
import { VertexData } from '@babylonjs/core/Meshes/mesh.vertexData.js';
import type { TransformNode } from '@babylonjs/core/Meshes/transformNode.js';
import type { Scene } from '@babylonjs/core/scene.js';
import type { FallbackGround } from './fallback-earth.ts';

/** Sample each trajectory once against the newly exposed faces. The
 * shader flies the chips and smoke until their first contact, including
 * the underside of a road. Everything stays relative to its room. */
export function blastDebris(scene: Scene) {
	const material = new ShaderMaterial('soil-burst', scene, { vertexSource, fragmentSource }, {
		attributes: ['position', 'normal', 'uv', 'color'],
		uniforms: ['worldView', 'projection', 'seconds'],
		needAlphaBlending: true
	});
	material.backFaceCulling = false;
	material.disableDepthWrite = true;
	const active: { mesh: Mesh; end: number }[] = [];
	const start = performance.now();
	const clock = () => (performance.now() - start) / 1000;
	scene.onBeforeRenderObservable.add(() => {
		if (!active.length) return;
		const now = clock();
		material.setFloat('seconds', now);
		while (active.length && active[0]!.end <= now) active.shift()!.mesh.dispose();
	});
	return (root: TransformNode, ground: FallbackGround, x: number, y: number, z: number, size: number) => {
		const born = clock(), power = Math.sqrt(size);
		const positions: number[] = [], normals: number[] = [], uvs: number[] = [], colors: number[] = [], indices: number[] = [];
		const level = ground.waterLevel(x, y, z);
		const wet = level > z + 0.035;
		// Encode spray with a negative radius. The first jets and later
		// billows share a draw call with the falling chips and droplets.
		const launch = (wet ? level : z) + 0.07;
		for (let i = 0; i < 88; i++) {
			const dust = i < 26;
			const front = i < 9;
			const angle = i * 2.399963 + x - y;
			const roll = ((i * 13 + 5) % 31) / 31;
			const speed = (front ? 3.9 : dust ? 1.04 : 2.22) * (0.61 + 1.34 * roll) * power;
			const vx = speed * Math.cos(angle), vy = speed * Math.sin(angle);
			const vz = (front ? 0.44 : dust ? 1.68 : 6.6) * (1.35 - roll) * power;
			const gravity = dust ? (front ? 0.35 : 0.49) : 4.905;
			const radius = (dust ? 1.07 : wet ? 0.061 : 0.134) * (1.25 - 0.6 * roll) * power;
			const delay = front ? 0 : (dust ? 0.08 : 0.025) + (i % 7) * 0.017;
			let duration = (front ? 0.63 : dust && wet ? 1.32 : 2.1) - roll * 0.39;
			for (let t = 0.04; t < duration; t += 0.04) {
				const h = launch + t * (vz - gravity * t);
				const r = dust ? Math.min(0.15, radius * t * 0.5) : radius * 0.45;
				if ((wet && h < level - 0.02) || ground.blocked(x + t * vx, y + t * vy, h, r)) {
					duration = t;
					break;
				}
			}
			if (duration < 0.08) continue;
			const first = positions.length / 3;
			for (let j = 0; j < 4; j++) {
				positions.push(x, launch, y);
				normals.push(gravity, wet ? -radius : radius, duration);
				colors.push(vx, vz, vy, born + delay);
			}
			uvs.push(-1, -1, 1, -1, 1, 1, -1, 1);
			indices.push(first, first + 1, first + 2, first, first + 2, first + 3);
		}
		if (!indices.length) return;
		if (active.length === 4) active.shift()!.mesh.dispose();
		const mesh = new Mesh('soil-burst', scene);
		const data = new VertexData();
		Object.assign(data, { positions, normals, uvs, colors, indices });
		data.applyToMesh(mesh);
		mesh.material = material;
		mesh.parent = root;
		mesh.isPickable = false;
		mesh.alwaysSelectAsActiveMesh = true;
		active.push({ mesh, end: born + 2.3 });
	};
}

const vertexSource = /* glsl */ `
precision highp float;
attribute vec3 position, normal;
attribute vec2 uv;
attribute vec4 color;
uniform mat4 worldView, projection;
uniform float seconds;
varying vec2 st;
varying float dust, age, seed, spray;
void main() {
	float t = max(seconds-color.w,0.);
	spray = step(normal.y,0.);
	age = clamp(t/normal.z,0.,1.);
	dust = 1.-step(1.,normal.x);
	seed = fract(dot(color.xyz,vec3(13.2,7.1,9.6)));
	vec3 p = position + color.xyz*t - vec3(0.,normal.x*t*t,0.);
	float a = seed*6.28 + t*mix(12.,.7,dust);
	st = mat2(cos(a),sin(a),-sin(a),cos(a))*uv;
	float r = step(color.w,seconds)*abs(normal.y)*mix(1.-age*.53,.14+1.21*sqrt(age),dust);
	vec4 view = worldView * vec4(p,1.);
	view.xy += uv*r;
	gl_Position = projection*view;
}`;

const fragmentSource = /* glsl */ `
precision highp float;
varying vec2 st;
varying float dust, age, seed, spray;
void main() {
	if (age >= 1.) discard;
	vec3 ochre = mix(vec3(.31,.205,.115), vec3(.76,.57,.39),seed);
	ochre = mix(ochre,mix(vec3(.39,.71,.8),vec3(.94,.99,1.),seed),spray);
	float glow = (1.-spray)*(1.-smoothstep(.0,.2,age));
	if (dust > .5) {
		float edge = length(st) + .12*sin(st.y*9.+seed)*sin(st.x*10.);
		float curl = .76 + .18*cos(st.y*14.+age*5.)*sin(st.x*12.-seed*9.);
		float alpha = (1.-smoothstep(.04,.98,edge))*(1.-age)*.73*curl;
		gl_FragColor = vec4(ochre + vec3(.67,.48,.23)*glow,alpha);
	} else {
		if (abs(st.x)+.5*abs(st.y)>.77 || abs(st.y+.28*st.x)>.55) discard;
		gl_FragColor = vec4(ochre*(.45+.46*step(.0,st.y+st.x*.4)) + vec3(.32,.14,.04)*glow,1.-smoothstep(.78,1.,age));
	}
}`;
