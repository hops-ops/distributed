// Render the plain skinned mesh at the cameras of a capture shoot, as the
// baseline a Gaussian avatar is compared with. Stock three.js materials and
// even light: the game's own shader is not involved.
//
//   node vesper/gaussian/mesh.mjs <shoot dir> <deps> <out dir> <frame>[,<frame>...] [clip] [seconds]
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import { join, resolve } from 'node:path';

const dir = fileURLToPath(new URL('.', import.meta.url));
const [shoot, deps, out, names, clip = '', seconds = '0'] = process.argv.slice(2);
const record = JSON.parse(await readFile(join(shoot, 'shoot.json'), 'utf8'));
const frames = names.split(',').map((name) => {
	const frame = record.frames.find((f) => f.name === name);
	if (!frame) throw Error('No frame ' + name);
	return frame;
});
// What a shoot leaves out and the game draws up close.
const parts = [...record.parts, '^(Flyaways|Hairline)_0$', '^(Lash|Brows|Brow_strands)$'];

async function draw({ record, frames, parts, clip, seconds }) {
	const T = await import('three');
	const { GLTFLoader } = await import('three/addons/loaders/GLTFLoader.js');
	const { RoomEnvironment } = await import('three/addons/environments/RoomEnvironment.js');
	const [width, height] = record.size;
	const renderer = new T.WebGLRenderer({ antialias: true, preserveDrawingBuffer: true });
	renderer.setSize(width, height, false);
	renderer.toneMapping = T.NoToneMapping;
	const { scene: actor, animations } = await new GLTFLoader().loadAsync('/model.glb');
	const scene = new T.Scene().add(actor);
	scene.background = new T.Color(0x808080);
	scene.environment = new T.PMREMGenerator(renderer).fromScene(new RoomEnvironment(), 0.04).texture;
	scene.environmentIntensity = 0.35;
	scene.add(new T.HemisphereLight(0xffffff, 0xdddddd, 1.8));
	scene.traverse((o) => {
		if (!o.isMesh) return;
		o.frustumCulled = false;
		if (o.material.alphaTest) Object.assign(o.material, { alphaToCoverage: true });
	});
	const mixer = new T.AnimationMixer(actor);
	if (clip) {
		mixer.clipAction(animations.find((a) => a.name === clip)).play();
		mixer.setTime(seconds);
	}
	const camera = new T.PerspectiveCamera(record.fov, width / height, 0.05, 20);
	camera.matrixAutoUpdate = false;
	const images = [];
	for (const frame of frames) {
		camera.matrix.fromArray(frame.view).invert();
		camera.matrixWorldNeedsUpdate = true;
		renderer.render(scene, camera);
		images.push(renderer.domElement.toDataURL('image/png').split(',')[1]);
	}
	return images;
}

// The scenes of the file are outfits. Show the dressed actor instead.
function dress(glb) {
	const length = glb.readUInt32LE(12);
	const doc = JSON.parse(glb.subarray(20, 20 + length));
	const shown = (name) => parts.some((p) => new RegExp(p).test(name));
	const roots = doc.scenes[0].nodes.filter((i) => doc.nodes[i].mesh === undefined);
	const meshes = doc.nodes.flatMap((n, i) => (n.mesh !== undefined && shown(n.name) ? [i] : []));
	doc.scenes = [{ nodes: [...roots, ...meshes] }];
	doc.scene = 0;
	let json = Buffer.from(JSON.stringify(doc));
	json = Buffer.concat([json, Buffer.alloc((4 - (json.length % 4)) % 4, 0x20)]);
	const header = Buffer.from(glb.subarray(0, 20));
	header.writeUInt32LE(glb.length - length + json.length, 8);
	header.writeUInt32LE(json.length, 12);
	return Buffer.concat([header, json, glb.subarray(20 + length)]);
}

const require = createRequire(resolve(deps, 'package.json'));
const { chromium } = require('playwright');
const glb = dress(await readFile(resolve(dir, '..', record.model + '.glb')));
const browser = await chromium.launch({
	headless: true,
	args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--ignore-gpu-blocklist']
});
const page = await browser.newPage();
page.on('pageerror', (e) => console.error(e));
await page.route('http://mesh.invalid/**', async (route) => {
	const { pathname } = new URL(route.request().url());
	const map = { imports: { three: '/three/build/three.module.js', 'three/addons/': '/three/examples/jsm/' } };
	if (pathname === '/')
		return route.fulfill({ body: `<!doctype html><script type="importmap">${JSON.stringify(map)}</script>`, contentType: 'text/html' });
	if (pathname === '/model.glb') return route.fulfill({ body: glb, contentType: 'model/gltf-binary' });
	if (pathname.startsWith('/three/'))
		return route.fulfill({
			body: await readFile(join(resolve(deps, 'node_modules/three'), pathname.slice(7))),
			contentType: 'text/javascript'
		});
	return route.fulfill({ status: 404 });
});
await page.goto('http://mesh.invalid/');
const images = await page.evaluate(draw, { record, frames, parts, clip, seconds: Number(seconds) });
await browser.close();
await mkdir(out, { recursive: true });
for (const [i, frame] of frames.entries())
	await writeFile(join(out, `${record.shoot}_${frame.name}${clip && `_${clip}_${seconds}`}.png`), Buffer.from(images[i], 'base64'));
console.log(images.length + ' frames in ' + out);
