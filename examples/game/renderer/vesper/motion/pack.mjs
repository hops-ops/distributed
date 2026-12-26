// Offline compiler. Only the checked-in, skeleton-free bank goes into WASM.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFile, writeFile, mkdir } from 'node:fs/promises';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { resolve } from 'node:path';
import { style } from './style.mjs';
import { mesh } from './mesh.mjs';

const dir = fileURLToPath(new URL('.', import.meta.url));
const cache = resolve(dir, '../../target/motion');
await mkdir(cache, { recursive: true });
const modules = pathToFileURL(resolve(process.argv[2] || cache, 'node_modules/three') + '/');
const THREE = await import(new URL('build/three.module.js', modules));
const { GLTFLoader } = await import(new URL('examples/jsm/loaders/GLTFLoader.js', modules));
const { MeshoptDecoder } = await import(new URL('examples/jsm/libs/meshopt_decoder.module.js', modules));
assert.equal(THREE.REVISION, '188');

// Layout shared with src/motion_bank.rs. Skip the eyes and fingers.
const names = ['hips', 'spine_1', 'spine_2', 'spine_3', 'neck', 'head'];
for (const joints of [['shoulder', 'arm', 'elbow', 'hand'], ['leg', 'knee', 'foot', 'toe_base']])
    for (const side of ['right', 'left'])
        names.push(...joints.map(j => side + '_' + j));

const glb = await readFile(resolve(dir, '../kael.glb'));
const { nodes } = JSON.parse(glb.subarray(20, 20 + glb.readUInt32LE(12)));
const rest = names.map(name => nodes.find(n => n.name === name).translation);
const options = { THREE, GLTFLoader, MeshoptDecoder, cache, names, rest };
const clips = [...await style(options), ...await mesh(options)];
const order = ['Idle', 'Walk', 'Run', 'BackWalk', 'BackRun', 'LeftWalk', 'RightWalk',
    'LeftRun', 'RightRun', 'Jog', 'Guard', 'Takeoff', 'Air', 'Land', 'Strike', 'Recover', 'Hit', 'Death'];
assert.equal(clips.length, order.length);
const manifest = [];
const index = Buffer.alloc(order.length * 12);
const credits = Buffer.from('100STYLE Dataset (2022), Ian Mason, Sebastian Starke and Taku Komura. '
    + 'https://zenodo.org/records/8127870 CC BY 4.0 https://creativecommons.org/licenses/by/4.0/ '
    + 'Neutral takes trimmed, looped, retargeted to Vesper, converted to in-place motion and quantized. '
    + 'Actions adapted from Mesh2Motion and Quaternius CC0. See THIRD_PARTY_LICENSES.md.\0');
const parts = [index, credits];
let offset = index.length + credits.length;
for (const [i, name] of order.entries()) {
    const { duration, frames, source, sha256, range } = clips.find(c => c.name === name);
    assert.ok(frames.length > 1 && duration > 0 && duration < 30, name);
    assert.match(sha256, /^[a-f0-9]{64}$/);
    assert.ok(source && range != null);
    const license = source.endsWith('.bvh') ? 'CC-BY-4.0' : 'CC0-1.0';
    manifest.push({ name, source, license, sha256, range, duration, samples: frames.length });
    index.writeUInt32LE(offset, i * 12);
    index.writeUInt32LE(frames.length, i * 12 + 4);
    index.writeFloatLE(duration, i * 12 + 8);
    const bytes = Buffer.alloc(frames.length * (3 + 4 * names.length) * 2);
    let p = 0;
    function quantize(value, scale) {
        assert.ok(Number.isFinite(value) && Math.abs(value * scale) <= 32767.5, name + ' ' + value);
        p = bytes.writeInt16LE(Math.round(value * scale), p);
    }
    for (const frame of frames) {
        assert.equal(frame.hips.length, 3);
        for (const value of frame.hips) quantize(value, 10000);
        assert.equal(frame.rotations.length, names.length);
        for (const q of frame.rotations) {
            assert.equal(q.length, 4);
            assert.ok(Math.abs(Math.hypot(...q) - 1) < 0.0001, name);
            for (const value of q) quantize(value, 32767);
        }
    }
    parts.push(bytes);
    offset += bytes.length;
}
const output = Buffer.concat(parts);
const record = JSON.stringify({
    bankSha256: createHash('sha256').update(output).digest('hex'),
    joints: names, clips: manifest
}, null, 2) + '\n';
const lock = resolve(dir, 'sources.json');
const bank = resolve(dir, 'poses.bin');
if (process.argv.includes('--write')) {
    await writeFile(bank, output);
    await writeFile(lock, record);
} else {
    assert.equal(await readFile(lock, 'utf8'), record, 'Source or bake mismatch');
    assert.ok(output.equals(await readFile(bank)), 'Stale poses.bin');
}
console.log(order.length, 'motions,', output.length, 'bytes');
