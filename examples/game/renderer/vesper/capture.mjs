// Render a Vesper model as control passes for a generated capture session.
// A generative model films a person who follows the depth and normal passes.
// The coordinate pass says which point of the skin atlas each pixel shows,
// so the footage projects back onto the mesh without reconstruction.
//
//   node vesper/capture.mjs <shoot> [model] [deps] [out]
//
// deps holds node_modules with three@0.188.0 and playwright. The default is
// target/capture. The passes go to <out>/<model>/<shoot>, default target/capture.
import assert from 'node:assert/strict';
import { readFile, writeFile, mkdir } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { resolve, join } from 'node:path';
import { encode } from './png.mjs';

const dir = fileURLToPath(new URL('.', import.meta.url));
const cache = resolve(dir, '../target/capture');

// Where a point of the jeans lies on their atlas: each leg unrolls about the line from
// hip to knee to ankle and opens at the inseam. Keep this in step with vesper_leg in
// ../src/render/avatar/cloth.wgsl.
const legs = `
	vec2 fabric(vec3 p) {
		vec2 low = mix(vec2(.185, -.054), vec2(.145, -.01), clamp((p.y - .084) / .416, 0., 1.));
		vec2 axis = mix(low, vec2(.103, .024), clamp((p.y - .5) / .439, 0., 1.));
		float turn = atan(p.z - axis.y, abs(p.x) - axis.x) / 6.2831853 + .5;
		return vec2((p.x < 0. ? .5 : 0.) + .5 * turn, clamp((p.y - .06) / 1.02, 0., 1.));
	}`;

// Kael as the actor shoots film him, in a jacket over a vest and jeans.
const actor = [
	/^(Face|Body_(0|16))$/, /^Eyes$/, /^Mouth$/, /^Windswept$/, /^Beard$/,
	/^coat_4_/, /^Liner_Top_Textile$/, /^Jeans/
];

// Angles are degrees. Azimuth 0 faces the character and turns to its left.
// A subject is the part of the body the camera frames. Each view keeps one
// depth range for the whole shoot, so a video model sees stable brightness.
export const shoots = {
	// Whole body at rest, for large-scale skin colour and body hair.
	turntable: { subject: 'body', size: [1536, 2048], frames: 24, fov: 30, elevation: [0] },
	// Head and neck: complexion, scalp and beard growth.
	head: { subject: 'head', size: [1536, 1536], frames: 16, fov: 20, elevation: [0, 65, 30, -25] },
	// One held pose per facial control, for wrinkle and fold maps.
	expressions: { subject: 'head', size: [1536, 1536], frames: 3, fov: 20, elevation: [0], sweep: 90, poses: true },
	// The same orbit as continuous motion, for a video model.
	orbit: { subject: 'body', size: [720, 1280], frames: 81, fov: 30, elevation: [0] },
	// Closer passes over the body, for chest, arm and leg hair. span is the
	// slice of the standing body in frame, as shares of its height. wide is
	// the orbit's radius in metres. aside moves the orbit's axis that many
	// metres to the character's left: an arm is seen from the front and back.
	torso: { subject: 'body', span: [0.5, 0.9], wide: 0.36, size: [1536, 1536], frames: 16, fov: 30, elevation: [0] },
	legs: { subject: 'body', span: [0, 0.53], wide: 0.34, size: [1152, 1536], frames: 16, fov: 30, elevation: [0] },
	'left-arm': { subject: 'body', span: [0.44, 0.84], wide: 0.36, aside: 0.46, size: [1536, 1536], frames: 2, fov: 30, elevation: [0] },
	'right-arm': { subject: 'body', span: [0.44, 0.84], wide: 0.36, aside: -0.46, size: [1536, 1536], frames: 2, fov: 30, elevation: [0] },
	// A garment as worn, for its fabric. wear lists the meshes in frame and
	// the first entry is the garment's shell: its pixels carry fabric
	// coordinates. Buttons are trim and keep their own.
	jacket: {
		subject: 'body',
		span: [0.5, 1],
		wide: 0.62,
		size: [1536, 1536],
		frames: 8,
		fov: 30,
		// The raised ring sees the shoulders and the yoke, level views graze them.
		elevation: [0, 40],
		wear: [/^coat_4_Shell_Textile$/, /^(Face|Body_(0|16))$/, /^Eyes$/, /^Mouth$/, /^coat_4_/, /^Liner_Top_Textile$/, /^Jeans/]
	},
	// Jeans over a vest, so that nothing hides their waist. three.js writes _ for a space.
	jeans: {
		subject: 'body',
		span: [0, 0.55],
		wide: 0.34,
		size: [1152, 1536],
		frames: 8,
		fov: 30,
		elevation: [0],
		wear: [/^Jeans/, /^(Face|Body_(0|16|32|96|128|160|224))$/, /^Liner_Top_Textile$/, /^Sneakers/],
		chart: legs
	},
	// A whole dressed person, for the beard, which has no atlas of its own: vesper/footage
	// finds every pixel by its depth, so the parts only say what it shows.
	actor: { subject: 'body', span: [0.5, 1], wide: 0.62, size: [1536, 1536], frames: 16, fov: 30, elevation: [0], wear: actor },
	// The same from above, for the crown and the shoulders.
	'actor-high': { subject: 'body', span: [0.5, 1], wide: 0.62, size: [1536, 1536], frames: 8, fov: 30, elevation: [35], wear: actor },
	// The head closer up. reach is half the depth range where wide would clip the shoulders.
	'actor-head': { subject: 'body', span: [0.86, 1], wide: 0.13, reach: 0.3, size: [1536, 1536], frames: 16, fov: 20, elevation: [0, 35], wear: actor }
};

