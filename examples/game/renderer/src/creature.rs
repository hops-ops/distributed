//! Monsters grown from a seed. A kind gives a skeleton and the masses around
//! it, the seed its size, girth, coat and horns. The skin is one smooth
//! surface: round cones and ellipsoids around the bones, blended, meshed with
//! surface nets and bound to the bones by distance. Nothing is keyframed:
//! [`Form::pose`] computes every bone from how far the creature has walked and
//! what it is doing. Model space is metres, feet at y = 0, facing +X.
use std::f32::consts::{PI, TAU};

pub(crate) type V = [f32; 3];
/// A rotation, `[x, y, z, w]`.
pub(crate) type Q = [f32; 4];

pub(crate) const HIPS: usize = 0;
pub(crate) const SPINE: usize = 1;
pub(crate) const CHEST: usize = 2;
pub(crate) const NECK: usize = 3;
pub(crate) const HEAD: usize = 4;
pub(crate) const JAW: usize = 5;
pub(crate) const TAIL: usize = 6;
/// Four legs of three bones: front left, front right, rear left, rear right.
pub(crate) const LEG: usize = 9;
pub(crate) const BONES: usize = 21;

/// How much of a gait cycle a foot stands.
const STANCE: f32 = 0.56;
/// Trot: diagonal feet land together.
const OFFSET: [f32; 4] = [0., 0.5, 0.5, 0.];

fn add(a: V, b: V) -> V {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn mul(a: V, s: f32) -> V {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn len(a: V) -> f32 {
    dot(a, a).sqrt()
}
fn unit(a: V) -> V {
    let l = len(a);
    if l > 1e-9 {
        mul(a, 1. / l)
    } else {
        [1., 0., 0.]
    }
}
fn mix(a: V, b: V, t: f32) -> V {
    add(a, mul(sub(b, a), t))
}
fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn turn(axis: V, angle: f32) -> Q {
    let (s, c) = (angle * 0.5).sin_cos();
    [axis[0] * s, axis[1] * s, axis[2] * s, c]
}
/// `b`, then `a`.
fn then(a: Q, b: Q) -> Q {
    let (av, bv) = ([a[0], a[1], a[2]], [b[0], b[1], b[2]]);
    let v = add(add(mul(bv, a[3]), mul(av, b[3])), cross(av, bv));
    [v[0], v[1], v[2], a[3] * b[3] - dot(av, bv)]
}
pub(crate) fn rotate(q: Q, v: V) -> V {
    let u = [q[0], q[1], q[2]];
    let t = mul(cross(u, v), 2.);
    add(add(v, mul(t, q[3])), cross(u, t))
}
/// The shortest turn from one direction to another.
fn arc(from: V, to: V) -> Q {
    let (from, to) = (unit(from), unit(to));
    let d = dot(from, to);
    if d < -0.9999 {
        return turn([0., 0., 1.], PI);
    }
    let c = cross(from, to);
    let q = [c[0], c[1], c[2], 1. + d];
    let l = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    q.map(|x| x / l)
}
fn about_z(v: V, angle: f32) -> V {
    let (s, c) = angle.sin_cos();
    [c * v[0] - s * v[1], s * v[0] + c * v[1], v[2]]
}

struct Rng(u32);
impl Rng {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
        let word = ((self.0 >> ((self.0 >> 28) + 4)) ^ self.0).wrapping_mul(277_803_737);
        word ^ (word >> 22)
    }
    fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * (self.next() >> 8) as f32 / (1u32 << 24) as f32
    }
    fn pick(&mut self, n: u32) -> u32 {
        self.next() % n
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Kind {
    /// Lean and long-legged, with a long tail and swept horns.
    Stalker,
    /// Heavy in the shoulder, with a broad jaw and tusks.
    Mauler,
}

#[derive(Clone, Copy)]
enum Shape {
    Cone { a: V, b: V, ra: f32, rb: f32 },
    Ball { c: V, r: V },
}

/// A mass of flesh on a bone.
#[derive(Clone, Copy)]
struct Part {
    shape: Shape,
    bone: usize,
    /// How widely it melts into its neighbours (m).
    blend: f32,
    /// The lower jaw is its own surface, so the mouth can open.
    jaw: bool,
}

impl Part {
    fn distance(&self, p: V) -> f32 {
        match self.shape {
            Shape::Ball { c, r } => {
                let q = sub(p, c);
                let k0 = len([q[0] / r[0], q[1] / r[1], q[2] / r[2]]);
                let k1 = len([
                    q[0] / (r[0] * r[0]),
                    q[1] / (r[1] * r[1]),
                    q[2] / (r[2] * r[2]),
                ]);
                if k1 < 1e-6 {
                    -r[0].min(r[1]).min(r[2])
                } else {
                    k0 * (k0 - 1.) / k1
                }
            }
            Shape::Cone { a, b, ra, rb } => {
                let ba = sub(b, a);
                let l2 = dot(ba, ba);
                let rr = ra - rb;
                let a2 = l2 - rr * rr;
                let il2 = 1. / l2;
                let pa = sub(p, a);
                let y = dot(pa, ba);
                let z = y - l2;
                let x = sub(mul(pa, l2), mul(ba, y));
                let x2 = dot(x, x);
                let y2 = y * y * l2;
                let z2 = z * z * l2;
                let k = rr.signum() * rr * rr * x2;
                if z.signum() * a2 * z2 > k {
                    (x2 + z2).sqrt() * il2 - rb
                } else if y.signum() * a2 * y2 < k {
                    (x2 + y2).sqrt() * il2 - ra
                } else {
                    ((x2 * a2 * il2).sqrt() + y * rr) * il2 - ra
                }
            }
        }
    }

    fn bounds(&self) -> (V, V) {
        match self.shape {
            Shape::Ball { c, r } => (sub(c, r), add(c, r)),
            Shape::Cone { a, b, ra, rb } => (
                [0, 1, 2].map(|i| (a[i] - ra).min(b[i] - rb)),
                [0, 1, 2].map(|i| (a[i] + ra).max(b[i] + rb)),
            ),
        }
    }
}

/// A horn, tooth, claw or spine: a curved cone fixed to one bone.
#[derive(Clone, Copy)]
struct Spike {
    base: V,
    tip: V,
    /// Where the middle is pulled to, off the straight line.
    bend: V,
    radius: f32,
    bone: usize,
    color: V,
}

/// What the hide shader paints with.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Coat {
    pub base: V,
    pub belly: V,
    pub mark: V,
    /// 0 stripes, 1 spots, 2 saddle, 3 plain.
    pub pattern: u32,
    /// How coarse its fur is, 0 to 1.
    pub grain: f32,
    pub seed: f32,
    /// Where its nose is along the rest body (m, unscaled).
    pub nose: f32,
}

/// How far a rest position is squeezed to fit a colour, and back.
pub(crate) const REST_SPAN: f32 = 4.;

/// One creature's vertices, ready for a skinned mesh.
#[derive(Default)]
pub(crate) struct Skinned {
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    /// The hide carries where each point is on the rest body, as
    /// `p / REST_SPAN + 0.5`, for a coat painted per pixel. Hard parts
    /// carry their colour.
    pub colors: Vec<f32>,
    /// The hide: how far the rest skin faces up (-1 to 1), and how far
    /// out on a limb, the tail or the muzzle it is (0 to 1).
    pub uvs: Vec<f32>,
    /// The hide: inside the mouth (0 to 1), and on the trunk or head
    /// rather than a leg (0 to 1).
    pub marks: Vec<f32>,
    pub joints: Vec<u16>,
    pub weights: Vec<f32>,
    pub indices: Vec<u32>,
}

impl Skinned {
    fn push(&mut self, p: V, n: V, color: V, masks: [f32; 4], bones: [(usize, f32); 4]) -> u32 {
        let index = (self.positions.len() / 3) as u32;
        self.positions.extend(p);
        self.normals.extend(n);
        self.colors.extend(color);
        self.uvs.extend(&masks[..2]);
        self.marks.extend(&masks[2..]);
        self.joints.extend(bones.map(|(b, _)| b as u16));
        self.weights.extend(bones.map(|(_, w)| w));
        index
    }
    pub fn vertices(&self) -> usize {
        self.positions.len() / 3
    }
}

/// What the creature is doing this frame.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Drive {
    /// Where in its gait cycle it is, 0 to 1. Advance it by distance
    /// travelled over [`Form::cycle`], so planted feet do not slide.
    pub phase: f32,
    /// 0 standing, 1 running.
    pub moving: f32,
    /// Seconds, for breath and idle sway.
    pub clock: f32,
    /// The wind-up of a blow, 0 to 1.
    pub charge: f32,
    /// The blow itself, 0 to 1, or negative when there is none.
    pub swing: f32,
    /// How far it has fallen, 0 to 1.
    pub dead: f32,
    /// A hit just taken, 1 fading to 0.
    pub flash: f32,
}

