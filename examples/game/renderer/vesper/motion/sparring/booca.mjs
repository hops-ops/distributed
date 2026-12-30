// Read only joint bind offsets and public motion channels. The source mesh,
// muscle data, app and sport-specific scene objects never enter the bank.
import assert from 'node:assert/strict'

export function nodes(glb) {
  assert.equal(glb.toString('ascii', 0, 4), 'glTF')
  return JSON.parse(glb.subarray(20, 20 + glb.readUInt32LE(12))).nodes
}

export function adapter(THREE, assets, body, offsets) {
  const { Vector3: V, Quaternion: Q, Matrix4 } = THREE
  const src = nodes(assets.get('app/a/muskel/muskel.glb')).slice(0, 66)
  const ids = src.map(n => n.name.slice(2))
  const parent = src.map((_, i) => src.findIndex(n => n.children?.includes(i)))
  const order = []
  function visit(i) {
    assert.ok(!order.includes(i))
    order.push(i)
    for (const c of src[i].children || []) if (c < src.length) visit(c)
  }
  visit(0)
  assert.equal(order.length, 66)
  const bind = src.map(node => new V(...node.translation))
  for (const i of order.slice(1)) bind[i].add(bind[parent[i]])
  const target = offsets.map(p => new V(...p))
  const names = ['Hips', 'Spine', 'Spine1', 'Spine2', 'Neck', 'Head']
  for (const parts of [['Shoulder', 'Arm', 'ForeArm', 'Hand'], ['UpLeg', 'Leg', 'Foot', 'ToeBase']])
    for (const side of ['Right', 'Left']) names.push(...parts.map(p => side + p))
  const parents = [-1, 0, 1, 2, 3, 4, 3, 6, 7, 8, 3, 10, 11, 12, 0, 14, 15, 16, 0, 18, 19, 20]
  // The source twists the upper arm on the way to the forearm. The game
  // distributes twist across its own helpers after applying the 22 controls.
  const idsForMotion = names.map((n, i) => ids.indexOf(i === 7 || i === 11 ? n + 'Tw' : n))
  assert.ok(!idsForMotion.includes(-1))
  const scale = target[0].y / bind[0].y
  const adjust = names.map(() => new Q())
  const point = n => bind[ids.indexOf(n)]
  for (const i of [7, 8, 11, 12, 14, 15, 18, 19]) {
    const source = point(names[i + 1]).clone().sub(point(names[i]))
    adjust[i].setFromUnitVectors(target[i + 1].clone().normalize(), source.normalize())
  }
  function palm(offset) {
    const x = offset('middle').normalize()
    const y = offset('index').sub(offset('pinky')).projectOnPlane(x).normalize()
    return new Q().setFromRotationMatrix(new Matrix4().makeBasis(x, y, x.clone().cross(y)))
  }
  const knuckles = new Map()
  for (const i of [9, 13]) {
    const finger = f => point(names[i] + f[0].toUpperCase() + f.slice(1) + '1').clone().sub(point(names[i]))
    const hand = i === 9 ? 'right_hand_' : 'left_hand_'
    const digit = f => new V(...body.find(n => n.name === hand + f + '_1').translation)
    adjust[i] = palm(finger).multiply(palm(digit).invert())
    knuckles.set(i, digit('middle').normalize())
  }
  return (bytes, first, last) => {
    const base = 4 + bytes.readUInt32LE(0)
    const { n, fps, frei, fest } = JSON.parse(bytes.subarray(4, base))
    assert.ok(first >= 0 && first < last && last < n && fps === 60)
    const offsets = new Map()
    frei.forEach((id, j) => offsets.set(id, t => base + (t * frei.length + j) * 8))
    fest.forEach((id, j) => offsets.set(id, () => base + (n * frei.length + j) * 8))
    const root = base + (n * frei.length + fest.length) * 8
    assert.equal(offsets.size, src.length)
    assert.ok(bytes.length >= root + n * 12)
    const frames = []
    for (let t = first; t <= last; t++) {
      const global = []
      for (const i of order) {
        const p = offsets.get(i)(t)
        const q = new Q(...[0, 2, 4, 6].map(b => bytes.readInt16LE(p + b) / 32767))
        assert.ok(Math.abs(q.length() - 1) < 0.001)
        if (i !== 0) q.premultiply(global[parent[i]])
        global[i] = q.normalize()
      }
      const world = idsForMotion.map((j, i) => global[j].clone().multiply(adjust[i]).normalize())
      // Reduce extreme wrist deflections without changing elbow or grip positions.
      for (const [i, knuckle] of knuckles) {
        const fore = target[i].clone().normalize().applyQuaternion(world[i - 1])
        const hand = knuckle.clone().applyQuaternion(world[i])
        const angle = hand.angleTo(fore)
        if (angle > 0.80) world[i].premultiply(new Q().slerp(
          new Q().setFromUnitVectors(hand, fore), 1 - 0.80 / angle))
      }
      const hips = new V(...[0, 4, 8].map(i => bytes.readFloatLE(root + t * 12 + i)))
        .multiplyScalar(scale).sub(target[0])
      // A lifted receiver has no planted foot. Only correct penetration.
      const at = [target[0].clone().add(hips)]
      for (let i = 1; i < target.length; i++) {
        const p = parents[i]
        at[i] = target[i].clone().applyQuaternion(world[p]).add(at[p])
      }
      const soles = [16, 20].flatMap(i => [-0.074, 0.20].map(z =>
        new V(0, -0.082, z).applyQuaternion(world[i]).y + at[i].y))
      hips.y -= Math.min(0, ...soles)
      const rotations = world.map((q, i) => (i === 0 ? q
        : world[parents[i]].clone().invert().multiply(q)).normalize().toArray())
      frames.push({ hips: hips.toArray(), rotations })
    }
    return { frames, total: n }
  }
}
