// Wildlife for Mob Pit from animaJS (MIT). Run by ../build.sh:
//
//   node fauna/bundle.mjs <public dir>...
//
// Writes <public dir>/fauna/ with the animaJS runtime as browser ES modules,
// one GLB per species and level, a coat picture for the textured ones, and
// the notices that must travel with them.
// Sources are fetched once per machine. Git checks the animaJS tree against
// the commit id below, and the three.js tarball against its npm integrity.
// Only Node and git are needed: this runs before any `npm ci`.
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { constants } from 'node:fs';
import { copyFile, mkdir, readdir, readFile, rename, rm, stat, writeFile } from 'node:fs/promises';
import { homedir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { gzipSync } from 'node:zlib';

import { coarsen, splitGlb } from './split.mjs';

export const ANIMAJS = {
	url: 'https://github.com/maxliebscher/animaJS.git',
	commit: '37f67279c30b82f9ef2fbeb13f2a34c9e31202c8'
};
export const THREE = {
	version: '0.185.1',
	url: 'https://registry.npmjs.org/three/-/three-0.185.1.tgz',
	integrity: 'sha512-5aojFCXKwnjBRZvUnt3WFfEcvUJgkN5LlijRFN95hMy8WVkG4I0QNcJE+OuWvuJ0bOdStrbfXn0pkd6/QyiAlg=='
};
// Bump when `prepare` or `withheld` changes what is written.
const LAYOUT = 3;
const INDEX = 'index.json';
const SCULPTS = 'extras/sculpts';

/** Packs the client cannot draw yet. Insects need the leg and wing writers of
 * animaJS's drawing layer. The others use skins synthesised at load. */
export const withheld = (file) => file.startsWith('insects') || /^animals-(freshwater|marine|coast)(-far)?\.glb$/.test(file);

const cache = process.env.MOBPIT_FAUNA_CACHE ?? join(process.env.XDG_CACHE_HOME ?? join(homedir(), '.cache'), 'mobpit-fauna');
const run = (cwd, command, ...args) => execFileSync(command, args, { cwd, stdio: ['ignore', 'ignore', 'inherit'] });
const exists = (path) => stat(path).then(() => true, () => false);

/** Build `name` in the cache once. A crash leaves only a temporary folder. */
async function once(name, build) {
	const dir = join(cache, name);
	if (await exists(join(dir, '.complete'))) return dir;
	const draft = `${dir}.${process.pid}.tmp`;
	await rm(draft, { recursive: true, force: true });
	await mkdir(draft, { recursive: true });
	await build(draft);
	await writeFile(join(draft, '.complete'), '');
	// A finished folder is never replaced: another build may be reading it.
	try {
		await rename(draft, dir);
	} catch (error) {
		// A concurrent build finished first. Its result is the same.
		await rm(draft, { recursive: true, force: true });
		if (!(await exists(join(dir, '.complete')))) throw error;
	}
	return dir;
}

/** A server refuses a download now and then, and that must not end a build or a
 * deploy. Try again after so many seconds each. */
export async function patiently(load, waits = [5, 20, 60]) {
	for (const wait of waits) {
		try {
			return await load();
		} catch (error) {
			console.error(`${error.message.split('\n')[0]}: trying again in ${wait} s`);
			await sleep(1000 * wait);
		}
	}
	return load();
}

const animajs = () => once(`animajs-${ANIMAJS.commit}`, async (dir) => {
	run(dir, 'git', 'init', '--quiet');
	await patiently(() => run(dir, 'git', 'fetch', '--quiet', '--depth', '1', ANIMAJS.url, ANIMAJS.commit));
	run(dir, 'git', '-c', 'advice.detachedHead=false', 'checkout', '--quiet', 'FETCH_HEAD');
	const head = execFileSync('git', ['rev-parse', 'HEAD'], { cwd: dir, encoding: 'utf8' }).trim();
	if (head !== ANIMAJS.commit) throw new Error(`animaJS checkout is ${head}, expected ${ANIMAJS.commit}`);
	await rm(join(dir, '.git'), { recursive: true });
});

const three = () => once(`three-${THREE.version}`, async (dir) => {
	const bytes = await patiently(async () => {
		const response = await fetch(THREE.url);
		if (!response.ok) throw new Error(`${THREE.url} returned HTTP ${response.status}`);
		return Buffer.from(await response.arrayBuffer());
	});
	const digest = 'sha512-' + createHash('sha512').update(bytes).digest('base64');
	if (digest !== THREE.integrity) throw new Error(`three.js tarball is ${digest}, expected ${THREE.integrity}`);
	await writeFile(join(dir, 'three.tgz'), bytes);
	run(dir, 'tar', '-xzf', 'three.tgz', '--strip-components=1');
	await rm(join(dir, 'three.tgz'));
});

/** Point the bare `three` specifiers at files beside the module. */
export function relink(source, core, addons) {
	return source.replace(/(\bfrom\s*)(['"])three(\/addons\/[^'"]+)?\2/g, (_, from, quote, addon) => `${from}${quote}${addon ? addons + addon.slice(8) : core}${quote}`);
}

/** The finished `fauna/` folder, built once per source pair. */
const prepare = async () => {
	const [anima, engine] = await Promise.all([animajs(), three()]);
	return once(`fauna-${LAYOUT}-${ANIMAJS.commit.slice(0, 12)}-three-${THREE.version}`, async (out) => {
		await Promise.all(['anima', 'three/loaders', 'three/utils', 'glb'].map((dir) => mkdir(join(out, dir), { recursive: true })));
		for (const name of await readdir(join(anima, 'src'))) {
			if (!name.endsWith('.js')) continue;
			const source = await readFile(join(anima, 'src', name), 'utf8');
			await writeFile(join(out, 'anima', name), relink(source, '../three/three.core.min.js', '../three/'));
		}
		await copyFile(join(engine, 'build/three.core.min.js'), join(out, 'three/three.core.min.js'));
		for (const addon of ['loaders/GLTFLoader.js', 'utils/BufferGeometryUtils.js', 'utils/SkeletonUtils.js']) {
			const source = await readFile(join(engine, 'examples/jsm', addon), 'utf8');
			await writeFile(join(out, 'three', addon), relink(source, '../three.core.min.js', '../'));
		}
		const species = {};
		const pack = async (path, entry) => {
			for (const [key, glb, { far, picture }] of splitGlb(await readFile(path))) {
				// Not `.gz`: a server would take that for a copy of another file.
				const packed = gzipSync(coarsen(glb), { level: 9 });
				await writeFile(join(out, 'glb', far ? `${key}-far.glbz` : `${key}.glbz`), packed);
				entry(key)[far ? 'far' : 'near'] = packed.length;
				if (!picture) continue;
				if (far) throw new Error(`${key}: a picture on the far level`);
				await writeFile(join(out, 'glb', `${key}.jpg`), picture);
				entry(key).coat = picture.length;
			}
		};
		for (const file of (await readdir(join(anima, 'assets'))).sort()) {
			if (file.endsWith('.glb') && !withheld(file)) await pack(join(anima, 'assets', file), (key) => (species[key] ??= {}));
		}
		// Twelve species have a textured model as well. It takes the place of
		// the plain one: same key, same joints, both levels in one file.
		for (const file of (await readdir(join(anima, SCULPTS))).sort()) {
			if (!file.endsWith('.glb')) continue;
			const sculpted = {};
			await pack(join(anima, SCULPTS, file), (key) => {
				if (!species[key]) throw new Error(`a sculpt of ${key}, which no pack holds`);
				return (sculpted[key] ??= {});
			});
			Object.assign(species, sculpted);
		}
		const incomplete = Object.entries(species).filter(([, sizes]) => !sizes.near || !sizes.far).map(([key]) => key);
		if (incomplete.length) throw new Error(`animaJS species without both levels: ${incomplete.join(', ')}`);
		for (const [from, to] of [
			['LICENSE', 'ANIMAJS-LICENSE.txt'],
			['THIRD_PARTY.md', 'ANIMAJS-THIRD_PARTY.md'],
			['docs/MOTION.md', 'ANIMAJS-MOTION.md']
		]) await copyFile(join(anima, from), join(out, to));
		await copyFile(join(engine, 'LICENSE'), join(out, 'THREE-LICENSE.txt'));
		await writeFile(join(out, INDEX), JSON.stringify({ source: ANIMAJS.url, commit: ANIMAJS.commit, three: THREE.version, layout: LAYOUT, species }));
	});
};

async function files(root, dir = '') {
	const found = [];
	for (const entry of await readdir(join(root, dir), { withFileTypes: true })) {
		const path = dir ? `${dir}/${entry.name}` : entry.name;
		if (entry.isDirectory()) found.push(...(await files(root, path)));
		else if (entry.name !== '.complete') found.push(path);
	}
	return found;
}

/** Mirror `from` into `to`. The index names the sources, so files of the
 * same bundle stay. It is copied last: an interrupted copy starts again.
 * Where the file system can share blocks a copy takes no space. */
async function mirror(from, to) {
	const index = (dir) => readFile(join(dir, INDEX), 'utf8').catch(() => null);
	const same = (await index(from)) === (await index(to));
	const wanted = (await files(from)).sort((a, b) => (a === INDEX) - (b === INDEX));
	for (const path of wanted) {
		const [source, target] = [await stat(join(from, path)), await stat(join(to, path)).catch(() => null)];
		if (same && target?.size === source.size) continue;
		await mkdir(dirname(join(to, path)), { recursive: true });
		await copyFile(join(from, path), join(to, path), constants.COPYFILE_FICLONE);
	}
	if (!(await exists(to))) return;
	const keep = new Set(wanted);
	for (const path of await files(to)) if (!keep.has(path)) await rm(join(to, path));
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
	const targets = process.argv.slice(2);
	if (!targets.length) throw new Error('usage: node fauna/bundle.mjs <public dir>...');
	const fauna = await prepare();
	for (const target of targets) await mirror(fauna, join(resolve(target), 'fauna'));
	const { species } = JSON.parse(await readFile(join(fauna, 'index.json'), 'utf8'));
	console.log(`fauna: ${Object.keys(species).length} species from animaJS ${ANIMAJS.commit.slice(0, 12)}`);
}
