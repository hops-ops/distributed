// Original motion-study props. The host supplies its Three.js namespace so
// the renderer and offline tools need no second copy of the scene library.
const assignments = new Map()
function assign(kind, ids) {
  for (const id of ids.split(' ')) assignments.set(id, kind)
}
assign(
  'Sword',
  'idle-sword sword-idle sword-block jump-attack one-hand-slash-combo one-hand-weapon-idle weapon-draw'
)
assign('Greatsword', 'two-handed-horizontal-swing two-handed-overhead-slam')
assign('Twin swords', 'dual-wield-combo dual-wield-cross-slash')
assign('Dagger', 'dagger-stab knife-throw')
assign('Shield', 'defend idle-shield-break idle-shield shield-oneshot shield-dash-rm')
assign('Spear', 'polearm-idle polearm-run spear-thrust spear-throw')
assign('Staff', 'staff-combo staff-spin weapon-block')
assign('Bow', 'bow-pull bow-pull-hold bow-release')
assign('Ladder', 'climb-ladder ladder-idle')
assign('Balance beam', 'tightrope-walk')
assign('Pipe', 'climb-pipe')
assign('Climbing wall', 'climb-wall')
assign('Ledge', 'ledge-hang ledge-climb-up climbup-1m-rm')
assign('Wall', 'wall-run')
assign('Rope', 'rope-hang rope-swing rope-pull')
assign('Chair', 'sitting-enter sitting-idle sitting-exit sitting-talking')
assign('Writing desk', 'sitting-writing')
assign('Steering wheel', 'driving')
assign('Rail', 'idle-rail idle-rail-call')
assign('Crate', 'walk-carry')
assign('Axe', 'chop-tree chop-wood treechopping')
assign('Pickaxe', 'mining')
assign('Hammer', 'hammering')
assign('Shovel', 'shovel-dig')
assign('Lantern', 'idle-lantern')
assign('Torch', 'idle-torch')
assign('Phone', 'idle-talkingphone texting-walk')
assign('Golf club', 'golf-drive golf-idle')
assign('Fishing rod', 'fishing-cast fishing-catch fishing-reel')
assign('Ball', 'throw-ball overhandthrow')
assign('Grenade', 'grenade-throw')
assign('Guitar', 'guitar-playing')
assign('Drums', 'drumming')

function key(row) {
  return (row.bank ? row.original[0] : row.id)
    .split(':')[1]
    .toLowerCase()
    .replaceAll('_', '-')
    .replace(/-loop$/, '')
}

export function propFor(row) {
  if (!row || row.unarmed || row.rightsHold || !row.samples || row.check === 'range') return null
  if (row.pack === 'booca') return row.family === 'Fencing' ? 'Foil' : null
  const id = key(row)
  if (row.pack === 'accad') return /pickupbox|putdownbox|withbox|liftbox|boxlift/.test(id) ? 'Crate' : null
  if (!['mesh2', 'mesh_old'].includes(row.pack)) return null
  if (id.startsWith('pistol-')) return 'Pistol'
  if (id.startsWith('rifle-')) return 'Rifle'
  if (/^sword-(attack|dash|regular)/.test(id)) return 'Sword'
  return assignments.get(id) ?? null
}

const steel = 0x526977,
  silver = 0xc5dbdf,
  dark = 0x24303b,
  brass = 0xe6ac52
const leather = 0x603a29,
  wood = 0xb27345,
  paint = 0x196268,
  light = 0xffde8a