pub(crate) type Bones = [(V, Q); BONES];

/// A creature's rest skeleton and how it moves.
pub(crate) struct Form {
    /// Where each bone starts, at rest.
    pub rest: [V; BONES],
    toes: [V; 4],
    pub size: f32,
    /// The top of its back (m), for what floats above it.
    pub height: f32,
    /// Metres of ground to one gait cycle.
    pub cycle: f32,
    /// Half its width at the flank and how high its body hangs.
    flank: f32,
    hang: f32,
    /// Which side it falls on, and a phase of its own.
    side: f32,
    wander: f32,
}

pub(crate) struct Creature {
    pub form: Form,
    pub hide: Skinned,
    /// Horns, teeth, claws and spines.
    pub hard: Skinned,
    pub eyes: Skinned,
    /// What its eyes glow.
    pub glow: V,
    pub coat: Coat,
}

/// A colour as it is written for the screen, in the light the shaders add up.
fn rgb(hex: u32) -> V {
    [16, 8, 0].map(|s| (((hex >> s) & 255) as f32 / 255.).powf(2.2))
}

fn ball(c: V, r: V, bone: usize, blend: f32) -> Part {
    Part {
        shape: Shape::Ball { c, r },
        bone,
        blend,
        jaw: false,
    }
}
fn cone(a: V, b: V, ra: f32, rb: f32, bone: usize, blend: f32) -> Part {
    Part {
        shape: Shape::Cone { a, b, ra, rb },
        bone,
        blend,
        jaw: false,
    }
}

const IVORY: u32 = 0xd9cdb0;
const HORN: u32 = 0x3b3129;
const CLAW: u32 = 0x1d1a18;

struct Draft {
    rest: [V; BONES],
    toes: [V; 4],
    tail_tip: V,
    snout: V,
    parts: Vec<Part>,
    spikes: Vec<Spike>,
    eye: (V, f32),
    cycle: f32,
    flank: f32,
    hang: f32,
    coats: &'static [[u32; 3]],
    glows: &'static [u32],
}

impl Draft {
    /// How far out a point of a bone's skin is (0 at the body, 1 at a paw,
    /// the tail's tip or the nose), and whether it is trunk or head.
    fn region(&self, bone: usize, p: V) -> (f32, f32) {
        if bone >= LEG {
            (1. - smooth(0.04, 0.36, p[1]), 0.)
        } else if bone >= TAIL {
            (smooth(self.rest[TAIL][0], self.tail_tip[0], p[0]), 1.)
        } else if bone == HEAD || bone == JAW {
            (
                0.75 * smooth(self.rest[HEAD][0] + 0.1, self.snout[0], p[0]),
                1.,
            )
        } else {
            (0., 1.)
        }
    }

    /// One leg's bones and flesh. `joints` are its root, knee, ankle and toe
    /// on the creature's left; `radii` its thickness from root to toe.
    fn leg(&mut self, leg: usize, joints: [V; 4], muscle: V, radii: [f32; 5], paw: V, claw: f32) {
        let side = if leg.is_multiple_of(2) { -1. } else { 1. };
        let [root, knee, ankle, toe] = joints.map(|[x, y, z]| [x, y, z * side]);
        let bone = LEG + leg * 3;
        self.rest[bone] = root;
        self.rest[bone + 1] = knee;
        self.rest[bone + 2] = ankle;
        self.toes[leg] = toe;
        let belly = add(mix(root, knee, 0.42), [-0.01, 0.015, 0.]);
        let pad = add(toe, [0.005, paw[1], 0.]);
        self.parts.extend([
            ball(belly, muscle, bone, 0.07),
            cone(root, knee, radii[0], radii[1], bone, 0.05),
            // The joints stand out of the leg.
            ball(knee, [radii[1] * 1.16; 3], bone + 1, 0.03),
            cone(knee, ankle, radii[2], radii[3], bone + 1, 0.035),
            ball(
                add(ankle, [-radii[3] * 0.25, 0., 0.]),
                [radii[3] * 1.3, radii[3] * 1.2, radii[3] * 1.15],
                bone + 2,
                0.025,
            ),
            cone(
                ankle,
                add(toe, [-0.03, paw[1] * 0.95, 0.]),
                radii[3],
                radii[4],
                bone + 2,
                0.03,
            ),
            ball(pad, [paw[0] * 0.8, paw[1], paw[2]], bone + 2, 0.02),
        ]);
        for at in [-1., 0., 1.] {
            let z = at * paw[2] * 0.66;
            let knuckle = add(pad, [paw[0] * (0.62 - 0.12 * at * at), -paw[1] * 0.12, z]);
            self.parts.push(ball(
                knuckle,
                [paw[0] * 0.46, paw[1] * 0.8, paw[2] * 0.34],
                bone + 2,
                0.012,
            ));
            let base = add(knuckle, [paw[0] * 0.3, paw[1] * 0.1, 0.]);
            self.spikes.push(Spike {
                base,
                tip: add(base, [claw * 3., -paw[1] * 0.78, z * 0.1]),
                bend: [claw * 1.1, claw * 1.1, 0.],
                radius: claw,
                bone: bone + 2,
                color: rgb(CLAW),
            });
        }
    }

    /// A row of teeth on both sides, from the back of the mouth forward.
    fn teeth(&mut self, from: V, to: V, count: usize, length: f32, bone: usize) {
        for side in [-1., 1.] {
            for i in 0..count {
                let t = (i as f32 + 0.5) / count as f32;
                let mut base = mix(from, to, t);
                base[2] *= side;
                let size = length * (0.75 + 0.5 * ((i * 7 + 3) % 5) as f32 / 4.);
                self.spikes.push(Spike {
                    base,
                    tip: add(base, [size * 0.12, -size, 0.]),
                    bend: [0.; 3],
                    radius: size.abs() * 0.36,
                    bone,
                    color: rgb(IVORY),
                });
            }
        }
    }
}

