// Offline only. The standalone practice page fetches one skeleton-free bank.
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { readFile, writeFile, mkdir } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { retarget } from '../mesh.mjs'
import { adapter, nodes } from './booca.mjs'

const dir = fileURLToPath(new URL('.', import.meta.url))
const cache = resolve(dir, '../../../target/motion')
const args = process.argv.slice(2)
const mode = args.at(-1)?.startsWith('--') ? args.pop() : '--check'
assert.ok(['--write', '--check'].includes(mode) && args.length <= 1 && !args[0]?.startsWith('-'),
  'usage: node vesper/motion/sparring/pack.mjs [studio] [--check|--write]')
const modules = pathToFileURL(resolve(args[0] || cache, 'node_modules/three') + '/')
const THREE = await import(new URL('build/three.module.js', modules))
assert.equal(THREE.REVISION, '188')
const source = JSON.parse(await readFile(resolve(dir, 'inputs.json')))
const sha = data => createHash('sha256').update(data).digest('hex')
const assets = new Map()
async function fetchChecked({ repo, revision, sha256 }, name) {
  const path = resolve(cache, revision, name)
  const bytes = await readFile(path).catch(async error => {
    if (error.code !== 'ENOENT') throw error
    const res = await fetch('https://raw.githubusercontent.com/' + repo + '/' + revision + '/' + name)
    if (!res.ok) throw Error(name + ' HTTP ' + res.status)
    const b = Buffer.from(await res.arrayBuffer())
    assert.equal(sha(b), sha256[name], name)
    await mkdir(resolve(path, '..'), { recursive: true })
    await writeFile(path, b)
    return b
  })
  assert.equal(sha(bytes), sha256[name], name)
  assets.set(name, bytes)
}
for (const project of Object.values(source)) {
  const files = Object.keys(project.sha256)
  for (let i = 0; i < files.length; i += 4)
    await Promise.all(files.slice(i, i + 4).map(name => fetchChecked(project, name)))
}

const { joints } = JSON.parse(await readFile(resolve(dir, '../sources.json')))
const body = nodes(await readFile(resolve(dir, '../../kael.glb')))
const rest = joints.map(n => body.find(node => node.name === n).translation)
const convert = adapter(THREE, assets, body, rest)
const catalog = JSON.parse(assets.get('app/a/daten.json'))
// Inclusive source frames, 60 Hz. Use both sides of an exchange or neither.
// The game maps the individual jab, cross and hook windows inside Boxing.
const takes = [
  ['Boxing', 'boxen', 0, 110],
  ['Uppercut', 'aufwaertshaken', 14, 76],
  ['Cover', 'bx_deckung', 20, 74],
  ['Clinch', 'bx_clinch', 24, 174],
  ['Knee', 'mm_knie', 40, 122],
  ['Shoulder', 'judo', 6, 142],
  ['Reap', 'osoto', 8, 144],
  ['Shot', 'ri_beinangriff', 20, 150],
  ['Bridge', 'bj_upa', 22, 176],
  ['Slam', 'n2w_slam', 18, 214],
  ['PushKick', 'mt_teep', 24, 100],
  ['Sprawl', 'mm_sprawl', 45, 109],
  ['BodyShot', 'bx_koerper', 18, 102],
  ['Hip', 'ju_ogoshi', 8, 144],
  ['Ground', 'mm_boden', 22, 112],
]
const clips = []
for (const [name, key, first, last] of takes) {
  const row = catalog.find(r => r.key === key)
  assert.equal(row.art, 'nachgebaut')
  assert.ok(row.nr === null || row.nr === '')
  const roles = row.rollen?.map(r => r.clip) ?? [key]
  assert.deepEqual(roles, clips.length < 3 ? [key] : [key, key + '_b'])
  const streams = roles.map(role => convert(assets.get('app/a/clips/' + role + '.bin'), first, last))
  assert.equal(new Set(streams.map(s => s.total)).size, 1)
  // Use ONE initial centre for both roles across the entire take. The relative
  // separation, turns and subsequent translation belong to the choreography.
  const axis = i => streams.reduce((sum, s) => sum + s.frames[0].hips[i], 0) / roles.length
  const x = axis(0), z = axis(2)
  const tracks = streams.map(s => s.frames)
  for (const frames of tracks) for (const f of frames) {
    f.hips[0] -= x
    f.hips[2] -= z
  }
  clips.push({ name, key, first, last, rate: 60, roles, tracks })
}