// Where a point of a garment lies on its fabric atlas, from its rest position
// in metres (TEXCOORD_1 and the first half of TEXCOORD_2). The trunk unrolls
// about the spine and opens at the front. Each sleeve unrolls about the line
// from shoulder to elbow to wrist and opens under the arm. Keep this in step
// with vesper_fabric in ../src/render/avatar/cloth.wgsl.
export const fabric = `
	vec2 fabric(vec3 p) {
		vec3 q = vec3(abs(p.x), p.y, p.z);
		vec3 shoulder = vec3(.19, 1.47, -.015), elbow = vec3(.387, 1.272, -.03), wrist = vec3(.579, 1.092, .035);
		bool fore = dot(q - elbow, wrist - elbow) > 0.;
		vec3 from = fore ? elbow : shoulder;
		vec3 axis = normalize((fore ? wrist : elbow) - from);
		float along = dot(q - from, axis);
		vec3 radius = q - from - along * axis;
		along += fore ? distance(shoulder, elbow) : 0.;
		bool trunk = along < 0. && abs(p.z - shoulder.z) > .03;
		if (length(radius) > .095 || along < -.14 || trunk)
			return vec2(atan(p.x, .02 - p.z) / 6.2831853 + .5, .55 * clamp((p.y - .95) / .75, 0., 1.));
		vec3 outward = normalize(cross(vec3(0., 0., 1.), axis));
		float turn = atan(dot(radius, cross(axis, outward)), dot(radius, outward)) / 6.2831853 + .5;
		return vec2((p.x < 0. ? .5 : 0.) + .5 * turn, .55 + .45 * clamp((along + .14) / .72, 0., 1.));
	}`;

// Skin meshes share the GNM atlas in TEXCOORD_0. The other parts are in
// frame so the model sees a whole person. Their coordinates mean nothing.
const parts = [/^(Face|Body_\d+)$/, /^Eyes$/, /^Mouth$/, /^Toes$/, /^Boxers$/];
// She wears her sports top as well.
const base = { kael: parts, lyra: [...parts, /^Sports_top$/] };

