// Animation-only Mesh2Motion GLBs. Pin both the export revision and the
// individual bytes. Decoding and joint conversion happen entirely offline.
import { createHash } from 'node:crypto'
import { mkdir, readFile, writeFile } from 'node:fs/promises'
import { join } from 'node:path'

const revision = '342da14956893dab0d2a4687588c2ce09f423e01'
const origin = `https://raw.githubusercontent.com/Mesh2Motion/mesh2motion-app/${revision}/static/assets/human/animations/`

// Inclusive 24 fps boundaries. Omit the repeated end key of cyclic takes.
// A jog begins on right contact (15), half a cycle after left contact (1).
// The two sword exports each include a stray pose from the following take.
const clips = [
  ['Jog', 'jog', 0, 28, true],
  ['Guard', 'idle-sword', 0, 49, true],
  ['Takeoff', 'jump-start', 1, 12],
  ['Air', 'jump-air', 0, 74, true],
  ['Land', 'jump-land', 0, 24],
  ['Strike', 'sword-regular-a', 0, 9],
  ['Recover', 'sword-regular-a-rec', 0, 19],
  ['Hit', 'hit-chest', 0, 9],
  ['Death', 'death-b', 0, 41],
]
const hashes = {
  'death-b.glb': 'ed3c28b7e5404e99b280a204c859b42d9e96ff87886f8280bb2d026d1a040150',
  'hit-chest.glb': '7051f57eeb32dd6a0f64eb9926789d5653c1d0e0427bde9340e14cc41f0457fa',
  'idle-sword.glb': '54e2d11bdfe8f4b1e2e8839d58c4fd09e9fd811fe8011c866ee95fbf62a6784f',
  'jog.glb': '8262507f43549549daedc4c660ee68d0aec56748140d4e81fd82b2315d37c70b',
  'jump-air.glb': '666e9f7afec6e853bda3745296ea9e92626d2fb5ffefb6d5134a66a3a178f6eb',
  'jump-land.glb': '38a417280d96aa01cf34c56680863aa6435f238e581b0961d79ba06e29a03609',
  'jump-start.glb': '3a560b390cd4732f4a4e3f4fdcdf7000f046593ba386a0a3b907834026f62e3a',
  'sword-regular-a-rec.glb': '8e8b763f963cc3aa244f756b764ebf742a36602d1a0c5883a3fdccc27220dff1',
  'sword-regular-a.glb': 'e260588d6d9ca65de837ffa1a97abcff4417892211a6e1ee30e8fa4c09623a4c',
}

async function load(cache, source) {
  const path = join(cache, source)
  let fetched = false
  const bytes = await readFile(path).catch(async (error) => {
    if (error.code !== 'ENOENT') throw error
    const response = await fetch(origin + source)
    if (!response.ok) throw Error(`${source}: HTTP ${response.status}`)
    fetched = true
    return Buffer.from(await response.arrayBuffer())
  })
  const sha256 = createHash('sha256').update(bytes).digest('hex')
  if (sha256 !== hashes[source]) throw Error(`Unexpected Mesh2Motion bytes in ${source}`)
  if (fetched) await writeFile(path, bytes)
  return { bytes, sha256 }
}

const joints = [
  'pelvis', 'spine_01', 'spine_02', 'spine_03', 'neck_01', 'head',
  'clavicle_r', 'upperarm_r', 'lowerarm_r', 'hand_r',
  'clavicle_l', 'upperarm_l', 'lowerarm_l', 'hand_l',
  'thigh_r', 'calf_r', 'foot_r', 'ball_r',
  'thigh_l', 'calf_l', 'foot_l', 'ball_l',
]
const parents = [-1, 0, 1, 2, 3, 4, 3, 6, 7, 8, 3, 10, 11, 12, 0, 14, 15, 16, 0, 18, 19, 20]