fn stalker(rng: &mut Rng) -> Draft {
    let mut d = Draft {
        rest: [[0.; 3]; BONES],
        toes: [[0.; 3]; 4],
        tail_tip: [-1.52, 0.60, 0.],
        snout: [0., 0., 0.],
        parts: vec![],
        spikes: vec![],
        eye: ([0.; 3], 0.017),
        cycle: 1.0,
        flank: 0.17,
        hang: 0.80,
        coats: &[
            // Wolf grey, tawny, ash, charcoal and a mossy brown.
            [0x9a9388, 0xcfc7b8, 0x4c4741],
            [0xb08a60, 0xdcc9a4, 0x5a4530],
            [0xbab3a2, 0xe6dfce, 0x6e6558],
            [0x6f7075, 0xa3a3a6, 0x37373c],
            [0x8a8562, 0xbfb996, 0x45432f],
        ],
        glows: &[0xffb347, 0xff5a36, 0xd8ff5a, 0x7fe9ff],
    };
    let head = [0.70, 0.98, 0.];
    d.rest[HIPS] = [-0.44, 0.80, 0.];
    d.rest[SPINE] = [-0.12, 0.84, 0.];
    d.rest[CHEST] = [0.20, 0.82, 0.];
    d.rest[NECK] = [0.42, 0.88, 0.];
    d.rest[HEAD] = head;
    d.rest[JAW] = add(head, [0.03, -0.055, 0.]);
    d.rest[TAIL] = [-0.60, 0.80, 0.];
    d.rest[TAIL + 1] = [-0.90, 0.74, 0.];
    d.rest[TAIL + 2] = [-1.20, 0.66, 0.];
    d.snout = add(head, [0.37, -0.055, 0.]);
    d.parts.extend([
        ball([-0.42, 0.80, 0.], [0.21, 0.155, 0.155], HIPS, 0.09),
        ball([-0.13, 0.84, 0.], [0.27, 0.125, 0.13], SPINE, 0.09),
        ball([0.17, 0.77, 0.], [0.26, 0.225, 0.185], CHEST, 0.09),
        // Shoulder blades and a maned neck.
        ball([0.22, 0.945, 0.], [0.16, 0.07, 0.1], CHEST, 0.07),
        cone(
            [0.32, 0.84, 0.],
            [0.68, 0.955, 0.],
            0.145,
            0.092,
            NECK,
            0.07,
        ),
        ball([0.47, 0.975, 0.], [0.15, 0.06, 0.07], NECK, 0.06),
        ball(
            add(head, [0.03, 0.005, 0.]),
            [0.14, 0.098, 0.102],
            HEAD,
            0.05,
        ),
        cone(
            add(head, [0.10, -0.012, 0.]),
            add(head, [0.345, -0.045, 0.]),
            0.074,
            0.043,
            HEAD,
            0.045,
        ),
        // The bridge of the nose and its pad.
        ball(
            add(head, [0.36, -0.03, 0.]),
            [0.03, 0.026, 0.034],
            HEAD,
            0.02,
        ),
        cone(d.rest[TAIL], d.rest[TAIL + 1], 0.078, 0.052, TAIL, 0.07),
        cone(
            d.rest[TAIL + 1],
            d.rest[TAIL + 2],
            0.052,
            0.034,
            TAIL + 1,
            0.04,
        ),
        cone(d.rest[TAIL + 2], d.tail_tip, 0.034, 0.013, TAIL + 2, 0.03),
    ]);
    for side in [-1., 1.] {
        d.parts.extend([
            // A heavy brow over each eye.
            ball(
                add(head, [0.1, 0.058, 0.052 * side]),
                [0.062, 0.03, 0.04],
                HEAD,
                0.028,
            ),
            ball(
                add(head, [0.02, -0.04, 0.066 * side]),
                [0.085, 0.06, 0.045],
                HEAD,
                0.04,
            ),
            // The lips over the teeth.
            cone(
                add(head, [0.13, -0.05, 0.05 * side]),
                add(head, [0.33, -0.062, 0.026 * side]),
                0.024,
                0.016,
                HEAD,
                0.022,
            ),
            // Ears laid back.
            cone(
                add(head, [-0.05, 0.06, 0.08 * side]),
                add(head, [-0.17, 0.155, 0.13 * side]),
                0.04,
                0.01,
                HEAD,
                0.02,
            ),
        ]);
    }
    let jaw_tip = add(head, [0.335, -0.122, 0.]);
    d.parts.extend([
        Part {
            jaw: true,
            ..cone(d.rest[JAW], jaw_tip, 0.05, 0.03, JAW, 0.03)
        },
        Part {
            jaw: true,
            ..ball(
                add(d.rest[JAW], [0.03, -0.01, 0.]),
                [0.075, 0.05, 0.075],
                JAW,
                0.03,
            )
        },
    ]);
    d.leg(
        0,
        [
            [0.26, 0.64, 0.155],
            [0.08, 0.40, 0.165],
            [0.19, 0.14, 0.165],
            [0.27, 0., 0.165],
        ],
        [0.115, 0.17, 0.08],
        [0.085, 0.058, 0.052, 0.036, 0.034],
        [0.085, 0.04, 0.062],
        0.012,
    );
    d.leg(
        2,
        [
            [-0.42, 0.66, 0.14],
            [-0.24, 0.44, 0.16],
            [-0.50, 0.22, 0.16],
            [-0.40, 0., 0.16],
        ],
        [0.145, 0.185, 0.092],
        [0.1, 0.064, 0.056, 0.035, 0.034],
        [0.085, 0.04, 0.062],
        0.012,
    );
    for leg in [1, 3] {
        mirror(&mut d, leg);
    }
    d.teeth(
        add(head, [0.15, -0.07, 0.056]),
        add(head, [0.335, -0.082, 0.028]),
        7,
        0.028,
        HEAD,
    );
    d.teeth(
        add(head, [0.14, -0.092, 0.042]),
        add(head, [0.32, -0.1, 0.022]),
        7,
        -0.024,
        JAW,
    );
    // Sabre fangs.
    let fang = rng.range(0.07, 0.11);
    for side in [-1., 1.] {
        let base = add(head, [0.31, -0.07, 0.036 * side]);
        d.spikes.push(Spike {
            base,
            tip: add(base, [-0.012, -fang, 0.004 * side]),
            bend: [0.016, 0., 0.],
            radius: 0.0125,
            bone: HEAD,
            color: rgb(IVORY),
        });
    }
    let horn = rng.range(0.16, 0.34);
    let rise = rng.range(0.25, 0.75);
    for side in [-1., 1.] {
        let base = add(head, [-0.005, 0.085, 0.05 * side]);
        d.spikes.push(Spike {
            base,
            tip: add(base, [-horn, horn * rise, horn * 0.28 * side]),
            bend: [horn * 0.1, horn * 0.34, 0.],
            radius: 0.031,
            bone: HEAD,
            color: rgb(HORN),
        });
    }
    // A ridge of spines from the neck to the loin.
    let ridge = 7 + rng.pick(4) as usize;
    let tall = rng.range(0.05, 0.1);
    for i in 0..ridge {
        let t = i as f32 / (ridge - 1) as f32;
        let x = 0.55 - 0.86 * t;
        let (y, bone) = if x > 0.36 {
            (0.84 + (x - 0.32) / 0.36 * 0.115 + 0.165, NECK)
        } else if x > 0.02 {
            (1.0 - (0.24 - x).abs() * 0.14, CHEST)
        } else {
            (0.955 - (x + 0.13).abs() * 0.04, SPINE)
        };
        let size = tall * (1. - 0.55 * t) * (0.8 + 0.4 * ((i * 5) % 3) as f32 / 2.);
        d.spikes.push(Spike {
            base: [x, y - 0.015, 0.],
            tip: [x - size * 0.9, y + size, 0.],
            bend: [size * 0.2, size * 0.25, 0.],
            radius: 0.018,
            bone,
            color: rgb(HORN),
        });
    }
    d.eye = (add(head, [0.142, 0.034, 0.072]), 0.021);
    d
}