// Keep the rig and the capture subject. One scene, no clips: the shoot
// poses the facial controls itself and the body rests in its bind A-pose.
function subject(glb, parts) {
	const part = (name) => parts.findIndex((p) => p.test(name)) + 1;
	const length = glb.readUInt32LE(12);
	const doc = JSON.parse(glb.subarray(20, 20 + length));
	const roots = doc.scenes[0].nodes.filter((i) => doc.nodes[i].mesh === undefined);
	const meshes = doc.nodes.flatMap((n, i) => (n.mesh !== undefined && part(n.name) ? [i] : []));
	assert.ok(meshes.some((i) => doc.nodes[i].name === 'Face'));
	doc.scenes = [{ name: 'Capture', nodes: [...roots, ...meshes] }];
	doc.scene = 0;
	doc.animations = [];
	let json = Buffer.from(JSON.stringify(doc));
	json = Buffer.concat([json, Buffer.alloc((4 - (json.length % 4)) % 4, 0x20)]);
	const rest = glb.subarray(20 + length);
	const header = Buffer.alloc(20);
	header.write('glTF', 'latin1');
	header.writeUInt32LE(2, 4);
	header.writeUInt32LE(20 + json.length + rest.length, 8);
	header.writeUInt32LE(json.length, 12);
	header.write('JSON', 16, 'latin1');
	return Buffer.concat([header, json, rest]);
}