export function retarget(THREE, scene, rest) {
  const { Vector3, Quaternion, Matrix4 } = THREE
  const bones = joints.map((name) => scene.getObjectByName(name))
  const bind = rest.map((v) => new Vector3(...v))
  const pos = (node) => node.getWorldPosition(new Vector3())
  const rotation = (node) => node.getWorldQuaternion(new Quaternion())
  const base = bones.map((node) => rotation(node).invert())
  const origin = pos(bones[0])
  // The source is a T-pose with a rotated root. GNM uses an A-pose and
  // identity bind axes. Evaluate global deltas in Y-up, +Z-forward space.
  for (const i of [7, 8, 11, 12, 14, 15, 18, 19]) {
    const axis = pos(bones[i + 1]).sub(pos(bones[i])).normalize()
    base[i].multiply(new Quaternion().setFromUnitVectors(bind[i + 1].clone().normalize(), axis))
  }
  // GNM's grip follows the middle knuckle, with the blade pointing from
  // pinky to index. Preserve that frame independently of elbow roll.
  const palm = (finger, edge) => {
    const x = finger.normalize()
    const y = edge.projectOnPlane(x).normalize()
    return new Quaternion().setFromRotationMatrix(new Matrix4().makeBasis(x, y, x.clone().cross(y)))
  }
  const inversePalms = {}
  for (const [i, side, sign] of [[9, 'r', -1], [13, 'l', 1]]) {
    const knuckle = (digit) => pos(scene.getObjectByName(`${digit}_01_${side}`))
    const from = palm(knuckle('middle').sub(pos(bones[i])), knuckle('index').sub(knuckle('pinky')))
    // Local middle and index-minus-pinky bind offsets measured on Kael.
    const to = palm(new Vector3(sign * 0.067, -0.063, 0.034), new Vector3(sign * 0.016, 0.020, 0.062))
    inversePalms[i] = to.invert()
    base[i].multiply(from).multiply(inversePalms[i])
  }
  const zAxis = new Vector3(0, 0, 1)
  return (name, frame) => {
    const world = bones.map((node, i) => rotation(node).multiply(base[i]).normalize())
    const hips = pos(bones[0]).sub(origin).multiplyScalar(bind[0].y / origin.y)
    if (name === 'Jog') {
      // Reduce the source's 24 cm bounce. Keep the carrying arm clear
      // of the chest, with the tip outside the shoulder throughout.
      hips.y = -0.085 + (hips.y + 0.10) * 0.45
      const lift = pos(bones[9]).z
      world[7].premultiply(new Quaternion().setFromAxisAngle(zAxis, -0.22))
      world[8].premultiply(new Quaternion().setFromAxisAngle(new Vector3(0, 1, 0), -0.28))
      const hand = palm(new Vector3(0, -0.7, 0.48 + lift * 0.25), new Vector3(-0.16, 0, 1))
      world[9] = hand.multiply(inversePalms[9])
    }
    // Preserve flight while keeping the longer GNM legs and boot soles
    // above the base plane. The game adds the actual jump height.
    const lowest = Math.min(...[14, 18].map((leg) => {
      const ankle = bind[0].clone().add(hips)
      for (let j = leg; j <= leg + 2; j++) {
        ankle.add(bind[j].clone().applyQuaternion(world[parents[j]]))
      }
      const sole = (z) => new Vector3(0, -0.082, z).applyQuaternion(world[leg + 2]).y
      return ankle.y + Math.min(sole(-0.08), sole(0.218))
    }))
    if (name === 'Jog') {
      // Contact lasts four source frames on each side. Ease onto the
      // planted foot before contact, then release the toe into flight.
      const t = (frame + 13) % 14
      const support = 1 - THREE.MathUtils.smoothstep(t, 4, 6) + THREE.MathUtils.smoothstep(t, 11, 14)
      hips.y -= Math.min(lowest, 0) + support * Math.max(lowest, 0)
    } else {
      hips.y -= Math.min(lowest, 0)
    }
    if (name === 'Death') {
      // The shield and blade extend beyond the captured bare wrists.
      // Roll them clear at impact and settle on the padded back.
      const impact = Math.exp(-(((frame - 27) / 3.4) ** 2))
      const tilt = (i, angle) => world[i].premultiply(new Quaternion().setFromAxisAngle(zAxis, angle * impact))
      tilt(9, -0.09)
      tilt(11, -0.20)
      tilt(12, -0.20)
      hips.y += 0.035 * THREE.MathUtils.smoothstep(frame, 21, 26)
      hips.y += 0.03 * Math.exp(-(((frame - 32) / 3.5) ** 2))
    }
    const rotations = world.map((q, i) => {
      const parent = parents[i]
      return (parent < 0 ? q : world[parent].clone().invert().multiply(q)).normalize().toArray()
    })
    return { hips: hips.toArray(), rotations }
  }
}

export async function mesh({ THREE, GLTFLoader, MeshoptDecoder, cache, names, rest }) {
  if (names.length !== joints.length || rest.length !== joints.length || names[9] !== 'right_hand') {
    throw Error('Expected Vesper body control order')
  }
  await mkdir(cache, { recursive: true })
  const loader = new GLTFLoader().setMeshoptDecoder(MeshoptDecoder)
  return Promise.all(clips.map(async ([name, stem, first, last, loop]) => {
    const source = stem + '.glb'
    const { bytes, sha256 } = await load(cache, source)
    const { scene, animations: [clip] } = await loader.parseAsync(
      bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.length), '')
    const pose = retarget(THREE, scene, rest)
    const mixer = new THREE.AnimationMixer(scene)
    const action = mixer.clipAction(clip)
    action.clampWhenFinished = true
    action.setLoop(THREE.LoopOnce).play()
    const frames = []
    for (let i = first; i < last || (!loop && i === last); i += 0.5) {
      const frame = name === 'Jog' ? (i + 15) % last : i
      mixer.setTime(frame / 24)
      frames.push(pose(name, frame))
    }
    return { name, duration: (last - first) / 24, frames, source, sha256, range: [first, last] }
  }))
}