fn mauler(rng: &mut Rng) -> Draft {
    let mut d = Draft {
        rest: [[0.; 3]; BONES],
        toes: [[0.; 3]; 4],
        tail_tip: [-0.88, 0.42, 0.],
        snout: [0., 0., 0.],
        parts: vec![],
        spikes: vec![],
        eye: ([0.; 3], 0.02),
        cycle: 0.95,
        flank: 0.29,
        hang: 0.78,
        coats: &[
            // Slate, bear brown, a dark umber and a mossy grey.
            [0x8b8c8e, 0xb5b0a6, 0x444548],
            [0x9c7650, 0xcfb58c, 0x4a3726],
            [0x775f5a, 0xa98e84, 0x3a2c2a],
            [0x85886a, 0xb9b694, 0x414430],
        ],
        glows: &[0xff4a2e, 0xffa63d, 0xf2ff7a],
    };
    let head = [0.63, 0.82, 0.];
    d.rest[HIPS] = [-0.40, 0.68, 0.];
    d.rest[SPINE] = [-0.10, 0.80, 0.];
    d.rest[CHEST] = [0.20, 0.88, 0.];
    d.rest[NECK] = [0.40, 0.90, 0.];
    d.rest[HEAD] = head;
    d.rest[JAW] = add(head, [0.02, -0.095, 0.]);
    d.rest[TAIL] = [-0.56, 0.67, 0.];
    d.rest[TAIL + 1] = [-0.68, 0.61, 0.];
    d.rest[TAIL + 2] = [-0.78, 0.52, 0.];
    d.snout = add(head, [0.345, -0.07, 0.]);
    d.parts.extend([
        ball([-0.38, 0.68, 0.], [0.24, 0.20, 0.21], HIPS, 0.11),
        ball([-0.08, 0.725, 0.], [0.30, 0.23, 0.24], SPINE, 0.11),
        ball([0.20, 0.80, 0.], [0.30, 0.31, 0.30], CHEST, 0.11),
        ball([0.15, 1.03, 0.], [0.25, 0.14, 0.20], CHEST, 0.10),
        cone([0.36, 0.90, 0.], [0.60, 0.84, 0.], 0.215, 0.175, NECK, 0.09),
        ball(add(head, [0.04, 0.02, 0.]), [0.19, 0.16, 0.168], HEAD, 0.06),
        cone(
            add(head, [0.12, -0.018, 0.]),
            add(head, [0.325, -0.058, 0.]),
            0.128,
            0.098,
            HEAD,
            0.05,
        ),
        cone(d.rest[TAIL], d.rest[TAIL + 1], 0.075, 0.055, TAIL, 0.07),
        cone(
            d.rest[TAIL + 1],
            d.rest[TAIL + 2],
            0.055,
            0.04,
            TAIL + 1,
            0.04,
        ),
        cone(d.rest[TAIL + 2], d.tail_tip, 0.04, 0.022, TAIL + 2, 0.03),
    ]);
    for side in [-1., 1.] {
        d.parts.extend([
            ball(
                add(head, [0.165, 0.095, 0.075 * side]),
                [0.075, 0.042, 0.062],
                HEAD,
                0.035,
            ),
            ball(
                add(head, [0.04, -0.075, 0.115 * side]),
                [0.105, 0.085, 0.062],
                HEAD,
                0.045,
            ),
            // Small torn ears.
            cone(
                add(head, [-0.05, 0.13, 0.135 * side]),
                add(head, [-0.11, 0.2, 0.2 * side]),
                0.04,
                0.014,
                HEAD,
                0.02,
            ),
        ]);
    }
    let jaw_tip = add(head, [0.335, -0.2, 0.]);
    d.parts.extend([
        Part {
            jaw: true,
            ..cone(d.rest[JAW], jaw_tip, 0.098, 0.078, JAW, 0.04)
        },
        Part {
            jaw: true,
            ..ball(
                add(jaw_tip, [-0.01, -0.02, 0.]),
                [0.085, 0.06, 0.085],
                JAW,
                0.04,
            )
        },
    ]);
    d.leg(
        0,
        [
            [0.24, 0.66, 0.25],
            [0.10, 0.40, 0.27],
            [0.20, 0.14, 0.27],
            [0.30, 0., 0.27],
        ],
        [0.165, 0.225, 0.122],
        [0.128, 0.098, 0.088, 0.072, 0.066],
        [0.122, 0.058, 0.1],
        0.018,
    );
    d.leg(
        2,
        [
            [-0.38, 0.56, 0.19],
            [-0.22, 0.38, 0.21],
            [-0.46, 0.19, 0.21],
            [-0.36, 0., 0.21],
        ],
        [0.155, 0.185, 0.112],
        [0.112, 0.082, 0.068, 0.052, 0.05],
        [0.1, 0.05, 0.086],
        0.016,
    );
    for leg in [1, 3] {
        mirror(&mut d, leg);
    }
    d.teeth(
        add(head, [0.17, -0.105, 0.105]),
        add(head, [0.34, -0.12, 0.062]),
        5,
        0.03,
        HEAD,
    );
    d.teeth(
        add(head, [0.16, -0.125, 0.082]),
        add(head, [0.31, -0.135, 0.05]),
        5,
        -0.026,
        JAW,
    );
    // Tusks from the lower jaw.
    let tusk = rng.range(0.11, 0.19);
    for side in [-1., 1.] {
        let base = add(head, [0.27, -0.15, 0.085 * side]);
        d.spikes.push(Spike {
            base,
            tip: add(base, [0.035, tusk, 0.045 * side]),
            bend: [0.035, 0., 0.02 * side],
            radius: 0.024,
            bone: JAW,
            color: rgb(IVORY),
        });
    }
    let horn = rng.range(0.2, 0.36);
    let forward = rng.range(-0.3, 0.6);
    for side in [-1., 1.] {
        let base = add(head, [0.0, 0.125, 0.13 * side]);
        d.spikes.push(Spike {
            base,
            tip: add(base, [horn * forward, horn * 0.75, horn * 0.62 * side]),
            bend: [-horn * 0.12, -horn * 0.05, horn * 0.3 * side],
            radius: 0.05,
            bone: HEAD,
            color: rgb(HORN),
        });
    }
    // Plates of horn down the hump and back.
    let plates = 5 + rng.pick(3) as usize;
    let tall = rng.range(0.09, 0.16);
    for i in 0..plates {
        let t = i as f32 / (plates - 1) as f32;
        let x = 0.33 - 0.78 * t;
        let (y, bone) = if x > -0.02 {
            (1.165 - (x - 0.15).powi(2) * 2.2, CHEST)
        } else if x > -0.26 {
            (0.955 + (x + 0.26) * 0.55, SPINE)
        } else {
            (0.875 + (x + 0.45) * 0.42, HIPS)
        };
        let size = tall * (1. - 0.5 * (t - 0.2).abs());
        d.spikes.push(Spike {
            base: [x, y - 0.03, 0.],
            tip: [x - size * 0.7, y + size, 0.],
            bend: [size * 0.25, size * 0.2, 0.],
            radius: 0.038,
            bone,
            color: rgb(HORN),
        });
    }
    d.eye = (add(head, [0.185, 0.085, 0.125]), 0.021);
    d
}

/// The right leg of a pair is its left one, mirrored.
fn mirror(d: &mut Draft, leg: usize) {
    let (from, to) = (LEG + (leg - 1) * 3, LEG + leg * 3);
    let flip = |[x, y, z]: V| [x, y, -z];
    for i in 0..3 {
        d.rest[to + i] = flip(d.rest[from + i]);
    }
    d.toes[leg] = flip(d.toes[leg - 1]);
    let parts: Vec<_> = d
        .parts
        .iter()
        .filter(|p| (from..from + 3).contains(&p.bone))
        .map(|p| Part {
            shape: match p.shape {
                Shape::Ball { c, r } => Shape::Ball { c: flip(c), r },
                Shape::Cone { a, b, ra, rb } => Shape::Cone {
                    a: flip(a),
                    b: flip(b),
                    ra,
                    rb,
                },
            },
            bone: p.bone + 3,
            ..*p
        })
        .collect();
    d.parts.extend(parts);
    let spikes: Vec<_> = d
        .spikes
        .iter()
        .filter(|s| (from..from + 3).contains(&s.bone))
        .map(|s| Spike {
            base: flip(s.base),
            tip: flip(s.tip),
            bend: flip(s.bend),
            bone: s.bone + 3,
            ..*s
        })
        .collect();
    d.spikes.extend(spikes);
}

/// A grid of distances to the skin: negative inside.
struct Field {
    min: V,
    n: [usize; 3],
    cell: f32,
    values: Vec<f32>,
}

impl Field {
    fn new(parts: &[Part], cell: f32) -> Self {
        let margin = cell * 3. + parts.iter().fold(0f32, |m, p| m.max(p.blend));
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for part in parts {
            let (a, b) = part.bounds();
            for i in 0..3 {
                lo[i] = lo[i].min(a[i] - margin);
                hi[i] = hi[i].max(b[i] + margin);
            }
        }
        let n = [0, 1, 2].map(|i| ((hi[i] - lo[i]) / cell).ceil() as usize + 1);
        let mut field = Self {
            min: lo,
            n,
            cell,
            values: vec![1e3; n[0] * n[1] * n[2]],
        };
        for part in parts {
            let (a, b) = part.bounds();
            let reach = part.blend + cell * 2.;
            let from =
                [0, 1, 2].map(|i| (((a[i] - reach - lo[i]) / cell).floor().max(0.)) as usize);
            let to = [0, 1, 2]
                .map(|i| ((((b[i] + reach - lo[i]) / cell).ceil()) as usize).min(n[i] - 1));
            for k in from[2]..=to[2] {
                for j in from[1]..=to[1] {
                    for i in from[0]..=to[0] {
                        let d = part.distance(field.at(i, j, k));
                        let v = &mut field.values[(k * n[1] + j) * n[0] + i];
                        let h = (part.blend - (*v - d).abs()).max(0.) / part.blend;
                        *v = v.min(d) - h * h * part.blend * 0.25;
                    }
                }
            }
        }
        field
    }

    fn at(&self, i: usize, j: usize, k: usize) -> V {
        [
            self.min[0] + i as f32 * self.cell,
            self.min[1] + j as f32 * self.cell,
            self.min[2] + k as f32 * self.cell,
        ]
    }

    fn value(&self, i: usize, j: usize, k: usize) -> f32 {
        self.values[(k * self.n[1] + j) * self.n[0] + i]
    }