// Runs in the page. Returns the frame list after posting every pass.
async function film({ shoot, parts, fabric }) {
	const T = await import('three');
	const { GLTFLoader } = await import('three/addons/loaders/GLTFLoader.js');
	const [width, height] = shoot.size;
	const renderer = new T.WebGLRenderer({ antialias: false, alpha: true });
	renderer.setSize(width, height, false);
	renderer.setClearColor(0, 0);
	const { scene } = await new GLTFLoader().loadAsync('/subject.glb');
	scene.updateMatrixWorld(true);

	// Channel meanings by pass. 0: depth, 1: view normal, 2: atlas coordinate.
	const material = new T.ShaderMaterial({
		uniforms: {
			pass: { value: 0 },
			id: { value: 0 },
			claim: { value: 1 },
			worn: { value: Number(!!shoot.wear) },
			range: { value: new T.Vector2() }
		},
		vertexShader: `
			#include <common>
			#include <morphtarget_pars_vertex>
			#include <skinning_pars_vertex>
			attribute vec2 uv1;
			attribute vec2 uv2;
			varying vec3 vNormal;
			varying vec2 vUv;
			varying vec3 vRest;
			varying float vDepth;
			void main() {
				vRest = vec3(uv1, uv2.x);
				#include <beginnormal_vertex>
				#include <morphnormal_vertex>
				#include <skinbase_vertex>
				#include <skinnormal_vertex>
				#include <defaultnormal_vertex>
				#include <begin_vertex>
				#include <morphtarget_vertex>
				#include <skinning_vertex>
				#include <project_vertex>
				vNormal = transformedNormal;
				vUv = uv;
				vDepth = -mvPosition.z;
			}`,
		fragmentShader: `
			uniform float pass;
			uniform float id;
			uniform float claim;
			uniform float worn;
			uniform vec2 range;
			varying vec3 vNormal;
			varying vec2 vUv;
			varying vec3 vRest;
			varying float vDepth;
			${fabric}
			void main() {
				vec3 n = normalize(vNormal) * (gl_FrontFacing ? 1. : -1.);
				if (pass < .5) gl_FragColor = vec4(vec3(1. - (vDepth - range.x) / (range.y - range.x)), 1.);
				else if (pass < 1.5) gl_FragColor = vec4(n * .5 + .5, 1.);
				else gl_FragColor = vec4(worn > .5 ? fabric(vRest) : vUv, id / 255., n.z * claim);
			}`,
		side: T.DoubleSide
	});
	const meshes = [];
	scene.traverse((o) => {
		if (!o.isMesh) return;
		const id = parts.findIndex((p) => new RegExp(p).test(o.name)) + 1;
		o.frustumCulled = false;
		o.material = material;
		// A head shoot cuts the shoulders off at the frame's edge, where a
		// generated picture is at its worst. They face nothing there, so no
		// footage of them reaches the atlas and a body shoot paints them.
		const claim = shoot.subject === 'head' && o.name !== 'Face' ? 0 : 1;
		// Only parts with a rest chart have it, and strands have no
		// coordinates at all. Give the others something to read.
		const blank = o.geometry.attributes.uv ?? new T.BufferAttribute(new Float32Array(o.geometry.attributes.position.count * 2), 2);
		for (const name of ['uv1', 'uv2']) if (!o.geometry.attributes[name]) o.geometry.setAttribute(name, blank);
		o.onBeforeRender = () => {
			material.uniforms.id.value = id;
			material.uniforms.claim.value = claim;
			material.uniformsNeedUpdate = true;
		};
		meshes.push(o);
	});

	// Without its part a mesh would pass for the backdrop.
	const absent = parts.filter((p) => !meshes.some((o) => new RegExp(p).test(o.name)));
	if (absent.length) throw Error('No mesh is called ' + absent.join(' or '));

	// Frame the rest shape. Skinned bounds equal the geometry at bind.
	// The camera orbits a vertical axis, so fit the cylinder around it.
	// The face mesh runs down the neck, so a head is placed from the eyes:
	// the skull centre sits behind them and an adult head fits these metres.
	const box = new T.Box3();
	for (const o of meshes) {
		if (shoot.subject === 'head' && o.name !== 'Eyes') continue;
		o.geometry.computeBoundingBox();
		box.union(o.geometry.boundingBox.clone().applyMatrix4(o.matrixWorld));
	}
	const sphere = box.getBoundingSphere(new T.Sphere());
	let tall = (box.max.y - box.min.y) / 2;
	let wide = Math.hypot(box.max.x - box.min.x, box.max.z - box.min.z) / 2;
	if (shoot.subject === 'head') {
		sphere.center.z -= 0.085;
		tall = 0.14;
		wide = 0.125;
	}
	if (shoot.span) {
		const height = box.max.y - box.min.y;
		sphere.center.y = box.min.y + (height * (shoot.span[0] + shoot.span[1])) / 2;
		tall = (height * (shoot.span[1] - shoot.span[0])) / 2;
		wide = shoot.wide ?? wide;
		sphere.center.x += shoot.aside ?? 0;
	}
	const camera = new T.PerspectiveCamera(shoot.fov, width / height, 0.05, 20);
	const slope = Math.tan(T.MathUtils.degToRad(shoot.fov / 2));
	// The tilted cylinder is tallest in frame at some elevation between level and overhead.
	const high = Math.max(
		...shoot.elevation.map((e) => {
			const tilt = T.MathUtils.degToRad(Math.abs(e));
			return tall * Math.cos(tilt) + wide * Math.sin(tilt);
		})
	);
	const margin = shoot.subject === 'head' ? 1.12 : 1.06;
	const distance = wide + margin * Math.max(high / slope, wide / (slope * camera.aspect));
	// Depth spans the orbit cylinder: white at its near side, black behind.
	const reach = shoot.reach ?? (shoot.subject === 'head' ? 2 * wide : wide);
	material.uniforms.range.value.set(distance - reach, distance + reach);
	camera.near = Math.max(0.05, distance - 1.5);
	camera.far = distance + 1.5;
	camera.updateProjectionMatrix();

	const face = meshes.find((o) => o.name === 'Face');
	// All but the two that are of the shape.
	const controls = Object.keys(face.morphTargetDictionary).slice(0, -2);
	const poses = shoot.poses ? ['Rest', ...controls] : ['Rest'];
	const target = new T.WebGLRenderTarget(width, height, { type: T.FloatType, format: T.RGBAFormat });
	const pixels = new Float32Array(width * height * 4);
	const frames = [];
	for (const pose of poses)
		for (const elevation of shoot.elevation)
			for (let i = 0; i < shoot.frames; i++) {
				for (const o of meshes)
					if (o.morphTargetDictionary)
						for (const [name, slot] of Object.entries(o.morphTargetDictionary))
							o.morphTargetInfluences[slot] = Number(name === pose);
				const sweep = shoot.sweep ?? 360;
				const turn = sweep === 360 ? (i / shoot.frames) * 360 : (i / (shoot.frames - 1) - 0.5) * sweep;
				const a = T.MathUtils.degToRad(turn),
					e = T.MathUtils.degToRad(elevation);
				camera.position
					.set(Math.sin(a) * Math.cos(e), Math.sin(e), Math.cos(a) * Math.cos(e))
					.multiplyScalar(distance)
					.add(sphere.center);
				camera.lookAt(sphere.center);
				camera.updateMatrixWorld(true);
				const name = [pose, elevation, String(i).padStart(3, '0')].join('_');
				for (const [pass, label] of ['depth', 'normal', 'atlas'].entries()) {
					material.uniforms.pass.value = pass;
					renderer.setRenderTarget(target);
					renderer.clear();
					renderer.render(scene, camera);
					renderer.readRenderTargetPixels(target, 0, 0, width, height, pixels);
					// Top row first. Depth is 16-bit grey, the normal 8-bit
					// color and the atlas 16-bit u, v, part and facing.
					const wide = label !== 'normal';
					const channels = label === 'depth' ? 1 : label === 'normal' ? 3 : 4;
					const out = new Uint8Array(width * height * channels * (wide ? 2 : 1));
					const view = new DataView(out.buffer);
					for (let y = 0, p = 0; y < height; y++)
						for (let x = 0; x < width; x++) {
							const q = ((height - 1 - y) * width + x) * 4;
							const covered = label !== 'atlas' || pixels[q + 2] !== 0;
							for (let c = 0; c < channels; c++, p++) {
								let v = pixels[q + c];
								if (label === 'atlas' && c === 2) v = (v * 255) / 65535;
								v = covered ? Math.min(1, Math.max(0, v)) : 0;
								if (wide) view.setUint16(p * 2, Math.round(v * 65535));
								else out[p] = Math.round(v * 255);
							}
						}
					const reply = await fetch(`/pass/${name}.${label}.png?channels=${channels}&depth=${wide ? 16 : 8}`, {
						method: 'POST',
						body: out
					});
					if (!reply.ok) throw Error('Could not store ' + name);
				}
				frames.push({ name, pose, elevation, turn, view: camera.matrixWorldInverse.toArray() });
			}
	return {
		frames,
		controls,
		distance,
		center: sphere.center.toArray(),
		projection: camera.projectionMatrix.toArray(),
		revision: T.REVISION
	};
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
	const [label = 'turntable', model = 'kael', deps = cache, folder = cache] = process.argv.slice(2);
	const shoot = shoots[label];
	if (!shoot) throw Error('Choose a shoot: ' + Object.keys(shoots).join(', '));
	const require = createRequire(resolve(deps, 'package.json'));
	const three = resolve(deps, 'node_modules/three');
	const { chromium } = require('playwright');
	const out = join(resolve(folder), model, label);
	await mkdir(out, { recursive: true });
	const worn = shoot.wear ?? base[model];
	const glb = subject(await readFile(resolve(dir, model + '.glb')), worn);
	const [width, height] = shoot.size;

	// Software rendering keeps the passes independent of the graphics card.
	const browser = await chromium.launch({
		headless: true,
		args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--ignore-gpu-blocklist']
	});
	const page = await browser.newPage();
	page.on('pageerror', (e) => console.error(e));
	const writes = [];
	await page.route('http://capture.invalid/**', async (route) => {
		const url = new URL(route.request().url());
		const reply = (body, contentType) => route.fulfill({ body, contentType });
		if (url.pathname === '/') {
			const map = { imports: { three: '/three/build/three.module.js', 'three/addons/': '/three/examples/jsm/' } };
			return reply(`<!doctype html><script type="importmap">${JSON.stringify(map)}</script>`, 'text/html');
		}
		if (url.pathname === '/subject.glb') return reply(glb, 'model/gltf-binary');
		if (url.pathname.startsWith('/three/'))
			return reply(await readFile(join(three, url.pathname.slice(7))), 'text/javascript');
		if (url.pathname.startsWith('/pass/')) {
			const channels = Number(url.searchParams.get('channels'));
			const depth = Number(url.searchParams.get('depth'));
			const file = join(out, url.pathname.slice(6));
			writes.push(writeFile(file, encode(width, height, channels, depth, route.request().postDataBuffer())));
			return reply('', 'text/plain');
		}
		return route.fulfill({ status: 404 });
	});
	await page.goto('http://capture.invalid/');
	const result = await page.evaluate(film, { shoot: { ...shoot, wear: !!shoot.wear }, parts: worn.map((p) => p.source), fabric: shoot.chart ?? fabric });
	await Promise.all(writes);
	await browser.close();
	assert.equal(result.revision, '188');
	const { wear, chart, ...framing } = shoot;
	const record = { model, shoot: label, ...framing, parts: worn.map((p) => p.source), ...result };
	await writeFile(join(out, 'shoot.json'), JSON.stringify(record, null, '\t') + '\n');
	console.log(`${result.frames.length} frames of ${model} ${label} in ${out}`);
}