// Model space has +Y along a handle and +Z along a barrel.
function build(T, kind, id, scale) {
  const group = new T.Group()
  group.name = kind
  const materials = new Map()
  const part = (geometry, color, x, y, z) => {
    if (!materials.has(color)) {
      const metal = [steel, silver, brass, dark].includes(color)
      materials.set(
        color,
        new T.MeshStandardMaterial({
          color,
          metalness: metal ? 0.38 : 0,
          roughness: metal ? 0.38 : 0.71,
          emissive: color === light ? 0xf88614 : 0
        })
      )
    }
    const m = new T.Mesh(geometry, materials.get(color))
    m.castShadow = m.receiveShadow = true
    m.position.set(x, y, z)
    group.add(m)
    return m
  }
  const box = (w, h, d, c, x = 0, y = 0, z = 0) => part(new T.BoxGeometry(w, h, d), c, x, y, z)
  const rod = (r, h, c, x = 0, y = 0, z = 0, top = r) =>
    part(new T.CylinderGeometry(top, r, h, 20), c, x, y, z)
  const orb = (r, c, x = 0, y = 0, z = 0) => part(new T.SphereGeometry(r, 20, 14), c, x, y, z)
  const disc = (r, h, c, z = 0, y = 0) => {
    const m = rod(r, h, c, 0, y, z)
    m.rotation.x = Math.PI / 2
    return m
  }
  const hoop = (r, s, c, z = 0) => part(new T.TorusGeometry(r, s, 10, 44), c, 0, 0, z)
  const grip = (length = 0.21, y = 0) => {
    rod(0.019, length, leather, 0, y)
    for (let i = -3; i <= 3; i++) rod(0.02, 0.005, i === 0 ? brass : dark, 0, y + (i * length) / 8)
  }
  const segment = (from, to, r, c) => {
    const a = new T.Vector3(...from),
      b = new T.Vector3(...to)
    const m = rod(r, a.distanceTo(b), c)
    m.position.lerpVectors(a, b, 0.5)
    m.quaternion.setFromUnitVectors(new T.Vector3(0, 1, 0), b.sub(a).normalize())
    return m
  }
  const dynamic = {}
  switch (kind) {
    case 'Foil':
    case 'Sword':
    case 'Greatsword':
    case 'Dagger':
    case 'Twin swords': {
      const foil = kind === 'Foil',
        big = kind === 'Greatsword'
      const length = { Foil: 0.87, Dagger: 0.29, Greatsword: 1.02, 'Twin swords': 0.58 }[kind] || 0.78
      const h = big ? 0.16 : 0.105,
        w = foil ? 0.006 : big ? 0.053 : 0.037
      grip(h * 2)
      rod(0.032, 0.05, brass, 0, -h - 0.02, 0, 0.024)
      if (foil) orb(0.085, silver, 0, h).scale.y = 0.46
      else {
        box(0.29, 0.03, 0.043, brass, 0, h)
        for (const side of [-1, 1])
          box(0.055, 0.034, 0.046, steel, 0.142 * side, h + 0.011).rotation.z = 0.36 * side
      }
      const blade = part(
        new T.CylinderGeometry(foil ? 0.003 : w * 0.62, w, length * 0.86, 4),
        silver,
        0,
        h + length * 0.43,
        0
      )
      blade.scale.z = foil ? 1 : 0.32
      rod(w * 0.62, length * 0.14, silver, 0, h + length * 0.93, 0, 0).scale.z = foil ? 1 : 0.32
      if (!foil) box(0.012, length * 0.7, 0.023, steel, 0, h + length * 0.35)
      break
    }
    case 'Shield':
      grip(0.16)
      for (const y of [-0.08, 0.08]) box(0.027, 0.025, 0.105, dark, 0, y, 0.046)
      disc(0.345, 0.052, paint, 0.116)
      hoop(0.335, 0.021, brass, 0.141)
      hoop(0.252, 0.005, silver, 0.144)
      orb(0.104, steel, 0, 0, 0.15).scale.z = 0.64
      for (let i = 0; i < 12; i++)
        orb(0.011, brass, 0.293 * Math.cos((i * Math.PI) / 6), 0.293 * Math.sin((i * Math.PI) / 6), 0.145)
      break
    case 'Rifle':
    case 'Pistol': {
      const long = kind === 'Rifle'
      box(0.037, 0.132, 0.052, leather, 0, 0, -0.008).rotation.x = 0.17
      box(0.045, 0.014, 0.056, dark, 0, -0.065, -0.019)
      box(0.05, 0.054, long ? 0.3 : 0.198, dark, 0, 0.074, long ? 0.066 : 0.053)
      box(0.052, 0.028, long ? 0.265 : 0.19, steel, 0, 0.094, long ? 0.075 : 0.055)
      box(0.014, 0.015, 0.014, brass, 0, 0.116, long ? 0.18 : 0.13)
      box(0.019, 0.012, 0.07, steel, 0, 0.011, 0.054)
      box(0.019, 0.04, 0.01, steel, 0, 0.03, 0.085)
      box(0.009, 0.024, 0.008, dark, 0, 0.038, 0.045)
      if (long) {
        box(0.055, 0.092, 0.194, wood, 0, 0.045, -0.175)
        box(0.061, 0.119, 0.025, dark, 0, 0.038, -0.282)
        box(0.035, 0.132, 0.064, steel, 0, -0.006, 0.124).rotation.x = -0.21
        box(0.06, 0.068, 0.25, paint, 0, 0.069, 0.306)
        for (let i = 0; i < 7; i++) box(0.064, 0.016, 0.012, dark, 0, 0.074, 0.231 + i * 0.027)
        disc(0.02, 0.23, dark, 0.51, 0.078)
        disc(0.026, 0.06, steel, 0.62, 0.078)
        box(0.026, 0.044, 0.065, dark, 0, 0.13, 0.035)
        disc(0.032, 0.158, steel, 0.035, 0.164)
        disc(0.025, 0.16, paint, 0.035, 0.164)
      } else disc(0.014, 0.014, silver, 0.155, 0.087)
      break
    }
    case 'Bow':
      grip()
      for (const side of [-1, 1]) {
        const pts = [
          [0, 0.08, 0],
          [0, 0.28, -0.022],
          [0, 0.49, -0.12],
          [0, 0.66, -0.24],
          [0, 0.74, -0.23]
        ]
        for (let i = 1; i < pts.length; i++) {
          const flip = ([x, y, z]) => [x, side * y, z]
          segment(flip(pts[i - 1]), flip(pts[i]), 0.021 - i * 0.003, i === 4 ? brass : wood)
        }
        dynamic[side] = rod(0.002, 1, silver)
      }
      break
    case 'Spear':
    case 'Staff':
    case 'Fishing rod':
    case 'Golf club': {
      const club = kind === 'Golf club',
        fishing = kind === 'Fishing rod'
      const start = club || fishing ? -0.18 : -0.82,
        end = club ? 1.02 : fishing ? 1.55 : 1.01
      rod(
        club ? 0.011 : 0.018,
        end - start,
        club ? steel : wood,
        0,
        (start + end) / 2,
        0,
        fishing ? 0.004 : 0.014
      )
      grip(0.29)
      rod(0.021, 0.055, brass, 0, start)
      if (kind === 'Spear') rod(0.051, 0.265, silver, 0, end + 0.12, 0, 0).scale.z = 0.38
      else if (club) box(0.12, 0.056, 0.068, steel, 0.041, end)
      else if (fishing) disc(0.052, 0.047, brass, 0.062, 0.07)
      else rod(0.021, 0.064, brass, 0, end)
      break
    }
    case 'Hammer':
    case 'Axe':
    case 'Pickaxe':
    case 'Shovel': {
      const h = kind === 'Hammer' ? 0.31 : kind === 'Shovel' ? 0.95 : 0.67
      rod(0.019, h + 0.16, wood, 0, (h - 0.16) / 2)
      grip()
      if (kind === 'Shovel') {
        box(0.206, 0.24, 0.03, steel, 0, h)
        rod(0.107, 0.116, silver, 0, h + 0.175, 0, 0).scale.z = 0.16
      } else if (kind === 'Pickaxe') {
        for (const s of [-1, 1]) segment([0, h, 0], [0, h - 0.073, s * 0.29], 0.029, steel)
      } else {
        box(0.064, 0.082, 0.2, steel, 0, h)
        if (kind === 'Axe') box(0.044, 0.19, 0.072, silver, 0, h, 0.112)
      }
      break
    }
    case 'Torch':
      rod(0.023, 0.48, wood, 0, 0.102)
      rod(0.034, 0.115, steel, 0, 0.327, 0, 0.068)
      orb(0.069, light, 0, 0.439).scale.y = 1.65
      break
    case 'Lantern':
      hoop(0.092, 0.009, brass).position.y = -0.088
      rod(0.081, 0.185, light, 0, -0.253)
      for (const s of [-1, 1]) {
        rod(0.099, 0.034, dark, 0, -0.25 + s * 0.101)
        for (const z of [-1, 1]) rod(0.008, 0.2, brass, s * 0.06, -0.25, z * 0.06)
      }
      break
    case 'Phone':
      box(0.078, 0.149, 0.013, dark)
      box(0.068, 0.13, 0.003, paint, 0, 0, -0.007)
      break
    case 'Ball':
      orb(0.088, 0xd46335)
      hoop(0.088, 0.003, light)
      break
    case 'Grenade':
      orb(0.044, paint).scale.y = 1.3
      box(0.037, 0.031, 0.052, dark, 0, 0.053)
      break
    case 'Guitar':
      for (const [x, r] of [
        [-0.07, 0.19],
        [0.106, 0.147]
      ])
        disc(r, 0.092, wood).position.x = x
      disc(0.068, 0.004, dark, 0.048)
      box(0.7, 0.068, 0.046, leather, 0.44, 0, 0.023)
      box(0.148, 0.09, 0.051, wood, 0.765, 0, 0.022)
      for (let i = -2; i <= 2; i++) box(0.93, 0.002, 0.002, silver, 0.28, i * 0.009, 0.052)
      break
    case 'Crate':
      box(0.35, 0.32, 0.35, wood)
      for (const s of [-1, 1]) {
        for (const z of [-1, 1]) box(0.37, 0.037, 0.023, leather, 0, s * 0.145, z * 0.176)
        box(0.03, 0.34, 0.364, leather, s * 0.157)
      }
      break
    case 'Ladder':
      for (const s of [-1, 1]) {
        box(0.062, 4.3, 0.082, paint, s * 0.355, 2.15)
        box(0.079, 0.126, 0.098, dark, s * 0.355, 0.063)
      }
      for (let i = 0; i < 14; i++) {
        const y = (0.09 + i * 0.3) * scale
        segment([-0.35, y, 0], [0.35, y, 0], 0.022, silver)
        for (const s of [-1, 1]) box(0.067, 0.065, 0.088, brass, s * 0.355, y)
      }
      break
    case 'Balance beam':
      box(0.168, 0.126, 4.2, wood, 0, 0.291)
      box(0.154, 0.012, 4.18, 0xe8bf89, 0, 0.36)
      for (const z of [-1.47, 1.47]) {
        box(0.66, 0.06, 0.138, steel, 0, 0.03, z)
        box(0.093, 0.228, 0.105, paint, 0, 0.146, z)
        box(0.178, 0.131, 0.043, brass, 0, 0.293, z)
      }
      break
    case 'Pipe':
      rod(0.064, 3.6, steel, 0, 1.8)
      for (let i = 0; i < 5; i++) rod(0.079, 0.04, brass, 0, 0.15 + i * 0.8)
      break
    case 'Rope':
      rod(0.018, 5, 0xe2b776)
      break
    case 'Wall':
    case 'Climbing wall':
    case 'Ledge': {
      const h = kind === 'Ledge' ? (id === 'climbup-1m-rm' ? 1 : 2.23) * scale : 3.3
      const d = kind === 'Ledge' ? 2.15 : 0.12
      box(2.85, h - 0.068, d, paint, 0, (h - 0.068) / 2, d / 2)
      box(2.87, 0.068, d + 0.024, brass, 0, h - 0.034, d / 2)
      if (kind === 'Climbing wall')
        for (let i = 0; i < 9; i++)
          for (const s of [-1, 1]) {
            box(0.142, 0.058, 0.12, i % 2 ? wood : brass, s * (i % 2 ? 0.15 : 0.25), 0.16 + i * 0.305, -0.048)
          }
      break
    }
    case 'Rail':
      segment([-1.4, 1, 0], [1.4, 1, 0], 0.04, steel)
      for (const s of [-1, 1]) rod(0.036, 1, paint, s * 1.17, 0.5)
      break
    case 'Chair':
    case 'Writing desk':
    case 'Steering wheel':
      box(0.488, 0.074, 0.465, wood, 0, 0.434)
      box(0.49, 0.395, 0.052, wood, 0, 0.73, -0.224)
      for (const s of [-1, 1])
        for (const z of [-1, 1]) box(0.046, 0.42, 0.046, dark, s * 0.19, 0.21, z * 0.18)
      if (kind === 'Writing desk') {
        box(1, 0.044, 0.53, wood, 0, 0.748, 0.594)
        box(0.27, 0.005, 0.21, 0xfaf5db, 0, 0.773, 0.59)
        for (const s of [-1, 1]) box(0.06, 0.73, 0.47, steel, s * 0.445, 0.365, 0.59)
      }
      if (kind === 'Steering wheel') {
        hoop(0.19, 0.018, dark, 0.469).position.y = 0.92
        box(0.37, 0.034, 0.029, steel, 0, 0.92, 0.469)
        disc(0.057, 0.062, paint, 0.47, 0.92)
      }
      group.scale.setScalar(scale)
      break
    case 'Drums':
      for (const s of [-1, 1]) {
        rod(0.19, 0.22, paint, s * 0.21, 0.75, 0.48)
        rod(0.195, 0.013, silver, s * 0.21, 0.865, 0.48)
        rod(0.022, 0.66, steel, s * 0.21, 0.33, 0.48)
      }
      break
  }
  return { group, dynamic }
}