    /// Surface nets: one vertex in every cell the skin passes through, and
    /// a quad across every grid edge that crosses it.
    fn skin(&self) -> (Vec<V>, Vec<V>, Vec<[u32; 4]>) {
        let cells = [self.n[0] - 1, self.n[1] - 1, self.n[2] - 1];
        let mut index = vec![u32::MAX; cells[0] * cells[1] * cells[2]];
        let (mut points, mut normals) = (vec![], vec![]);
        let slot = |i: usize, j: usize, k: usize| (k * cells[1] + j) * cells[0] + i;
        for k in 0..cells[2] {
            for j in 0..cells[1] {
                for i in 0..cells[0] {
                    let corner: [f32; 8] = std::array::from_fn(|c| {
                        self.value(i + (c & 1), j + ((c >> 1) & 1), k + (c >> 2))
                    });
                    let inside = corner.iter().filter(|v| **v < 0.).count();
                    if inside == 0 || inside == 8 {
                        continue;
                    }
                    let (mut sum, mut crossings) = ([0f32; 3], 0f32);
                    for a in 0..8usize {
                        for axis in 0..3 {
                            let b = a | (1 << axis);
                            if a == b || (corner[a] < 0.) == (corner[b] < 0.) {
                                continue;
                            }
                            let t = corner[a] / (corner[a] - corner[b]);
                            let mut p = [(a & 1) as f32, ((a >> 1) & 1) as f32, (a >> 2) as f32];
                            p[axis] += t;
                            sum = add(sum, p);
                            crossings += 1.;
                        }
                    }
                    let local = mul(sum, 1. / crossings);
                    let gradient = [0, 1, 2].map(|axis| {
                        (0..8usize)
                            .map(|c| {
                                if c & (1 << axis) != 0 {
                                    corner[c]
                                } else {
                                    -corner[c]
                                }
                            })
                            .sum::<f32>()
                    });
                    index[slot(i, j, k)] = points.len() as u32;
                    points.push(add(self.at(i, j, k), mul(local, self.cell)));
                    normals.push(unit(gradient));
                }
            }
        }
        let mut quads = vec![];
        for k in 1..cells[2] {
            for j in 1..cells[1] {
                for i in 1..cells[0] {
                    let here = self.value(i, j, k) < 0.;
                    for axis in 0..3 {
                        let mut next = [i, j, k];
                        next[axis] += 1;
                        if here == (self.value(next[0], next[1], next[2]) < 0.) {
                            continue;
                        }
                        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                        let around = [[0, 0], [1, 0], [1, 1], [0, 1]].map(|[du, dv]| {
                            let mut c = [i, j, k];
                            c[u] -= du;
                            c[v] -= dv;
                            index[slot(c[0], c[1], c[2])]
                        });
                        if around.contains(&u32::MAX) {
                            continue;
                        }
                        quads.push(around);
                    }
                }
            }
        }
        (points, normals, quads)
    }
}

impl Creature {
    pub(crate) fn new(kind: Kind, seed: u32) -> Self {
        let mut rng = Rng(seed ^ 0x51ed_270b);
        let mut draft = match kind {
            Kind::Stalker => stalker(&mut rng),
            Kind::Mauler => mauler(&mut rng),
        };
        let size = match kind {
            Kind::Stalker => rng.range(0.94, 1.12),
            Kind::Mauler => rng.range(0.96, 1.14),
        };
        let girth = rng.range(0.93, 1.09);
        for part in &mut draft.parts {
            // Thicker or thinner in the trunk, not in the bone.
            if part.bone <= NECK {
                match &mut part.shape {
                    Shape::Ball { r, .. } => {
                        r[1] *= girth;
                        r[2] *= girth;
                    }
                    Shape::Cone { ra, rb, .. } => {
                        *ra *= girth;
                        *rb *= girth;
                    }
                }
            }
        }
        let [base, belly, mark] = draft.coats[rng.pick(draft.coats.len() as u32) as usize];
        // A pelt is duller than the paint it is described in.
        let pelt = |hex| {
            let c = rgb(hex);
            mix(c, [0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]; 3], 0.4)
        };
        let coat = Coat {
            base: pelt(base),
            belly: pelt(belly),
            mark: pelt(mark),
            pattern: rng.pick(4),
            grain: rng.range(0.35, 1.),
            seed: rng.range(0., 64.),
            nose: draft.snout[0],
        };
        let glow = rgb(draft.glows[rng.pick(draft.glows.len() as u32) as usize]);

        let cell = match kind {
            Kind::Stalker => 0.0165,
            Kind::Mauler => 0.0195,
        };
        let mut hide = Skinned::default();
        for jaw in [false, true] {
            let parts: Vec<Part> = draft
                .parts
                .iter()
                .filter(|p| p.jaw == jaw)
                .copied()
                .collect();
            let (points, normals, quads) = Field::new(&parts, cell).skin();
            let first = hide.vertices() as u32;
            for (&p, &n) in points.iter().zip(&normals) {
                let bones = bind(&parts, p);
                let gape = smooth(draft.rest[JAW][0] + 0.05, draft.rest[JAW][0] + 0.12, p[0]);
                // The inside of the mouth: the top of the jaw and the
                // underside of the snout above it.
                let mouth = if jaw {
                    smooth(0.2, 0.75, n[1]) * gape
                } else if bones[0].0 == HEAD {
                    let line = mix(draft.rest[JAW], draft.snout, 0.5)[1];
                    // Not the tip of the snout: that is its nose.
                    smooth(0.35, 0.85, -n[1])
                        * gape
                        * smooth(line + 0.04, line + 0.005, p[1])
                        * smooth(draft.snout[0] - 0.02, draft.snout[0] - 0.06, p[0])
                } else {
                    0.
                };
                let (mut out, mut trunk) = (0., 0.);
                for (bone, w) in bones {
                    let (far, body) = draft.region(bone, p);
                    out += far * w;
                    trunk += body * w;
                }
                hide.push(
                    mul(p, size),
                    n,
                    p.map(|v| v / REST_SPAN + 0.5),
                    [n[1], out, mouth, trunk],
                    bones,
                );
            }
            for quad in quads {
                let [a, b, c, e] = quad.map(|i| i as usize);
                let face = cross(sub(points[b], points[a]), sub(points[e], points[a]));
                let out = add(add(normals[a], normals[b]), add(normals[c], normals[e]));
                let q = if dot(face, out) < 0. {
                    [quad[0], quad[3], quad[2], quad[1]]
                } else {
                    quad
                };
                hide.indices
                    .extend([q[0], q[1], q[2], q[0], q[2], q[3]].map(|i| first + i));
            }
        }

        let mut hard = Skinned::default();
        for spike in &draft.spikes {
            horn(&mut hard, spike, size);
        }
        let mut eyes = Skinned::default();
        for side in [-1., 1.] {
            let (at, radius) = draft.eye;
            orb(
                &mut eyes,
                mul([at[0], at[1], at[2] * side], size),
                radius * size,
            );
        }

        let top = draft
            .parts
            .iter()
            .filter(|p| p.bone <= CHEST)
            .fold(0f32, |m, p| m.max(p.bounds().1[1]));
        Self {
            form: Form {
                rest: draft.rest.map(|p| mul(p, size)),
                toes: draft.toes.map(|p| mul(p, size)),
                size,
                height: top * size,
                cycle: draft.cycle * size,
                flank: draft.flank * size * girth,
                hang: draft.hang * size,
                side: if rng.pick(2) == 0 { -1. } else { 1. },
                wander: rng.range(0., TAU),
            },
            hide,
            hard,
            eyes,
            glow,
            coat,
        }
    }
}

/// The bones a point of skin follows: the nearer a bone's flesh, the more.
fn bind(parts: &[Part], p: V) -> [(usize, f32); 4] {
    const FALLOFF: f32 = 0.034;
    let mut near = [f32::MAX; BONES];
    for part in parts {
        near[part.bone] = near[part.bone].min(part.distance(p));
    }
    let mut best = [(0usize, 0f32); 4];
    for (bone, &d) in near.iter().enumerate() {
        if d == f32::MAX {
            continue;
        }
        let w = (-d.max(0.) / FALLOFF).exp();
        if let Some(slot) = best.iter().position(|b| w > b.1) {
            best[slot..].rotate_right(1);
            best[slot] = (bone, w);
        }
    }
    let sum: f32 = best.iter().map(|b| b.1).sum();
    if sum <= 0. {
        return [(parts[0].bone, 1.), (0, 0.), (0, 0.), (0, 0.)];
    }
    best.map(|(b, w)| (b, w / sum))
}

