import { ShaderMaterial } from '@babylonjs/core/Materials/shaderMaterial.js';
import type { Scene } from '@babylonjs/core/scene.js';

/** One material for the freshly exposed banks and the underside of the
 * road. The intact turf retains its own textures and lighting. Room-local
 * coordinates and a 40 m period keep the grain fixed across handoffs. */
export function exposedRock(scene: Scene) {
	const rock = new ShaderMaterial('exposed-rock', scene, { vertexSource, fragmentSource }, {
		attributes: ['position', 'normal', 'color'],
		uniforms: ['worldView', 'worldViewProjection', 'horizon', 'fogNear', 'fogFar', 'daylight']
	});
	scene.onBeforeRenderObservable.add(() => {
		rock.setFloat('daylight', Math.min(1, scene.lights[0]?.intensity ?? 0.7));
		rock.setColor3('horizon', scene.fogColor);
		rock.setFloat('fogNear', scene.fogStart);
		rock.setFloat('fogFar', scene.fogEnd);
	});
	return rock;
}

const vertexSource = /* glsl */ `
precision highp float;
attribute vec3 position;
attribute vec3 normal;
attribute vec4 color;
uniform mat4 worldView;
uniform mat4 worldViewProjection;
varying vec3 stone;
varying vec3 up;
varying vec3 sampleData;
varying float distanceToEye;
void main() {
	stone = position;
	up = normal;
	sampleData = color.rgb;
	distanceToEye = length((worldView * vec4(position, 1.)).xyz);
	gl_Position = worldViewProjection * vec4(position, 1.);
}`;

const fragmentSource = /* glsl */ `
precision highp float;
varying vec3 stone;
varying vec3 up;
varying vec3 sampleData;
varying float distanceToEye;
uniform vec3 horizon;
uniform float daylight, fogNear, fogFar;

float hash(vec2 cell) {
	vec3 p = fract(mod(cell.xyx,40.) * vec3(.1031,.1030,.0973));
	p += dot(p,p.yzx + 33.33);
	return fract((p.x+p.y)*p.z);
}
float grain(vec2 uv) {
	vec2 f = fract(uv), i = floor(uv);
	f = f*f*(3.-2.*f);
	return mix(mix(hash(i),hash(i+vec2(1,0)),f.x),
		mix(hash(i+vec2(0,1)),hash(i+vec2(1,1)),f.x),f.y);
}

float mineral(vec3 point, vec3 weights) {
	return dot(vec3(grain(point.zy), grain(point.xz), grain(point.xy)), weights);
}

void main() {
	vec3 n = normalize(up);
	// Blend projections as the bank curls from a flat floor into a wall.
	// The grain must stay continuous when two slope components tie.
	vec3 w = n*n;
	w *= w;
	w /= dot(w, vec3(1.));
	float body = mineral(stone*2., w);
	float grit = mineral(stone*16., w)-.5;
	float coarse = mineral(stone*6. + body*.4, w);
	float fine = mineral(stone*63., w)-.5;
	float band = 4.3*stone.y + body*.49 + coarse*.19 + grit*.09;
	float line = abs(fract(band)-.5);
	float seam = smoothstep(.422,.495,line) * (.52+.48*coarse) * (1.-abs(n.y));
	float depth = sampleData.x;
	float cover = sampleData.y;
	vec3 clay = mix(vec3(.32,.198,.105), vec3(.64,.404,.24),coarse);
	vec3 slate = mix(vec3(.191,.172,.151), vec3(.46,.413,.354),body);
	vec3 color = mix(clay,slate,smoothstep(.31,1.35, depth + .46*grit + body*.2));
	color += vec3(.141,.127,.104)*(coarse-.5 + .8*grit + fine*.54);
	color *= 1. - seam*.63 + .10*sin(floor(band)*17.3);
	float light = max(dot(n,vec3(.33,.74,.58)),0.);
	float sky = .62 + daylight*.33 + light*.32;
	float bounce = .58 + .14*n.y + .11*daylight;
	color *= mix(sky,bounce,cover);
	color *= 1. - .21*sampleData.z;
	float fog = smoothstep(fogNear,max(fogNear+.01,fogFar),distanceToEye);
	gl_FragColor = vec4(mix(color,horizon,fog),1.);
}`;