// Sample in the same world space as the performer. The wrist origin is at
// the cuff. The space between the curled fingers and palm is farther out.
function anchors(T, rig, side) {
  const vec = () => new T.Vector3()
  const joint = (i) => rig.bones[i].getWorldPosition(vec())
  const finger = (i) => rig.digits[side * 15 + i].getWorldPosition(vec())
  const wrist = joint(9 + side * 4)
  const fore = wrist
    .clone()
    .sub(joint(8 + side * 4))
    .normalize()
  const edge = finger(3).sub(finger(12)).normalize()
  const middle = finger(6)
  const aim = middle.clone().sub(wrist).normalize()
  const palm = edge
    .clone()
    .cross(aim)
    .normalize()
    .multiplyScalar(side ? -1 : 1)
  const at = middle.addScaledVector(aim, -0.011).addScaledVector(palm, 0.022)
  return { at, edge, fore, aim, palm }
}

// Fit a supporting arm or leg with a two-link solve. Preserve the bend
// plane and the hand or shoe orientation. Ignore unreachable contacts.
function support(T, rig, side, contact, target, weight, leg = false, reach = 0.25) {
  const start = (leg ? 14 : 7) + side * 4
  const [base, hinge, tip] = rig.bones.slice(start, start + 3)
  const point = (node) => node.getWorldPosition(new T.Vector3())
  const world = (node) => node.getWorldQuaternion(new T.Quaternion())
  const turn = (node, q) => node.quaternion.copy(world(node.parent).invert().multiply(q))
  const [a, b, c] = [base, hinge, tip].map(point)
  const offset = target.clone().sub(contact)
  if (offset.length() > reach || weight <= 0) return
  const goal = c
    .clone()
    .addScaledVector(offset, weight * (1 - T.MathUtils.smoothstep(offset.length(), reach * 0.52, reach)))
  const x = a.distanceTo(b),
    y = b.distanceTo(c)
  const axis = goal.clone().sub(a).normalize()
  const d = T.MathUtils.clamp(goal.distanceTo(a), Math.abs(x - y) + 0.001, x + y - 0.001)
  const along = (x * x - y * y + d * d) / (2 * d)
  const radial = b.clone().sub(a).projectOnPlane(axis)
  if (radial.lengthSq() < 1e-7) return
  const bend = radial.setLength(Math.sqrt(Math.max(0, x * x - along * along))).addScaledVector(axis, along)
  const saved = world(tip)
  const rotate = (node, from, to) =>
    turn(node, new T.Quaternion().setFromUnitVectors(from.normalize(), to.normalize()).multiply(world(node)))
  rotate(base, b.sub(a), bend.clone())
  rotate(hinge, point(tip).sub(point(hinge)), axis.multiplyScalar(d).sub(bend))
  turn(tip, saved)
}