fn horn(mesh: &mut Skinned, spike: &Spike, size: f32) {
    const SIDES: usize = 8;
    const RINGS: usize = 6;
    let axis = unit(sub(spike.tip, spike.base));
    let side = unit(cross(
        axis,
        if axis[1].abs() < 0.9 {
            [0., 1., 0.]
        } else {
            [1., 0., 0.]
        },
    ));
    let up = cross(axis, side);
    let middle = add(mix(spike.base, spike.tip, 0.5), spike.bend);
    let first = mesh.vertices() as u32;
    let bones = [(spike.bone, 1.), (0, 0.), (0, 0.), (0, 0.)];
    for ring in 0..RINGS {
        let t = ring as f32 / RINGS as f32;
        let centre = mix(mix(spike.base, middle, t), mix(middle, spike.tip, t), t);
        let radius = spike.radius * (1. - t).powf(0.75);
        // Growth rings darken the root.
        let shade = 0.62 + 0.38 * t + 0.07 * ((ring % 2) as f32);
        for s in 0..SIDES {
            let (sin, cos) = (s as f32 / SIDES as f32 * TAU).sin_cos();
            let out = add(mul(side, cos), mul(up, sin));
            mesh.push(
                mul(add(centre, mul(out, radius)), size),
                unit(add(out, mul(axis, 0.25))),
                mul(spike.color, shade),
                [0.; 4],
                bones,
            );
        }
    }
    let tip = mesh.push(mul(spike.tip, size), axis, spike.color, [0.; 4], bones);
    for ring in 0..RINGS {
        for s in 0..SIDES {
            let a = first + (ring * SIDES + s) as u32;
            let b = first + (ring * SIDES + (s + 1) % SIDES) as u32;
            if ring + 1 == RINGS {
                mesh.indices.extend([a, b, tip]);
            } else {
                let (c, e) = (a + SIDES as u32, b + SIDES as u32);
                mesh.indices.extend([a, b, e, a, e, c]);
            }
        }
    }
}

fn orb(mesh: &mut Skinned, centre: V, radius: f32) {
    const SIDES: usize = 10;
    const RINGS: usize = 6;
    let first = mesh.vertices() as u32;
    let bones = [(HEAD, 1.), (0, 0.), (0, 0.), (0, 0.)];
    for ring in 0..=RINGS {
        let (sin, cos) = (ring as f32 / RINGS as f32 * PI).sin_cos();
        for s in 0..SIDES {
            let (z, x) = (s as f32 / SIDES as f32 * TAU).sin_cos();
            let n = [x * sin, cos, z * sin];
            mesh.push(add(centre, mul(n, radius)), n, [1.; 3], [0.; 4], bones);
        }
    }
    for ring in 0..RINGS {
        for s in 0..SIDES {
            let a = first + (ring * SIDES + s) as u32;
            let b = first + (ring * SIDES + (s + 1) % SIDES) as u32;
            let (c, e) = (a + SIDES as u32, b + SIDES as u32);
            mesh.indices.extend([a, e, b, a, c, e]);
        }
    }
}

impl Form {
    /// Where a foot is in its step: forward of its rest place (in strides),
    /// how high it is lifted and how far its paw curls, each 0 to 1.
    fn step(phase: f32) -> (f32, f32, f32) {
        if phase < STANCE {
            let t = phase / STANCE;
            (0.5 - t, 0., 0.42 * smooth(0.62, 1., t))
        } else {
            let t = (phase - STANCE) / (1. - STANCE);
            let lift = (t * PI).sin();
            (
                t * t * (3. - 2. * t) - 0.5,
                lift,
                0.42 * (1. - t) + 0.5 * lift,
            )
        }
    }

    /// Every bone's place and turn for what the creature is doing.
    pub(crate) fn pose(&self, d: &Drive) -> Bones {
        let k = self.size;
        let rest = &self.rest;
        let dead = smooth(0., 1., d.dead);
        let alive = 1. - dead;
        let go = smooth(0.02, 0.3, d.moving) * alive;
        let crouch = smooth(0., 1., d.charge) * alive;
        let swing = if d.swing >= 0. { d.swing.min(1.) } else { -1. };
        let thrust = if swing >= 0. {
            smooth(0., 0.28, swing) * (1. - smooth(0.42, 1., swing)) * alive
        } else {
            0.
        };
        let flinch = d.flash.clamp(0., 1.) * alive;
        let beat = d.phase * TAU;
        let bob = go * 0.02 * k * (2. * beat).cos();
        let breath = 0.006 * k * (d.clock * 2.1 + self.wander).sin() * (1. - go);
        let sway = go * 0.014 * k * beat.sin();

        let hips = add(
            rest[HIPS],
            [
                (-0.07 * crouch + 0.12 * thrust) * k,
                (-0.06 * crouch + 0.015 * thrust - 0.05 * dead) * k + bob,
                sway,
            ],
        );
        let chest = add(
            rest[CHEST],
            [
                (-0.11 * crouch + 0.3 * thrust - 0.045 * flinch) * k,
                (-0.17 * crouch - 0.03 * thrust - 0.05 * dead) * k + bob * 0.55 + breath,
                -sway,
            ],
        );
        let torso = arc(sub(rest[CHEST], rest[HIPS]), sub(chest, hips));
        let stretch = len(sub(chest, hips)) / len(sub(rest[CHEST], rest[HIPS]));
        let on = |base: V, from: usize, joint: V| add(base, rotate(torso, sub(joint, rest[from])));

        let mut bones: Bones = [([0.; 3], [0., 0., 0., 1.]); BONES];
        bones[HIPS] = (hips, torso);
        bones[SPINE] = (
            add(
                add(
                    hips,
                    mul(rotate(torso, sub(rest[SPINE], rest[HIPS])), stretch),
                ),
                [0., 0.035 * crouch * k, 0.],
            ),
            torso,
        );
        bones[CHEST] = (chest, torso);

        // The head stays level while the body works under it.
        let neck = on(chest, CHEST, rest[NECK]);
        let reach = sub(rest[HEAD], rest[NECK]);
        let look = (1. - go) * (1. - crouch) * alive * 0.3 * (d.clock * 0.55 + self.wander).sin();
        let wish = add(
            add(neck, reach),
            [
                (0.03 * crouch + 0.1 * thrust - 0.04 * flinch) * k,
                (-0.11 * crouch + 0.05 * thrust + 0.035 * flinch - 0.3 * dead) * k - bob * 0.5,
                look * 0.12 * k,
            ],
        );
        let head = add(neck, mul(unit(sub(wish, neck)), len(reach)));
        bones[NECK] = (neck, arc(reach, sub(head, neck)));
        let rear = if swing >= 0. {
            smooth(0., 0.22, swing) * (1. - smooth(0.3, 0.46, swing))
        } else {
            0.
        };
        let snap = if swing >= 0. {
            smooth(0.4, 0.5, swing) * (1. - smooth(0.6, 1., swing))
        } else {
            0.
        };
        let pitch = -0.16 * crouch + 0.3 * rear - 0.2 * snap + 0.22 * flinch - 0.3 * dead
            + go * 0.03 * (2. * beat + 0.8).sin();
        let skull = then(turn([0., 1., 0.], -look), turn([0., 0., 1.], pitch));
        bones[HEAD] = (head, skull);
        let pant = 0.035 + 0.03 * (0.5 + 0.5 * (d.clock * 5.3 + self.wander).sin());
        let open = (pant + 0.34 * crouch + 0.72 * rear + 0.3 * dead + 0.2 * flinch).min(0.85);
        bones[JAW] = (
            add(head, rotate(skull, sub(rest[JAW], rest[HEAD]))),
            then(skull, turn([0., 0., 1.], -open)),
        );

        let mut at = on(hips, HIPS, rest[TAIL]);
        for i in 0..3 {
            let lag = i as f32 * 0.85;
            let swish = (0.1 + 0.16 * (1. - go)) * (d.clock * 1.9 - lag + self.wander).sin()
                + go * 0.2 * (beat - lag).sin();
            let lift = (0.06 + 0.3 * crouch + 0.16 * thrust - 0.25 * dead) * (i + 1) as f32 / 3.;
            let q = then(
                torso,
                then(turn([0., 1., 0.], swish * alive), turn([0., 0., 1.], -lift)),
            );
            bones[TAIL + i] = (at, q);
            let next = if i == 2 {
                rest[TAIL + 2]
            } else {
                rest[TAIL + i + 1]
            };
            at = add(at, rotate(q, sub(next, rest[TAIL + i])));
        }

        let stride = STANCE * self.cycle;
        for leg in 0..4 {
            let front = leg < 2;
            let bone = LEG + leg * 3;
            let (base, from) = if front { (chest, CHEST) } else { (hips, HIPS) };
            let root = on(base, from, rest[bone]);
            let (ahead, lift, curl) = Self::step((d.phase + OFFSET[leg]).fract());
            let mut toe = self.toes[leg];
            toe[0] += ahead * stride * go;
            toe[1] += lift * 0.13 * k * go;
            let mut roll = curl * go;
            if front {
                // The forefeet leave the ground with the lunge.
                let leap = (thrust * PI * 0.5).sin();
                toe[0] += 0.26 * k * thrust;
                toe[1] += 0.1 * k * leap * (1. - thrust * 0.6);
                roll += 0.5 * leap;
            }
            // A dead leg draws up.
            toe[1] += 0.1 * k * dead;
            toe[0] += if front { -0.08 } else { 0.08 } * k * dead;
            let foot = sub(rest[bone + 2], self.toes[leg]);
            let heel = about_z(foot, -roll);
            let (upper, lower) = (
                len(sub(rest[bone + 1], rest[bone])),
                len(sub(rest[bone + 2], rest[bone + 1])),
            );
            let wish = sub(add(toe, heel), root);
            let far = len(wish).clamp((upper - lower).abs() + 1e-3, (upper + lower) * 0.995);
            let aim = unit(wish);
            let ankle = add(root, mul(aim, far));
            let toe = sub(ankle, heel);
            let bend = sub(rest[bone + 1], rest[bone]);
            let pole = unit(sub(bend, mul(aim, dot(bend, aim))));
            let along = (upper * upper - lower * lower + far * far) / (2. * far);
            let off = (upper * upper - along * along).max(0.).sqrt();
            let knee = add(root, add(mul(aim, along), mul(pole, off)));
            bones[bone] = (root, arc(bend, sub(knee, root)));
            bones[bone + 1] = (
                knee,
                arc(sub(rest[bone + 2], rest[bone + 1]), sub(ankle, knee)),
            );
            bones[bone + 2] = (
                ankle,
                arc(sub(self.toes[leg], rest[bone + 2]), sub(toe, ankle)),
            );
        }

        if dead > 0. {
            // It goes over onto its flank and lies there.
            let angle = self.side * 1.46 * dead;
            let over = turn([1., 0., 0.], angle);
            let pivot = [0., 0., self.side * self.flank];
            let lying = self.hang * angle.cos().abs() + self.flank * angle.sin().abs();
            let drop = (self.flank * 0.92 - lying).min(0.) * dead;
            for (p, q) in &mut bones {
                *p = add(add(pivot, rotate(over, sub(*p, pivot))), [0., drop, 0.]);
                *q = then(over, *q);
            }
        }
        bones
    }