// A separate CC0 ground-to-standing transition. No backward throw playback.
const { GLTFLoader } = await import(new URL('examples/jsm/loaders/GLTFLoader.js', modules))
const { MeshoptDecoder } = await import(new URL('examples/jsm/libs/meshopt_decoder.module.js', modules))
const bytes = assets.get('static/assets/human/animations/laytoidle.glb')
const loader = new GLTFLoader().setMeshoptDecoder(MeshoptDecoder)
const { scene, animations: [getUp] } = await loader.parseAsync(
  bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.length), '')
const pose = retarget(THREE, scene, rest)
const mixer = new THREE.AnimationMixer(scene)
const action = mixer.clipAction(getUp)
action.clampWhenFinished = true
action.setLoop(THREE.LoopOnce).play()
assert.equal(Math.round(getUp.duration * 24), 37)
const stand = []
for (let i = 0; i <= 37; i++) {
  mixer.setTime(i / 24)
  scene.updateMatrixWorld(true)
  stand.push(pose('Stand', i))
}
clips.push({ name: 'Stand', key: 'laytoidle', first: 0, last: 37, rate: 24, roles: ['laytoidle'], tracks: [stand] })

const index = Buffer.alloc(8 + clips.length * 8)
index.write('MAT1')
index.writeUInt32LE(clips.length, 4)
const credit = Buffer.from('Motions and muscle data: Booca All Sports, booca.org, CC BY 4.0. '
  + 'Copyright 2026 Booca, Inc. https://creativecommons.org/licenses/by/4.0/ '
  + 'https://github.com/' + source.booca.repo + '/tree/' + source.booca.revision
  + ' Selected, retargeted, recentered, wrist and sole corrections, quantized. '
  + 'Get-up adapted from Mesh2Motion CC0. See THIRD_PARTY_LICENSES.md.\0')
const parts = [index, credit]
let offset = index.length + credit.length
for (const [i, { name, first, last, tracks }] of clips.entries()) {
  index.writeUInt32LE(offset, 8 + i * 8)
  index.writeUInt16LE(last - first + 1, 12 + i * 8)
  index.writeUInt16LE(tracks.length, 14 + i * 8)
  for (const track of tracks) {
    assert.equal(track.length, last - first + 1)
    const data = Buffer.alloc(track.length * 182)
    let cursor = 0
    function put(value) {
      assert.ok(Number.isFinite(value) && Math.abs(value) <= 32767.49, name)
      cursor = data.writeInt16LE(Math.round(value), cursor)
    }
    for (const f of track) {
      for (const v of f.hips) put(v * 10000)
      assert.equal(f.rotations.length, 22)
      for (const q of f.rotations) {
        assert.ok(Math.abs(Math.hypot(...q) - 1) < 0.00001)
        for (const v of q) put(v * 32767)
      }
    }
    assert.equal(cursor, data.length)
    parts.push(data)
    offset += data.length
  }
}
const bank = Buffer.concat(parts)
const manifest = {
  bankSha256: sha(bank),
  clips: clips.map(({ tracks, ...info }) => ({ ...info, license: info.rate === 24 ? 'CC0-1.0' : 'CC-BY-4.0' }))
}
for (const [file, data] of [['poses.bin', bank], ['sources.json', Buffer.from(JSON.stringify(manifest, null, 2) + '\n')]]) {
  const path = resolve(dir, file)
  if (mode === '--check') assert.ok(data.equals(await readFile(path)), file + ' differs')
  else await writeFile(path, data)
}
console.log(clips.length + ' sparring actions, ' + bank.length + ' bytes, ' + manifest.bankSha256)