// Convex support of Vesper's ankle-weighted sneaker soles, calibrated
// against both shipping skins. Use the actual bind ankle height and toe
// length for each leg, including Lyra's smaller feet.
const sole = [
  [-0.928, -0.989, 1.915], [0.102, -0.929, 2.474],
  [-0.584, -0.997, -0.291], [-0.674, -0.922, 2.411],
  [0.379, -0.955, -0.867], [0.622, -0.995, -0.251],
  [-0.179, -0.959, -0.918], [0.421, -1, 2.048]
]

function soleShape(T, rig, side) {
  const [hip, knee, ankle, toe] = rig.bones.slice(14 + side * 4, 18 + side * 4)
  const height = rig.hips.y + hip.position.y + knee.position.y + ankle.position.y
  const scale = toe.position.length() / 1.9
  return sole.map(([x, y, z]) => new T.Vector3(x * scale * (side ? -1 : 1), y * height, z * scale))
}

function lowest(points) {
  return points.reduce((a, b) => a.y < b.y ? a : b)
}

// Intersect the convex footprint with a vertical contact plane. Any
// segment between footprint vertices lies inside the hull, so taking
// the lowest crossing includes its true lower boundary.
function planeContact(points, axis, value) {
  const crossings = []
  for (const [i, a] of points.entries()) {
    for (const b of points.slice(i + 1)) {
      const d = b[axis] - a[axis]
      if (!d) continue
      const t = (value - a[axis]) / d
      if (t >= 0 && t <= 1) crossings.push(a.clone().lerp(b, t))
    }
  }
  return crossings.length ? lowest(crossings) : null
}