    /// Where a toe is, from its leg's posed bones.
    #[cfg(test)]
    fn toe(&self, bones: &Bones, leg: usize) -> V {
        let bone = LEG + leg * 3 + 2;
        let (at, q) = bones[bone];
        add(at, rotate(q, sub(self.toes[leg], self.rest[bone])))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    const KINDS: [Kind; 2] = [Kind::Stalker, Kind::Mauler];

    #[test]
    fn the_skin_is_closed_bound_and_stands_on_the_ground() {
        for kind in KINDS {
            for seed in [1, 2, 99] {
                let c = Creature::new(kind, seed);
                for mesh in [&c.hide, &c.hard, &c.eyes] {
                    let n = mesh.vertices();
                    assert!(n > 0 && mesh.indices.len() % 3 == 0);
                    assert_eq!(mesh.normals.len(), n * 3);
                    assert_eq!(mesh.colors.len(), n * 3);
                    assert_eq!(mesh.uvs.len(), n * 2);
                    assert_eq!(mesh.marks.len(), n * 2);
                    assert!(mesh.colors.iter().all(|c| (0. ..=1.).contains(c)));
                    assert_eq!(mesh.joints.len(), n * 4);
                    assert!(mesh.indices.iter().all(|&i| (i as usize) < n));
                    assert!(mesh.positions.iter().all(|v| v.is_finite()));
                    assert!(mesh.joints.iter().all(|&j| (j as usize) < BONES));
                    for w in mesh.weights.as_chunks::<4>().0 {
                        assert!((w.iter().sum::<f32>() - 1.).abs() < 1e-4, "{w:?}");
                    }
                    for n in mesh.normals.as_chunks::<3>().0 {
                        assert!((len(*n) - 1.).abs() < 1e-3);
                    }
                }
                // Every edge of the hide is shared by exactly two faces.
                let mut edges = HashMap::new();
                for t in c.hide.indices.as_chunks::<3>().0 {
                    for i in 0..3 {
                        let (a, b) = (t[i], t[(i + 1) % 3]);
                        *edges.entry((a.min(b), a.max(b))).or_insert(0) += 1;
                    }
                }
                let open = edges.values().filter(|&&n| n != 2).count();
                assert!(
                    open * 200 < edges.len(),
                    "{kind:?} {seed}: {open} of {} edges are not shared by two faces",
                    edges.len()
                );
                let low = c
                    .hide
                    .positions
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .fold(f32::MAX, |m, p| m.min(p[1]));
                assert!(low.abs() < 0.02, "{kind:?} {seed}: lowest skin at {low}");
                // The fur draws the hide again in every shell.
                assert!(c.hide.vertices() < 26_000, "{}", c.hide.vertices());
                assert!((0.8..1.5).contains(&c.form.height), "{}", c.form.height);
            }
        }
    }

    #[test]
    fn seeds_and_kinds_differ() {
        let a = Creature::new(Kind::Stalker, 1);
        let b = Creature::new(Kind::Stalker, 2);
        let m = Creature::new(Kind::Mauler, 1);
        assert_ne!(a.coat.seed, b.coat.seed);
        assert_ne!(a.form.height, b.form.height);
        assert!(m.form.flank > a.form.flank * 1.5, "a mauler is far broader");
        let again = Creature::new(Kind::Stalker, 1);
        assert_eq!(a.hide.positions, again.hide.positions);
        assert_eq!(a.hide.colors, again.hide.colors);
    }

    #[test]
    fn the_rest_pose_is_the_rest_skeleton() {
        for kind in KINDS {
            let c = Creature::new(kind, 7);
            // Standing mid-stance with nothing going on.
            let bones = c.form.pose(&Drive {
                swing: -1.,
                clock: -c.form.wander / 2.1,
                ..Drive::default()
            });
            for (i, (p, _)) in bones.iter().enumerate() {
                let off = len(sub(*p, c.form.rest[i]));
                // Only its tail and its breath are never still.
                let slack = if (TAIL..LEG).contains(&i) { 0.12 } else { 0.03 };
                assert!(off < slack, "{kind:?} bone {i} is {off} m from rest");
            }
        }
    }

    #[test]
    fn a_planted_foot_does_not_slide() {
        for kind in KINDS {
            let c = Creature::new(kind, 3);
            for leg in 0..4 {
                let start = (1. - OFFSET[leg]).fract();
                let mut seen: Option<f32> = None;
                // Through the part of the stance its leg can reach.
                for step in 2..38 {
                    let within = step as f32 / 40. * STANCE * 0.8;
                    let phase = (start + within).fract();
                    let bones = c.form.pose(&Drive {
                        phase,
                        moving: 1.,
                        swing: -1.,
                        ..Drive::default()
                    });
                    let toe = c.form.toe(&bones, leg);
                    assert!(
                        toe[1].abs() < 0.012,
                        "{kind:?} leg {leg}: toe at {}",
                        toe[1]
                    );
                    let world = toe[0] + within * c.form.cycle;
                    let first = *seen.get_or_insert(world);
                    assert!(
                        (world - first).abs() < 0.012,
                        "{kind:?} leg {leg} slid {} m",
                        world - first
                    );
                }
            }
        }
    }

    #[test]
    fn every_pose_is_finite_and_keeps_its_bones_their_length() {
        for kind in KINDS {
            let c = Creature::new(kind, 11);
            let rest = &c.form.rest;
            for i in 0..400 {
                let t = i as f32 / 400.;
                let d = Drive {
                    phase: (t * 7.).fract(),
                    moving: (t * 3.).fract(),
                    clock: t * 20.,
                    charge: ((t * 5.).fract() * 1.4).min(1.),
                    swing: if i % 3 == 0 { (t * 11.).fract() } else { -1. },
                    dead: if i > 300 { (t - 0.75) * 4. } else { 0. },
                    flash: (t * 13.).fract(),
                };
                let bones = c.form.pose(&d);
                for (p, q) in bones {
                    assert!(p.iter().chain(&q).all(|v| v.is_finite()), "{d:?}");
                    let norm = q.iter().map(|v| v * v).sum::<f32>();
                    assert!((norm - 1.).abs() < 1e-3, "{d:?}");
                }
                for leg in 0..4 {
                    let b = LEG + leg * 3;
                    for (a, z) in [(b, b + 1), (b + 1, b + 2)] {
                        let (now, was) =
                            (len(sub(bones[z].0, bones[a].0)), len(sub(rest[z], rest[a])));
                        assert!(
                            (now - was).abs() < 2e-3,
                            "{kind:?} leg {leg}: {now} for {was}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn it_crouches_to_wind_up_lunges_to_strike_and_lies_down_dead() {
        for kind in KINDS {
            let c = Creature::new(kind, 5);
            let pose = |d: Drive| c.form.pose(&d);
            let still = pose(Drive {
                swing: -1.,
                ..Drive::default()
            });
            let wound = pose(Drive {
                charge: 1.,
                swing: -1.,
                ..Drive::default()
            });
            assert!(wound[CHEST].0[1] < still[CHEST].0[1] - 0.1, "{kind:?}");
            let strike = pose(Drive {
                swing: 0.35,
                ..Drive::default()
            });
            assert!(strike[HEAD].0[0] > still[HEAD].0[0] + 0.25, "{kind:?}");
            let fallen = pose(Drive {
                dead: 1.,
                swing: -1.,
                ..Drive::default()
            });
            let top = fallen.iter().fold(f32::MIN, |m, b| m.max(b.0[1]));
            assert!(top < still[CHEST].0[1] * 0.75, "{kind:?}: {top}");
            let low = fallen.iter().fold(f32::MAX, |m, b| m.min(b.0[1]));
            assert!(low > -0.12, "{kind:?}: a bone lies {low} under the ground");
        }
    }

    /// `CREATURE_PREVIEW=<dir> cargo test creature::tests::preview` writes
    /// each kind from the side, the front and above, to look at a shape
    /// without a browser.
    #[test]
    fn preview() {
        let Ok(dir) = std::env::var("CREATURE_PREVIEW") else {
            return;
        };
        for kind in KINDS {
            for seed in [1u32, 2, 3] {
                let c = Creature::new(kind, seed);
                let poses = [
                    Drive {
                        swing: -1.,
                        ..Drive::default()
                    },
                    Drive {
                        phase: 0.2,
                        moving: 1.,
                        swing: -1.,
                        ..Drive::default()
                    },
                    Drive {
                        charge: 1.,
                        swing: -1.,
                        ..Drive::default()
                    },
                    Drive {
                        swing: 0.3,
                        ..Drive::default()
                    },
                    Drive {
                        dead: 1.,
                        swing: -1.,
                        ..Drive::default()
                    },
                ];
                for (n, drive) in poses.iter().enumerate() {
                    if seed != 1 && n != 0 {
                        continue;
                    }
                    let bones = c.form.pose(drive);
                    let image = shots(&c, &bones);
                    image
                        .save(format!("{dir}/{kind:?}-{seed}-{n}.png"))
                        .unwrap();
                }
            }
        }
    }

    fn skinned(c: &Creature, mesh: &Skinned, bones: &Bones, i: usize) -> (V, V) {
        let p: V = mesh.positions[i * 3..i * 3 + 3].try_into().unwrap();
        let n: V = mesh.normals[i * 3..i * 3 + 3].try_into().unwrap();
        let (mut at, mut normal) = ([0.; 3], [0.; 3]);
        for s in 0..4 {
            let (bone, w) = (mesh.joints[i * 4 + s] as usize, mesh.weights[i * 4 + s]);
            let (origin, q) = bones[bone];
            at = add(
                at,
                mul(add(origin, rotate(q, sub(p, c.form.rest[bone]))), w),
            );
            normal = add(normal, mul(rotate(q, n), w));
        }
        (at, unit(normal))
    }

    /// Three lit views side by side: side, three-quarter, top.
    fn shots(c: &Creature, bones: &Bones) -> image::RgbImage {
        const W: usize = 760;
        const H: usize = 520;
        const PX: f32 = 300.;
        let mut image =
            image::RgbImage::from_pixel((W * 3) as u32, H as u32, image::Rgb([92, 104, 96]));
        let views: [(V, V, V); 3] = [
            ([1., 0., 0.], [0., 1., 0.], [0., 0., 1.]),
            (
                unit([0.75, 0., -0.66]),
                [0., 1., 0.],
                unit([0.66, 0.25, 0.75]),
            ),
            ([1., 0., 0.], [0., 0., -1.], [0., 1., 0.]),
        ];
        let light = unit([0.35, 0.8, 0.5]);
        for (v, (right, up, toward)) in views.into_iter().enumerate() {
            let mut depth = vec![f32::MIN; W * H];
            for (mesh, glow) in [(&c.hide, None), (&c.hard, None), (&c.eyes, Some(c.glow))] {
                let points: Vec<_> = (0..mesh.vertices())
                    .map(|i| skinned(c, mesh, bones, i))
                    .collect();
                for t in mesh.indices.as_chunks::<3>().0 {
                    let corner = t.map(|i| {
                        let (p, n) = points[i as usize];
                        let q = sub(p, [0., 0.55, 0.]);
                        (
                            [
                                W as f32 * 0.5 + dot(q, right) * PX,
                                H as f32 * 0.5 - dot(q, up) * PX,
                                dot(q, toward),
                            ],
                            n,
                            i as usize,
                        )
                    });
                    let [a, b, e] = corner.map(|c| c.0);
                    let area = (b[0] - a[0]) * (e[1] - a[1]) - (e[0] - a[0]) * (b[1] - a[1]);
                    if area.abs() < 1e-6 {
                        continue;
                    }
                    let lo = [0, 1].map(|i| a[i].min(b[i]).min(e[i]).floor().max(0.) as usize);
                    let hi = [
                        (a[0].max(b[0]).max(e[0]).ceil() as usize).min(W - 1),
                        (a[1].max(b[1]).max(e[1]).ceil() as usize).min(H - 1),
                    ];
                    for y in lo[1]..=hi[1] {
                        for x in lo[0]..=hi[0] {
                            let p = [x as f32 + 0.5, y as f32 + 0.5];
                            let w0 = ((b[0] - p[0]) * (e[1] - p[1])
                                - (e[0] - p[0]) * (b[1] - p[1]))
                                / area;
                            let w1 = ((e[0] - p[0]) * (a[1] - p[1])
                                - (a[0] - p[0]) * (e[1] - p[1]))
                                / area;
                            let w2 = 1. - w0 - w1;
                            if w0 < 0. || w1 < 0. || w2 < 0. {
                                continue;
                            }
                            let z = w0 * a[2] + w1 * b[2] + w2 * e[2];
                            if z <= depth[y * W + x] {
                                continue;
                            }
                            depth[y * W + x] = z;
                            let ws = [w0, w1, w2];
                            let mut n = [0.; 3];
                            let mut color = [0.; 3];
                            for (c3, w) in corner.iter().zip(ws) {
                                n = add(n, mul(c3.1, w));
                                let i = c3.2;
                                let rgb: V = if std::ptr::eq(mesh, &c.hide) {
                                    let clay =
                                        mix(c.coat.base, c.coat.mark, mesh.uvs[i * 2 + 1] * 0.8);
                                    mix(clay, [0.4, 0.1, 0.1], mesh.marks[i * 2])
                                } else {
                                    mesh.colors[i * 3..i * 3 + 3].try_into().unwrap()
                                };
                                color = add(color, mul(rgb, w));
                            }
                            let n = unit(n);
                            let lit = match glow {
                                Some(g) => g,
                                None => {
                                    let diffuse = dot(n, light).max(0.) * 0.85 + 0.25 + 0.12 * n[1];
                                    let rim = (1. - dot(n, toward).abs()).powi(3) * 0.18;
                                    add(mul(color, diffuse), [rim; 3])
                                }
                            };
                            let px = lit.map(|v| (v.clamp(0., 1.).powf(1. / 2.2) * 255.) as u8);
                            image.put_pixel((v * W + x) as u32, y as u32, image::Rgb(px));
                        }
                    }
                }
            }
        }
        image
    }
}