function nearestPoint(points, axis, value) {
  return points.reduce((a, b) =>
    Math.abs(a[axis] - value) < Math.abs(b[axis] - value) ? a : b
  )
}

function beamContact(points) {
  const halfWidth = 0.077
  const within = points.filter(p => Math.abs(p.x) <= halfWidth)
  for (const edge of [-halfWidth, halfWidth]) {
    const point = planeContact(points, 'x', edge)
    if (point) within.push(point)
  }
  return within.length ? lowest(within) : nearestPoint(points, 'x', 0)
}

const releaseClips = new Set(['grenade-throw', 'throw-ball', 'knife-throw', 'spear-throw', 'overhandthrow'])
const fixed = new Set([
  'Wall',
  'Climbing wall',
  'Ledge',
  'Chair',
  'Writing desk',
  'Rail',
  'Pipe',
  'Balance beam',
  'Drums',
  'Steering wheel'
])
const both = new Set([
  'Twin swords',
  'Greatsword',
  'Crate',
  'Ladder',
  'Rope',
  'Pipe',
  'Bow',
  'Golf club',
  'Steering wheel',
  'Drums',
  'Pickaxe',
  'Shovel'
])

// Precompute a release or pickup from the motion, so seeking backwards
// produces exactly the same prop transform as forward playback.
function event(T, id, rig, pose) {
  const throwing = releaseClips.has(id)
  if (!throwing && !/pickupbox|putdownbox|liftbox|boxlift/.test(id)) return null
  let previous,
    best = -Infinity,
    result
  for (let n = 0; n <= 40; n++) {
    const t = n / 40
    pose(t)
    const p = anchors(T, rig, 0).at
    if (!throwing) p.lerp(anchors(T, rig, 1).at, 0.5)
    const score = throwing ? (previous && p.y > 1.08 ? p.z - previous.z : -Infinity) : -p.y
    if (score > best) {
      result = { t, p }
      best = score
    }
    previous = p
  }
  return result
}

export function mountProps(T, scene, row, rig, pose) {
  const kind = propFor(row)
  if (!kind) return null
  const id = key(row),
    scale = rig.hips.y / 0.96515
  const vec = (x = 0, y = 0, z = 0) => new T.Vector3(x, y, z)
  const up = vec(0, 1),
    forward = vec(0, 0, 1)
  const cue = event(T, id, rig, pose)
  const { group: g, dynamic } = build(T, kind, id, scale)
  const twin = kind === 'Twin swords' ? g.clone() : null
  const root = new T.Group()
  root.add(g)
  if (twin) root.add(twin)
  scene.add(root)
  const seat = (obj, at, y, z) => {
    obj.position.copy(at)
    const x = y.clone().cross(z)
    if (x.lengthSq() < 1e-8) x.set(1, 0, 0).projectOnPlane(y)
    x.normalize()
    obj.quaternion.setFromRotationMatrix(new T.Matrix4().makeBasis(x, y, z.clone().crossVectors(x, y)))
  }
  const held = (obj, hand) => seat(obj, hand.at, hand.edge, hand.aim)
  const smooth = T.MathUtils.smoothstep
  const footprints = ['Ladder', 'Balance beam'].includes(kind)
    ? [soleShape(T, rig, 0), soleShape(T, rig, 1)]
    : null
  const worldSole = side => footprints[side].map(point =>
    rig.bones[16 + side * 4].localToWorld(point.clone())
  )
  const ladderZ = (id === 'ladder-idle' ? 0.194 : 0.238) * scale
  const rungY = (y, radius = 0) =>
    (T.MathUtils.clamp(Math.round(((y - radius) / scale - 0.09) / 0.3), 0, 13) * 0.3 + 0.09) * scale + radius
  function update(t, show = true, after = false) {
    root.visible = show
    // Three alternating climb cycles advance six rungs. The source
    // stores no root travel, so reconstruct it from absolute clip time.
    if (!after) rig.base.position.y = show
      ? kind === 'Balance beam'
        ? 0.366
        : id === 'climb-ladder'
          ? 1.8 * t * scale
          : 0
      : 0
    if (!after) rig.base.position.z = show && kind === 'Balance beam' ? (t - 0.5) * 1.48 * scale : 0
    if (!show) return
    if (id === 'ladder-idle') {
      // The idle is a static stance imported without vertical root
      // travel. Seat its lower bearing shoe on the actual rung.
      const contacts = [0, 1].map(side => {
        const points = worldSole(side)
        return planeContact(points, 'z', ladderZ) ?? nearestPoint(points, 'z', ladderZ)
      }).filter(point => Math.abs(point.z - ladderZ) <= 0.022)
      if (contacts.length) {
        const at = lowest(contacts)
        const radius = Math.sqrt(Math.max(0, 0.022 ** 2 - (at.z - ladderZ) ** 2))
        const lift = rungY(at.y, radius) - at.y
        if (Math.abs(lift) < 0.08) rig.base.position.y += lift
      }
    }
    if (!after && kind === 'Pistol' && !id.includes('reload')) {
      // Importers with a strongly raised collar move the whole shoulder
      // socket when anatomical limits are applied. Fit a compact firing
      // posture before targeting the support palm.
      for (const side of [0, 1]) {
        const [collar, upper, elbow, wrist] = rig.bones.slice(6 + side * 4, 10 + side * 4)
        const neutral = new T.Quaternion()
        const raised = smooth(collar.quaternion.angleTo(neutral), 0.22, 0.34)
        const combined = collar.quaternion.clone().multiply(upper.quaternion)
        collar.quaternion.slerp(neutral, raised)
        upper.quaternion.copy(collar.quaternion.clone().invert().multiply(combined))
        const axis = elbow.position.clone().normalize()
        const direction = axis.clone().applyQuaternion(upper.quaternion)
        const angle = direction.angleTo(axis)
        if (angle > 2.2) {
          const previous = upper.quaternion.clone().multiply(elbow.quaternion).multiply(wrist.quaternion)
          const correction = neutral.setFromUnitVectors(direction, axis)
          upper.quaternion.premultiply(new T.Quaternion().slerp(correction, 1 - 2.2 / angle))
          wrist.quaternion.copy(upper.quaternion.clone().multiply(elbow.quaternion).invert().multiply(previous))
        }
      }
    }
    const r = anchors(T, rig, 0),
      l = anchors(T, rig, 1)
    let right = 1,
      left = 0
    if (fixed.has(kind)) right = 0
    if (both.has(kind)) left = 1
    if (kind === 'Shield' || kind === 'Torch') {
      right = 0
      left = 1
    }
    if (kind === 'Rifle' || kind === 'Pistol' || (kind === 'Spear' && id === 'spear-thrust'))
      left = id.includes('reload') ? 0.25 : 0.8
    if (kind === 'Crate' || kind === 'Phone' || kind === 'Ball') right = left = 0.31
    if (kind === 'Guitar') {
      right = 0.32
      left = 0.63
    }
    if (kind === 'Ladder' && id === 'ladder-idle') left = 0
    if (id === 'weapon-block' || id === 'chop-wood') left = 1
    if (cue && releaseClips.has(id)) right = 1 - smooth(t, cue.t - 0.03, cue.t + 0.035)
    const mid = r.at.clone().lerp(l.at, 0.5)
    const line = l.at.clone().sub(r.at)
    if (!after && !row.digits)
      rig.digits.forEach((digit, i) => {
        const trigger = i >= 3 && i < 6 && ['Pistol', 'Rifle'].includes(kind)
        // Mirror Vesper's hilt curl across the two hands, keeping the
        // trigger finger straighter on firearms.
        const side = i < 15 ? 1 : -1,
          n = i % 15
        const axis =
          n === 0
            ? vec(0.08, 0.18 * side, -0.084 * side)
            : n < 3
              ? vec(0.26, -0.207 * side, 0.134 * side)
              : vec(-0.039, 0.507 * side, 0.861 * side)
        const angle = n === 0 ? 0.43 : n < 3 ? 0.7 : [0.88, 1.34, 0.87][n % 3]
        digit.quaternion.setFromAxisAngle(
          axis.normalize(),
          angle * (side > 0 ? right : left) * (trigger ? 0.44 : 1)
        )
      })
    held(g, r)
    switch (kind) {
      case 'Twin swords':
        held(twin, l)
        break
      case 'Shield':
        seat(g, l.at, l.edge, l.edge.clone().cross(l.fore))
        break
      case 'Foil':
        seat(g, r.at, r.fore, r.edge)
        break
      case 'Pistol': {
        seat(g, r.at, r.edge, r.aim)
        if (!after && !id.includes('reload'))
          support(T, rig, 1, l.at, vec(0.039, -0.025, 0.016).applyQuaternion(g.quaternion).add(r.at), 1, false, 0.4)
        break
      }
      case 'Rifle': {
        // Keep the stock behind the firing hand, using the off hand for
        // elevation while the receiver stays seated against the grip.
        // Place the support palm beneath the fore-end, accounting
        // for the actual grip separation (including after conditioning).
        const direction = line.clone().normalize()
        const rise = up.clone().projectOnPlane(direction).normalize()
        const pitch = Math.asin(T.MathUtils.clamp(0.025 / Math.max(line.length(), 0.001), 0, 0.9))
        const barrel = direction.multiplyScalar(Math.cos(pitch)).addScaledVector(rise, -Math.sin(pitch))
        if (barrel.lengthSq() < 0.01) barrel.copy(r.aim)
        const y = up.clone().projectOnPlane(barrel)
        if (y.lengthSq() < 1e-5) y.copy(r.edge).projectOnPlane(barrel)
        seat(g, r.at, y.normalize(), barrel)
        if (!after && !id.includes('reload'))
          support(
            T,
            rig,
            1,
            l.at,
            r.at
              .clone()
              .addScaledVector(barrel, T.MathUtils.clamp(line.length(), 0.225, 0.403))
              .addScaledVector(y, 0.025),
            1, false, 0.4
          )
        break
      }
      case 'Greatsword':
      case 'Pickaxe':
      case 'Axe':
      case 'Staff':
      case 'Spear':
      case 'Golf club':
      case 'Shovel':
        if (['spear-thrust', 'weapon-block', 'chop-wood', 'shovel-dig'].includes(id)) {
          seat(g, r.at, line.normalize(), r.aim)
          if (id === 'chop-wood') seat(g, r.at, line.negate(), r.aim)
        }
        break
      case 'Bow': {
        const z = line.clone().normalize()
        seat(g, l.at, up.clone().projectOnPlane(z).normalize(), z)
        const draw = id === 'bow-release' ? 0.24 : T.MathUtils.clamp(line.length(), 0.24, 0.98)
        for (const side of [-1, 1]) {
          const a = vec(0, 0.74 * side, -0.23),
            b = vec(0, 0, -draw)
          const string = dynamic[side]
          string.scale.y = a.distanceTo(b)
          string.position.lerpVectors(a, b, 0.5)
          string.quaternion.setFromUnitVectors(up, b.sub(a).normalize())
        }
        break
      }
      case 'Ladder':
        g.position.set(0, 0, ladderZ)
        g.quaternion.identity()
        if (after) break
        {
          const rungX = x => T.MathUtils.clamp(x, -0.33, 0.33)
          for (const [i, h] of [r, l].entries()) {
            if (i === 1 && id === 'ladder-idle') continue
            const y = rungY(h.at.y)
            const contact = 1 - smooth(Math.abs(y - h.at.y), 0.065, 0.142 * scale)
            support(T, rig, i, h.at, vec(rungX(h.at.x), y, g.position.z), contact)
          }
          for (const side of [0, 1]) {
            const points = worldSole(side)
            const at = planeContact(points, 'z', g.position.z) ?? nearestPoint(points, 'z', g.position.z)
            const rung = rungY(at.y, 0.022)
            const contact =
              (1 - smooth(Math.abs(at.y - rung), 0.064, 0.135)) *
              (1 - smooth(Math.abs(at.z - g.position.z), 0.07, 0.19))
            support(T, rig, side, at, vec(rungX(at.x), rung, g.position.z), contact, true)
          }
        }
        break
      case 'Balance beam': {
        g.position.set(0, 0, 0)
        g.quaternion.identity()
        const soles = [0, 1].map(side => beamContact(worldSole(side)))
        const lift = 0.366 - Math.min(...soles.map(v => v.y))
        rig.base.position.y += lift
        if (after) break
        for (const [i, at] of soles.entries()) {
          at.y += lift
          support(
            T,
            rig,
            i,
            at,
            vec(T.MathUtils.clamp(at.x, -0.028, 0.028), 0.366, at.z),
            1 - smooth(at.y, 0.372, 0.425),
            true
          )
        }
        break
      }
      case 'Pipe':
        g.position.set(0, 0, 0.322 * scale)
        g.quaternion.identity()
        break
      case 'Climbing wall':
        g.position.set(0, 0, 0.354 * scale)
        g.quaternion.identity()
        break
      case 'Wall':
        g.position.set(-0.51 * scale, 0, 0)
        g.rotation.set(0, -Math.PI / 2, 0)
        break
      case 'Ledge':
        g.position.set(0, 0, (id === 'climbup-1m-rm' ? 0.69 : 0.164) * scale)
        g.quaternion.identity()
        break
      case 'Rail':
        g.position.set(0, 0, 0.145 * scale)
        g.quaternion.identity()
        g.scale.y = scale
        break
      case 'Chair':
      case 'Writing desk':
      case 'Steering wheel':
        g.position.set(0, 0, (kind === 'Writing desk' ? -0.1 : -0.27) * scale)
        g.quaternion.identity()
        break
      case 'Drums':
        g.position.set(0, 0, 0)
        g.quaternion.identity()
        break
      case 'Crate': {
        g.position.copy(mid)
        g.quaternion.identity()
        g.scale.x = 1
        if (cue) {
          const drop = id.includes('putdownbox')
          const hold = drop ? 1 - smooth(t, cue.t, cue.t + 0.05) : smooth(t, cue.t - 0.05, cue.t)
          g.position.lerp(cue.p, 1 - hold)
          g.position.y += 0.11 * (1 - hold)
        }
        g.position.y = Math.max(0.17, g.position.y)
        const across = line.clone().setY(0).normalize()
        if (across.lengthSq() > 0.01) seat(g, g.position, up, across.clone().cross(up))
        break
      }
      case 'Rope': {
        const pull = id === 'rope-pull'
        g.position.copy(mid)
        const axis = pull ? line.normalize() : up
        g.quaternion.setFromUnitVectors(up, axis)
        g.position.addScaledVector(axis, pull ? 1.6 : 2.04)
        break
      }
      case 'Torch':
        held(g, l)
        break
      case 'Lantern':
        g.quaternion.identity()
        break
      case 'Phone':
        if (id === 'texting-walk') {
          g.position.copy(mid)
          g.rotation.set(0.7, 0, 0)
        } else g.rotation.set(0, -Math.PI / 2, 0.16)
        break
      case 'Guitar':
        g.position.copy(r.at)
        g.position.z -= 0.062
        g.rotation.set(0, -0.28, 0.3)
        break
    }
    if (cue && releaseClips.has(id) && t >= cue.t) {
      const seconds = (t - cue.t) * row.duration
      g.position.copy(cue.p).add(vec(0, 1.42 * seconds - 4.905 * seconds * seconds, 6 * seconds))
      g.quaternion.setFromUnitVectors(up, vec(0, 1.42 - 9.81 * seconds, 6).normalize())
      g.visible = g.position.y > 0
    } else g.visible = true
  }
  return {
    root,
    update,
    realign(t, show = true) { update(t, show, true) },
    dispose() {
      root.removeFromParent()
      rig.base.position.set(0, 0, 0)
      const geometries = new Set(),
        materials = new Set()
      root.traverse((m) => {
        if (m.isMesh) {
          geometries.add(m.geometry)
          materials.add(m.material)
        }
      })
      for (const resource of [...geometries, ...materials]) resource.dispose()
    }
  }
}
