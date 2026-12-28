//! The guardians: statues of an old temple that walk. Each is a list of stones
//! and of the fittings on them, in metres, with its feet at 0 and its face
//! along +x. A stone turns in the socket of the next one, around the joints of
//! `gait.wgsl`, and goes its own way when its guardian falls apart.
use crate::actors::Segment;
use crate::architecture::stones::Skin;
use crate::carve::Solid;
use glam::{vec3, Quat, Vec3};
use std::f32::consts::{FRAC_PI_2, PI};

/// What a part is of, for guardian.wgsl. That knows the tier, and so the stone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Of {
    /// The stone of its body, and another one.
    Stone,
    Other,
    Bronze,
    /// Cells of enamel between ridges of gold: in rows around a neck, across a
    /// band, and as the petals of a sun.
    Collar,
    Band,
    Sun,
    Eye,
}

/// What is cut into a stone, for guardian.wgsl too.
#[derive(Clone, Copy)]
#[repr(u8)]
enum Lines {
    None,
    /// A border along its lower and its upper end.
    Border,
    /// Ribs from its top down, as of a wig.
    Ribs,
    /// Columns of signs.
    Signs,
    /// Furrows from the front to the back.
    Furrows,
    /// Rows of scales over one another, on a plate and around a limb.
    Scales,
    Feathers,
}

struct Part {
    limb: Segment,
    lump: usize,
    of: Of,
    lines: Lines,
    /// How much finer than the rest it is.
    fine: f32,
    /// Whether it turns around an ankle too.
    foot: bool,
    solid: Solid,
}

/// What gait.wgsl knows the feet by, next to the number of their limb.
const FOOT: f32 = 0.25;

pub(crate) struct Statue {
    /// `uv` has the limb, less than 0, and what it is of (`Of`, and 8 times its
    /// `Lines`) with 0.45 of how far it looks up. `uv1` and `uv2` have
    /// the place on its part, from the middle of that (m), and the number of its
    /// stone. The colors are how much of the sky gets there, how much of an edge
    /// it is (1) or of a recess (-1), its height, and how far it is to the lower or
    /// the upper end of its part (m).
    pub skin: Skin,
    /// The two ends of each stone, without the small things that are fitted to it.
    pub lumps: Vec<[Vec3; 2]>,
}

/// Between two stones (m).
const GAP: f32 = 0.012;

struct Figure {
    parts: Vec<Part>,
    lumps: usize,
    /// How far its corners lie apart (m).
    cell: f32,
}

impl Figure {
    fn new(cell: f32) -> Self {
        Self {
            parts: Vec::new(),
            lumps: 0,
            cell,
        }
    }

    /// Whether one sees between its stones.
    fn close(&self) -> bool {
        self.cell < 0.057
    }

    /// The end of a limb that a ball turns in. From afar the ball just sticks in
    /// it.
    fn cup(&self, limb: Solid, at: Vec3, ball: f32, round: f32) -> Solid {
        let limb = limb.cut(at - 0.25 * ball * Vec3::Y, Vec3::Y, 0.6 * round);
        if self.close() {
            limb.less(Solid::ball(at, ball + GAP), 0.4 * round)
        } else {
            limb
        }
    }

    fn stone(&mut self, limb: Segment, solid: Solid) {
        self.lumps += 1;
        self.add(limb, Of::Stone, 1., solid);
    }

    fn add(&mut self, limb: Segment, of: Of, fine: f32, solid: Solid) {
        let lump = self.lumps - 1;
        self.parts.push(Part {
            limb,
            lump,
            of,
            lines: Lines::None,
            fine,
            foot: false,
            solid,
        });
    }

    /// More about the part before.
    fn last(&mut self) -> &mut Part {
        let last = self.parts.last_mut();
        last.expect("a part")
    }

    /// Something on the first stone of a limb.
    fn mount(&mut self, limb: Segment, of: Of, fine: f32, solid: Solid) {
        self.add(limb, of, fine, solid);
        let first = self.parts.iter().find(|p| p.limb as u8 == limb as u8);
        let lump = first.map_or(0, |p| p.lump);
        self.last().lump = lump;
    }

    /// Something on the stone before it.
    fn fit(&mut self, of: Of, fine: f32, solid: Solid) {
        let limb = self.parts[self.parts.len() - 1].limb;
        self.add(limb, of, fine, solid);
    }

    /// How far the closest stone is, up to `reach`.
    fn far(&self, p: Vec3, reach: f32) -> f32 {
        let near = |part: &&Part| {
            let [lo, hi] = part.solid.ends;
            p.cmpge(lo - reach).all() && p.cmple(hi + reach).all()
        };
        let far = self.parts.iter().filter(near).map(|part| part.solid.far(p));
        far.fold(reach, f32::min)
    }

    /// From afar nobody misses what is small, but its eyes.
    fn shows(&self, part: &Part) -> bool {
        let [lo, hi] = part.solid.ends;
        part.of == Of::Eye || (hi - lo).max_element() > 1.6 * self.cell
    }

    /// Whether another part of the same stone hides this place.
    fn buried(&self, part: usize, p: Vec3) -> bool {
        self.parts.iter().enumerate().any(|(i, other)| {
            let [lo, hi] = other.solid.ends;
            i != part
                && self.shows(other)
                && other.lump == self.parts[part].lump
                && p.cmpge(lo).all()
                && p.cmple(hi).all()
                && other.solid.far(p) < -0.006
        })
    }

    fn carved(&self) -> Statue {
        let cell = self.cell;
        let mut out = Statue {
            lumps: Vec::new(),
            skin: Skin::default(),
        };
        for (number, part) in self.parts.iter().enumerate() {
            let room = |[lo, hi]: [Vec3; 2]| (hi - lo).element_product();
            let ends = part.solid.ends;
            match out.lumps.get_mut(part.lump) {
                None => out.lumps.push(ends),
                Some(all) if room(ends) > 0.4 * room(*all) => {
                    *all = [all[0].min(ends[0]), all[1].max(ends[1])];
                }
                _ => {}
            }
            if !self.shows(part) {
                continue;
            }
            let cell = cell * part.fine;
            let (corners, faces) = part.solid.skin(cell);
            let hidden: Vec<_> = corners.iter().map(|&p| self.buried(number, p)).collect();
            let step = 0.35 * cell.max(0.012);
            let ways: Vec<_> = corners.iter().map(|&p| part.solid.out(p, step)).collect();
            // A corner on an edge of stone has a way out for each side of that.
            let sharp = self.close() && matches!(part.of, Of::Stone | Of::Other);
            let mut sides = vec![Vec::new(); corners.len()];
            for face in faces.iter().map(|f| f.map(|i| i as usize)) {
                if face.iter().all(|&i| hidden[i]) {
                    continue;
                }
                let [a, b, c] = face.map(|i| corners[i]);
                let flat = (b - a).cross(c - a).normalize_or_zero();
                for i in face {
                    let (p, mut n) = (corners[i], ways[i]);
                    let turn = ((0.985 - n.dot(flat)) / 0.05).min(1.);
                    if sharp && turn > 0. {
                        let side = part.solid.out(p.lerp((a + b + c) / 3., 0.6), 0.2 * step);
                        n = n.lerp(side, turn).normalize_or(n);
                    }
                    let known = sides[i].iter().find(|(_, way)| n.dot(*way) > 0.97);
                    let at = known.map(|(at, _)| *at).unwrap_or_else(|| {
                        let at = (out.skin.positions.len() / 3) as u32;
                        self.corner(&mut out.skin, part, p, n);
                        sides[i].push((at, n));
                        at
                    });
                    out.skin.indices.push(at);
                }
            }
        }
        out
    }

    /// One that looks along `n`.
    fn corner(&self, out: &mut Skin, part: &Part, p: Vec3, n: Vec3) {
        out.positions.extend(p.to_array());
        out.normals.extend(n.to_array());
        let limb = -(part.limb as u8 as f32) - if part.foot { FOOT } else { 0. };
        let kind = part.of as u8 + 8 * part.lines as u8;
        // How far it looks up goes along with what it is of.
        out.uv.extend([limb, f32::from(kind) + 0.45 * n.y]);
        let q = p - 0.5 * (part.solid.ends[0] + part.solid.ends[1]);
        out.uv1.extend([q.x, q.y]);
        out.uv2.extend([q.z, part.lump as f32]);
        let open = [0.03, 0.08, 0.18].map(|d| (self.far(p + d * n, d) / d).clamp(0., 1.));
        let side = n.any_orthonormal_vector();
        let over = n.cross(side);
        let r = 0.022;
        let around = [side, over, -side, -over].map(|a| part.solid.far(p + r * a));
        let edge = around.iter().sum::<f32>() / (4. * r);
        out.colors.extend([
            0.40 * open[0] + 0.32 * open[1] + 0.28 * open[2],
            (2.8 * edge).clamp(-1., 1.),
            p.y,
            (p.y - part.solid.ends[0].y).min(part.solid.ends[1].y - p.y),
        ]);
    }
}

/// The measures of one that walks upright.
struct Build {
    /// What gait.wgsl calls its radius and its height, and how far apart its
    /// legs and its arms are, in radii.
    size: [f32; 2],
    apart: [f32; 2],
    /// How thick it is at its joints: hip, knee, shoulder and elbow.
    joints: [f32; 4],
    calf: f32,
    wrist: f32,
    /// How high its ankles are, in heights.
    ankle: f32,
    /// Half of a foot and of a fist.
    foot: Vec3,
    fist: Vec3,
    /// Whether it has shields on its knees, and feathers on its arms.
    guards: bool,
    feathers: bool,
}

impl Build {
    fn at(&self, x: f32, y: f32, z: f32) -> Vec3 {
        let [radius, height] = self.size;
        vec3(x * radius, y * height, z * radius)
    }
    fn hip(&self) -> Vec3 {
        self.at(-0.032, 0.44, 0.85 * self.apart[0])
    }
    fn knee(&self) -> Vec3 {
        self.at(-0.03, 0.30, self.apart[0])
    }
    fn ankle(&self) -> Vec3 {
        self.at(-0.03, self.ankle, self.apart[0])
    }
    fn shoulder(&self) -> Vec3 {
        self.at(0.035, 0.68, 0.87 * self.apart[1])
    }
    fn elbow(&self) -> Vec3 {
        self.at(0.105, 0.51, self.apart[1])
    }

    /// A body without the room that the balls of its limbs need.
    fn socketed(&self, f: &Figure, body: Solid) -> Solid {
        if !f.close() {
            return body;
        }
        let [hip, _, shoulder, _] = self.joints;
        let hips = Solid::ball(self.hip(), hip + GAP).paired();
        let arms = Solid::ball(self.shoulder(), shoulder + GAP).paired();
        body.less(hips, 0.02).less(arms, 0.02)
    }

    fn limbs(&self, f: &mut Figure, cuffs: Of) {
        use Segment::*;
        let [hip, knee, shoulder, elbow] = self.joints;
        for (side, [thigh, boot, arm, hand]) in [
            (-1., [LeftThigh, LeftBoot, LeftArm, LeftHand]),
            (1., [RightThigh, RightBoot, RightArm, RightHand]),
        ] {
            let on = |p: Vec3| p * vec3(1., 1., side);
            let seed = (self.size[1] * 100.) as u32 + thigh as u32 * 8;
            let [at_hip, at_knee, ankle] = [self.hip(), self.knee(), self.ankle()].map(on);
            let [at_shoulder, at_elbow] = [self.shoulder(), self.elbow()].map(on);

            // A foot with its toes, and the shin that stands on it.
            let foot = self.foot;
            let sole = on(self.at(0.14, 0., self.apart[0]));
            let instep = 2. * foot.y;
            let toe = move |p: Vec3| {
                let along = (p.x - sole.x) / foot.x;
                let slope = 0.62 * instep * (along + 0.35).clamp(0., 1.3) * (p.y / instep);
                let gap = ((p.z - sole.z) / foot.z * 2. * PI).cos().abs();
                slope
                    + 0.13 * foot.z * (1. - 1.3 * gap).max(0.) * ((along - 0.45) * 5.).clamp(0., 1.)
            };
            let half = [foot.x, foot.z];
            let shape = Solid::drum(
                sole,
                half,
                sole + instep * Vec3::Y,
                half,
                3.4,
                0.35 * instep,
            );
            let shape = f.cup(shape.worked(toe), ankle, 0.92 * self.calf, 0.02);
            f.stone(boot, shape.weathered(0.005).broken(seed, 2, 0.12 * foot.z));
            f.last().fine = 0.75;
            f.last().foot = true;
            let shin = Solid::limb(ankle, 0.92 * self.calf, at_knee, 1.34 * knee).and(
                Solid::egg(
                    0.4 * ankle + 0.6 * at_knee - vec3(0.25 * self.calf, 0., 0.),
                    self.calf * vec3(1.05, 1.9, 1.),
                ),
                0.04,
            );
            let shin = f.cup(shin, at_knee, knee, 0.03);
            f.stone(boot, shin.weathered(0.004).broken(seed + 1, 3, 0.18 * knee));
            f.last().lines = Lines::Border;
            if self.guards {
                let at = at_knee + vec3(1.18 * knee, -0.62 * knee, 0.);
                f.fit(
                    Of::Bronze,
                    0.8,
                    Solid::egg(at, knee * vec3(0.42, 0.74, 0.62)),
                );
            }

            let upper =
                Solid::limb(at_knee, knee, at_hip, hip).hewn(seed + 6, 0.8 * hip, 0.08 * hip);
            f.stone(
                thigh,
                upper.weathered(0.004).broken(seed + 4, 2, 0.14 * knee),
            );

            f.stone(
                arm,
                Solid::limb(at_shoulder, shoulder, at_elbow, elbow)
                    .hewn(seed + 7, 0.8 * shoulder, 0.07 * shoulder)
                    .weathered(0.005)
                    .broken(seed + 5, 3, 0.14 * shoulder),
            );
            if self.feathers {
                f.last().lines = Lines::Feathers;
            }
            let cuff = at_shoulder.lerp(at_elbow, 0.62);
            let wide = shoulder + 0.62 * (elbow - shoulder);
            f.fit(cuffs, 0.6, ring(cuff, wide + 0.012, 0.16 * wide, 0.));

            let wrist = on(self.at(0.155, 0.355, self.apart[1]));
            let fore =
                Solid::limb(wrist, self.wrist, at_elbow, 1.36 * elbow).cut(wrist, -Vec3::Y, 0.02);
            let fore = f.cup(fore, at_elbow, elbow, 0.03);
            f.stone(
                hand,
                fore.weathered(0.004).broken(seed + 2, 2, 0.18 * elbow),
            );
            f.last().lines = Lines::Border;
            f.fit(
                cuffs,
                0.6,
                ring(
                    wrist + 0.35 * self.wrist * Vec3::Y,
                    self.wrist + 0.014,
                    0.34 * self.wrist,
                    0.,
                ),
            );
            let fist = self.fist;
            let palm = on(self.at(0.20, 0.355, self.apart[1])) - (fist.y + GAP) * Vec3::Y;
            let fingers = move |p: Vec3| {
                let gap = ((p.z - palm.z) / fist.z * 2. * PI).sin().abs();
                let front = ((p.x - palm.x) / fist.x * 3.).clamp(0., 1.);
                0.14 * fist.z * (1. - 1.3 * gap).max(0.) * front
            };
            let thumb = Solid::limb(
                palm + fist * vec3(0.1, 0.55, -0.85 * side),
                0.30 * fist.y,
                palm + fist * vec3(0.85, 0.15, -0.70 * side),
                0.24 * fist.y,
            );
            f.stone(
                hand,
                Solid::block(palm, fist, 0.36 * fist.y)
                    .worked(fingers)
                    .and(thumb, 0.1 * fist.y)
                    .weathered(0.005)
                    .broken(seed + 3, 2, 0.14 * fist.y),
            );
            f.last().fine = 0.55;
        }
    }
}

/// A band around something upright.
fn ring(at: Vec3, wide: f32, high: f32, deep: f32) -> Solid {
    let half = [wide + deep, wide];
    let up = 0.5 * high * Vec3::Y;
    Solid::drum(at - up, half, at + up, half, 2., 0.25 * high)
}

/// A belt on a body, between two heights.
fn belt(body: Solid, thick: f32, [low, high]: [f32; 2]) -> Solid {
    let mut belt = body.worked(move |_| -thick);
    belt.ends[0] -= vec3(thick, 0., thick);
    belt.ends[1] += vec3(thick, 0., thick);
    belt.cut(low * Vec3::Y, -Vec3::Y, 0.3 * thick)
        .cut(high * Vec3::Y, Vec3::Y, 0.3 * thick)
}

/// A round shield that looks forward.
fn disc(at: Vec3, radius: f32, thick: f32) -> Solid {
    let half = [radius; 2];
    Solid::drum(at, half, at + thick * Vec3::Y, half, 2., 0.4 * thick)
        .turned(at, Quat::from_rotation_z(-FRAC_PI_2))
}

/// A row of balls that taper into one another: a horn or a finger.
fn horn(path: &[(Vec3, f32)]) -> Solid {
    let mut parts = path
        .windows(2)
        .map(|w| Solid::limb(w[0].0, w[0].1, w[1].0, w[1].1));
    let first = parts.next().expect("two places");
    parts.fold(first, |horn, part| horn.and(part, 0.01))
}

/// An eye that scowls.
fn slanted(at: Vec3, radii: Vec3) -> Solid {
    Solid::egg(at, radii).turned(at, Quat::from_rotation_x(-0.30 * at.z.signum()))
}

/// Moss-grown, on four feet, under the wings of a beetle.
fn scarab(cell: f32) -> Figure {
    use Segment::*;
    let mut f = Figure::new(cell);
    let legs = [
        (-0.5, -1., RearLeftLeg, RearLeftPaw),
        (-0.5, 1., RearRightLeg, RearRightPaw),
        (0.52, -1., FrontLeftLeg, FrontLeftPaw),
        (0.52, 1., FrontRightLeg, FrontRightPaw),
    ];
    let hip = |x: f32, side: f32| vec3(0.395 * x, 0.306, 0.283 * side);
    for (x, side, leg, paw) in legs {
        let ankle = vec3(0.5 * x, 0.153, 0.345 * side);
        let knee = ankle + vec3(0.10 * x, 0.125, 0.045 * side);
        let upper = horn(&[(hip(x, side), 0.085), (knee, 0.070), (ankle, 0.056)]);
        f.stone(leg, upper.weathered(0.004));
        let sole = ankle.with_y(0.) + vec3(0.0225, 0., 0.);
        let foot = Solid::drum(
            sole,
            [0.105, 0.085],
            sole + 0.075 * Vec3::Y,
            [0.085, 0.07],
            3.,
            0.025,
        )
        .and(
            Solid::limb(sole + vec3(-0.02, 0.06, 0.), 0.070, ankle, 0.092),
            0.03,
        )
        .cut(Vec3::ZERO, -Vec3::Y, 0.005);
        let foot = f.cup(foot, ankle, 0.056, 0.02);
        f.stone(paw, foot.weathered(0.003).broken(60 + paw as u32, 2, 0.015));
    }
    let mut belly = Solid::egg(vec3(-0.04, 0.37, 0.), vec3(0.40, 0.15, 0.27));
    for (x, side, ..) in legs {
        belly = belly.less(Solid::ball(hip(x, side), 0.085 + GAP), 0.015);
    }
    f.stone(Torso, belly.hewn(70, 0.13, 0.010).weathered(0.006));

    // Its wings: a dome with a seam, and furrows that run along it.
    let furrow = |p: Vec3| {
        let turn = p.z.atan2(p.y - 0.30);
        let row = (turn * 9.).sin().abs();
        0.010 * (1. - 2.2 * row).max(0.) * ((p.y - 0.46) * 9.).clamp(0., 1.)
    };
    let dome = || Solid::egg(vec3(-0.10, 0.45, 0.), vec3(0.385, 0.425, 0.385));
    let wings = dome()
        .hewn(72, 0.17, 0.011)
        .worked(furrow)
        .cut(vec3(0., 0.435, 0.), -Vec3::Y, 0.03)
        .cut(vec3(0.10, 0.5, 0.), vec3(0.95, 0.31, 0.), 0.02);
    let wings = wings.bitten(vec![(vec3(-0.36, 0.42, 0.27), 0.10)]);
    f.stone(Torso, wings.weathered(0.004).broken(71, 6, 0.028));
    f.last().of = Of::Other;
    f.last().lines = Lines::Furrows;
    f.fit(Of::Bronze, 0.6, {
        let foot = vec3(-0.17, 0.845, 0.);
        Solid::drum(
            foot,
            [0.115, 0.085],
            foot + 0.032 * Vec3::Y,
            [0.10, 0.07],
            2.,
            0.01,
        )
    });
    f.fit(
        Of::Eye,
        0.5,
        Solid::egg(vec3(-0.17, 0.872, 0.), vec3(0.075, 0.022, 0.05)),
    );
    let neck = dome()
        .worked(|_| 0.012)
        .cut(vec3(0.115, 0.5, 0.), vec3(-0.95, -0.31, 0.), 0.02)
        .cut(vec3(0., 0.425, 0.), -Vec3::Y, 0.03);
    f.stone(
        Torso,
        neck.and(
            Solid::egg(vec3(0.21, 0.50, 0.), vec3(0.12, 0.15, 0.25)),
            0.05,
        )
        .weathered(0.004),
    );
    f.last().of = Of::Other;

    // The head is a spade with teeth.
    let mut head =
        Solid::egg(vec3(0.36, 0.545, 0.), vec3(0.15, 0.115, 0.185)).hewn(73, 0.10, 0.007);
    for (k, z) in [-0.13_f32, -0.068, 0., 0.068, 0.13].into_iter().enumerate() {
        let long = [0.455, 0.49, 0.505, 0.49, 0.455][k];
        head = head.and(
            Solid::limb(
                vec3(0.38, 0.50, z),
                0.036,
                vec3(long, 0.475, 1.25 * z),
                0.014,
            ),
            0.02,
        );
    }
    let brow = Solid::limb(
        vec3(0.440, 0.640, 0.035),
        0.022,
        vec3(0.425, 0.672, 0.150),
        0.030,
    )
    .paired();
    let sockets = slanted(vec3(0.470, 0.612, 0.112), vec3(0.055, 0.034, 0.056)).paired();
    f.stone(
        Torso,
        head.and(brow, 0.025).less(sockets, 0.008).weathered(0.003),
    );
    f.last().fine = 0.7;
    for side in [-1., 1.] {
        f.fit(
            Of::Eye,
            0.6,
            slanted(vec3(0.440, 0.612, 0.112 * side), vec3(0.036, 0.026, 0.044)),
        );
        f.fit(
            Of::Bronze,
            0.6,
            horn(&[
                (vec3(0.40, 0.45, 0.15 * side), 0.045),
                (vec3(0.485, 0.50, 0.175 * side), 0.032),
                (vec3(0.53, 0.60, 0.145 * side), 0.010),
            ]),
        );
    }
    f.fit(
        Of::Sun,
        0.8,
        disc(vec3(0.30, 0.70, 0.), 0.055, 0.03)
            .turned(vec3(0.30, 0.70, 0.), Quat::from_rotation_z(0.7)),
    );
    f
}

/// Short, broad and grey, with horns: tier 2.
fn brute(cell: f32) -> Figure {
    let b = Build {
        size: [0.70, 1.5],
        apart: [0.42, 0.76],
        joints: [0.150, 0.112, 0.190, 0.112],
        calf: 0.135,
        wrist: 0.135,
        ankle: 0.148,
        foot: vec3(0.235, 0.080, 0.150),
        fist: vec3(0.165, 0.130, 0.145),
        guards: true,
        feathers: false,
    };
    let mut f = Figure::new(cell);
    b.limbs(&mut f, Of::Bronze);
    // Half a mantle of stone lies on each shoulder.
    for (side, arm) in [(-1., Segment::LeftArm), (1., Segment::RightArm)] {
        let at = b.shoulder() * vec3(1., 1., side);
        let cap = Solid::egg(at + vec3(0., 0.005, 0.01 * side), vec3(0.240, 0.222, 0.232))
            .hewn(32 + arm as u32, 0.14, 0.014)
            .cut(at - 0.03 * Vec3::Y, -Vec3::Y, 0.03);
        // A piece of the rim of one has gone.
        let gone = (side < 0.).then_some((at + vec3(0.19, -0.02, -0.12), 0.095));
        let cap = cap.bitten(gone.into_iter().collect());
        f.mount(
            arm,
            Of::Other,
            1.,
            cap.weathered(0.006).broken(30 + arm as u32, 3, 0.012),
        );
    }
    let torso = Segment::Torso;
    let hips = || {
        let (foot, top) = (vec3(-0.02, 0.55, 0.), vec3(-0.02, 0.735, 0.));
        Solid::drum(foot, [0.17, 0.25], top, [0.20, 0.285], 2.8, 0.02)
    };
    f.stone(torso, b.socketed(&f, hips()).weathered(0.004));
    f.fit(Of::Bronze, 1., belt(hips(), 0.022, [0.680, 0.732]));
    f.fit(
        Of::Band,
        1.,
        Solid::block(vec3(0.185, 0.59, 0.), vec3(0.028, 0.125, 0.085), 0.018),
    );

    let chest = Solid::drum(
        vec3(-0.02, 0.735 + GAP, 0.),
        [0.205, 0.285],
        vec3(-0.03, 1.085, 0.),
        [0.235, 0.40],
        2.8,
        0.09,
    )
    .and(
        Solid::egg(vec3(0.115, 0.985, 0.155), vec3(0.135, 0.115, 0.175)).paired(),
        0.05,
    );
    f.stone(
        torso,
        b.socketed(&f, chest.hewn(23, 0.15, 0.015))
            .weathered(0.005)
            .broken(21, 5, 0.035),
    );
    // The pillar at the back of a statue.
    let pillar = Solid::block(vec3(-0.22, 0.95, 0.), vec3(0.09, 0.20, 0.115), 0.02);
    f.fit(Of::Stone, 1., pillar.weathered(0.003).broken(22, 3, 0.025));
    f.last().lines = Lines::Signs;
    f.fit(Of::Sun, 0.8, disc(vec3(0.205, 0.945, 0.), 0.128, 0.05));

    // A heavy head under a cap, with a broad nose and full lips.
    let skull = Solid::block(vec3(0.015, 1.225, 0.), vec3(0.205, 0.160, 0.200), 0.10)
        .hewn(24, 0.10, 0.007)
        .and(
            horn(&[
                (vec3(0.180, 1.292, -0.15), 0.034),
                (vec3(0.214, 1.250, 0.), 0.036),
                (vec3(0.180, 1.292, 0.15), 0.034),
            ]),
            0.025,
        )
        .less(
            slanted(vec3(0.225, 1.222, 0.092), vec3(0.055, 0.032, 0.066)).paired(),
            0.012,
        )
        .and(
            Solid::limb(vec3(0.205, 1.235, 0.), 0.022, vec3(0.232, 1.168, 0.), 0.034),
            0.015,
        )
        .and(
            Solid::egg(vec3(0.215, 1.160, 0.036), vec3(0.030, 0.024, 0.028)).paired(),
            0.012,
        )
        .and(
            Solid::egg(vec3(0.180, 1.176, 0.105), vec3(0.040, 0.030, 0.050)).paired(),
            0.03,
        )
        // Full lips that it presses together.
        .and(
            Solid::egg(vec3(0.196, 1.116, 0.), vec3(0.044, 0.036, 0.092)),
            0.012,
        )
        .less(
            Solid::egg(vec3(0.245, 1.118, 0.), vec3(0.030, 0.011, 0.110)),
            0.006,
        );
    f.stone(torso, skull.weathered(0.004));
    f.last().fine = 0.42;
    f.fit(
        Of::Other,
        0.8,
        Solid::block(vec3(-0.012, 1.300, 0.), vec3(0.222, 0.125, 0.222), 0.115)
            .cut(vec3(0., 1.292, 0.), -Vec3::Y, 0.015)
            .weathered(0.003),
    );
    f.last().lines = Lines::Ribs;
    f.fit(
        Of::Bronze,
        1.,
        Solid::drum(
            vec3(-0.012, 1.283, 0.),
            [0.228, 0.226],
            vec3(-0.012, 1.318, 0.),
            [0.228, 0.226],
            2.7,
            0.010,
        ),
    );
    for side in [-1., 1.] {
        f.fit(
            Of::Eye,
            0.4,
            slanted(vec3(0.198, 1.220, 0.092 * side), vec3(0.024, 0.017, 0.050)),
        );
        f.fit(
            Of::Bronze,
            0.7,
            horn(&[
                (vec3(0.02, 1.335, 0.175 * side), 0.052),
                (vec3(0.05, 1.385, 0.255 * side), 0.040),
                (vec3(0.095, 1.478, 0.285 * side), 0.013),
            ]),
        );
        f.fit(
            Of::Bronze,
            0.6,
            Solid::egg(vec3(0.03, 1.19, 0.205 * side), vec3(0.055, 0.055, 0.028)),
        );
    }
    f
}

/// Lean and dark, with the head of a jackal: tier 3.
fn sentinel(cell: f32) -> Figure {
    let b = Build {
        size: [0.8, 2.],
        apart: [0.30, 0.61],
        joints: [0.120, 0.092, 0.152, 0.092],
        calf: 0.108,
        wrist: 0.098,
        ankle: 0.094,
        foot: vec3(0.280, 0.070, 0.118),
        fist: vec3(0.125, 0.115, 0.108),
        guards: false,
        feathers: true,
    };
    let mut f = Figure::new(cell);
    b.limbs(&mut f, Of::Bronze);
    let torso = Segment::Torso;
    let flap = Solid::egg(vec3(-0.02, 0.69, 0.225), vec3(0.24, 0.235, 0.125)).paired();
    let pleats = |p: Vec3| {
        let row = (p.z.atan2(p.x + 0.02) * 17.).sin().abs();
        0.007 * (1. - 1.6 * row).max(0.) * ((0.99 - p.y) * 12.).clamp(0., 1.)
    };
    let kilt = Solid::drum(
        vec3(-0.02, 0.70, 0.),
        [0.205, 0.335],
        vec3(-0.02, 1.02, 0.),
        [0.135, 0.205],
        2.3,
        0.02,
    )
    .worked(pleats)
    .less(flap, 0.015);
    f.stone(torso, b.socketed(&f, kilt).weathered(0.003));
    f.last().of = Of::Other;
    f.last().lines = Lines::Ribs;
    f.fit(
        Of::Bronze,
        1.,
        Solid::drum(
            vec3(-0.02, 0.985, 0.),
            [0.150, 0.220],
            vec3(-0.02, 1.035, 0.),
            [0.146, 0.214],
            2.3,
            0.01,
        ),
    );
    f.fit(
        Of::Band,
        1.,
        Solid::block(vec3(0.165, 0.83, 0.), vec3(0.020, 0.165, 0.062), 0.012)
            .turned(vec3(0.165, 0.99, 0.), Quat::from_rotation_z(0.18)),
    );

    let chest = Solid::drum(
        vec3(-0.02, 1.035 + GAP, 0.),
        [0.130, 0.195],
        vec3(-0.03, 1.47, 0.),
        [0.155, 0.335],
        2.5,
        0.07,
    )
    .and(
        Solid::egg(vec3(0.075, 1.345, 0.125), vec3(0.090, 0.085, 0.140)).paired(),
        0.03,
    )
    .and(
        Solid::egg(vec3(0.085, 1.13, 0.045), vec3(0.040, 0.060, 0.050)).paired(),
        0.02,
    );
    f.stone(
        torso,
        b.socketed(&f, chest.hewn(42, 0.13, 0.011))
            .weathered(0.003)
            .broken(41, 4, 0.03),
    );
    f.fit(
        Of::Collar,
        0.8,
        Solid::drum(
            vec3(0.0, 1.385, 0.),
            [0.205, 0.285],
            vec3(0.0, 1.515, 0.),
            [0.105, 0.120],
            2.2,
            0.015,
        ),
    );
    f.fit(Of::Sun, 0.8, disc(vec3(0.145, 1.29, 0.), 0.080, 0.04));

    // The long muzzle, and ears that stand up.
    let skull = Solid::egg(vec3(0.05, 1.655, 0.), vec3(0.155, 0.118, 0.112))
        .and(
            Solid::limb(vec3(-0.01, 1.50, 0.), 0.082, vec3(0.03, 1.62, 0.), 0.085),
            0.04,
        )
        .and(
            Solid::limb(vec3(0.13, 1.632, 0.), 0.082, vec3(0.352, 1.600, 0.), 0.050),
            0.03,
        )
        // Its nose, its lip and its brows.
        .and(
            Solid::egg(vec3(0.388, 1.622, 0.), vec3(0.026, 0.022, 0.032)),
            0.008,
        )
        .less(
            Solid::egg(vec3(0.315, 1.578, 0.), vec3(0.15, 0.011, 0.10)),
            0.004,
        )
        .and(
            Solid::limb(
                vec3(0.205, 1.712, 0.035),
                0.016,
                vec3(0.125, 1.728, 0.095),
                0.020,
            )
            .paired(),
            0.015,
        )
        .less(
            Solid::egg(vec3(0.178, 1.690, 0.085), vec3(0.052, 0.024, 0.028)).paired(),
            0.01,
        );
    f.stone(torso, skull.weathered(0.003));
    f.last().fine = 0.6;
    let cloth = Solid::egg(vec3(-0.055, 1.66, 0.), vec3(0.150, 0.150, 0.155))
        .and(
            Solid::drum(
                vec3(-0.10, 1.36, 0.),
                [0.085, 0.20],
                vec3(-0.07, 1.66, 0.),
                [0.105, 0.155],
                2.3,
                0.03,
            ),
            0.05,
        )
        .and(
            Solid::limb(
                vec3(0.02, 1.64, 0.150),
                0.040,
                vec3(0.115, 1.40, 0.135),
                0.042,
            )
            .paired(),
            0.03,
        );
    f.fit(Of::Band, 1., cloth);
    for side in [-1., 1.] {
        f.fit(
            Of::Eye,
            0.4,
            Solid::egg(vec3(0.172, 1.689, 0.078 * side), vec3(0.042, 0.017, 0.020)),
        );
        let ear = horn(&[
            (vec3(-0.02, 1.745, 0.085 * side), 0.060),
            (vec3(-0.04, 1.85, 0.125 * side), 0.056),
            (vec3(-0.06, 1.985, 0.155 * side), 0.013),
        ]);
        let shell = Solid::egg(vec3(0.035, 1.85, 0.125 * side), vec3(0.062, 0.115, 0.036));
        // One has lost its tip.
        let gone = (side > 0.).then_some((vec3(-0.05, 2.0, 0.12), 0.07));
        let ear = ear.less(shell, 0.008).bitten(gone.into_iter().collect());
        f.fit(Of::Bronze, 0.6, ear);
    }
    f
}

/// A giant that wears the sun: tier 4 and up.
fn giant(cell: f32) -> Figure {
    let b = Build {
        size: [1.2, 2.8],
        apart: [0.42, 0.76],
        joints: [0.255, 0.185, 0.305, 0.180],
        calf: 0.225,
        wrist: 0.215,
        ankle: 0.133,
        foot: vec3(0.410, 0.135, 0.255),
        fist: vec3(0.275, 0.235, 0.235),
        guards: true,
        feathers: false,
    };
    let mut f = Figure::new(cell);
    b.limbs(&mut f, Of::Bronze);
    for (side, arm) in [(-1., Segment::LeftArm), (1., Segment::RightArm)] {
        let at = b.shoulder() * vec3(1., 1., side);
        // Three plates over one another.
        let lames = move |p: Vec3| {
            let row = (p.y - at.y).atan2((p.x - at.x).hypot(p.z - at.z)) * 2.6;
            0.030 * (1. - 5. * (row - row.round()).abs()).max(0.) * f32::from(row > 0.4)
        };
        let cap = Solid::egg(at + vec3(0., 0.01, 0.02 * side), vec3(0.385, 0.365, 0.365))
            .cut(at - 0.05 * Vec3::Y, -Vec3::Y, 0.03)
            .worked(lames);
        f.mount(arm, Of::Bronze, 0.9, cap);
        f.last().lines = Lines::Scales;
        for i in 0..3 {
            let (s, c) = (0.25 + 0.55 * i as f32).sin_cos();
            let way = vec3(-0.25, c, s * side).normalize();
            let ray = horn(&[(at + 0.33 * way, 0.075), (at + 0.62 * way, 0.012)]);
            f.mount(arm, Of::Bronze, 0.8, ray);
        }
    }
    let torso = Segment::Torso;
    let hips = || {
        let (foot, top) = (vec3(-0.03, 1.02, 0.), vec3(-0.03, 1.36, 0.));
        Solid::drum(foot, [0.29, 0.44], top, [0.33, 0.48], 2.8, 0.03)
    };
    f.stone(torso, b.socketed(&f, hips()).weathered(0.006));
    f.fit(Of::Bronze, 1., belt(hips(), 0.038, [1.265, 1.355]));
    f.fit(
        Of::Band,
        1.,
        Solid::block(vec3(0.315, 1.09, 0.), vec3(0.045, 0.255, 0.145), 0.03),
    );

    let body = |grow: f32| {
        Solid::drum(
            vec3(-0.03, 1.37 + GAP, 0.),
            [0.335, 0.47],
            vec3(-0.05, 2.12, 0.),
            [0.40, 0.70],
            2.8,
            0.15,
        )
        .and(
            Solid::egg(vec3(0.20, 1.84, 0.27), vec3(0.235, 0.21, 0.31)).paired(),
            0.08,
        )
        .hewn(53, 0.27, 0.026)
        .worked(move |_| -grow)
    };
    f.stone(
        torso,
        b.socketed(&f, body(0.))
            .weathered(0.006)
            .broken(51, 6, 0.06),
    );
    let pillar = Solid::block(vec3(-0.38, 1.76, 0.), vec3(0.13, 0.34, 0.19), 0.03)
        .bitten(vec![(vec3(-0.53, 2.11, 0.17), 0.14)]);
    f.fit(Of::Stone, 1., pillar.weathered(0.005).broken(52, 3, 0.04));
    f.last().lines = Lines::Signs;
    let plate = body(0.028).cut(vec3(0.10, 0., 0.), -Vec3::X, 0.02).cut(
        vec3(0., 1.60, 0.),
        vec3(0., -1., 0.),
        0.02,
    );
    let mut plate = b.socketed(&f, plate);
    plate.ends[0].x = 0.08;
    f.fit(Of::Bronze, 0.9, plate);
    f.last().lines = Lines::Scales;
    f.fit(Of::Sun, 0.8, disc(vec3(0.405, 1.80, 0.), 0.250, 0.09));

    // The face of a king, with a beard of gold.
    let skull = Solid::block(vec3(0.05, 2.325, 0.), vec3(0.285, 0.265, 0.275), 0.14)
        .hewn(54, 0.15, 0.010)
        .and(
            horn(&[
                (vec3(0.28, 2.465, -0.20), 0.046),
                (vec3(0.335, 2.402, 0.), 0.050),
                (vec3(0.28, 2.465, 0.20), 0.046),
            ]),
            0.035,
        )
        .less(
            slanted(vec3(0.345, 2.362, 0.125), vec3(0.075, 0.040, 0.090)).paired(),
            0.015,
        )
        .and(
            Solid::limb(vec3(0.315, 2.385, 0.), 0.028, vec3(0.355, 2.275, 0.), 0.040),
            0.02,
        )
        .and(
            Solid::egg(vec3(0.320, 2.262, 0.042), vec3(0.036, 0.030, 0.032)).paired(),
            0.015,
        )
        .and(
            Solid::egg(vec3(0.296, 2.192, 0.), vec3(0.060, 0.050, 0.125)),
            0.02,
        )
        .less(
            Solid::egg(vec3(0.365, 2.196, 0.), vec3(0.042, 0.015, 0.150)),
            0.008,
        )
        .and(
            Solid::egg(vec3(0.245, 2.275, 0.165), vec3(0.085, 0.050, 0.075)).paired(),
            0.04,
        );
    f.stone(torso, skull.weathered(0.005));
    f.last().fine = 0.42;
    let braid = |p: Vec3| 0.010 * (p.y * 105.).sin();
    f.fit(
        Of::Bronze,
        0.6,
        Solid::limb(vec3(0.310, 2.095, 0.), 0.088, vec3(0.385, 1.985, 0.), 0.072).worked(braid),
    );
    f.fit(
        Of::Other,
        0.9,
        Solid::block(vec3(0.0, 2.49, 0.), vec3(0.310, 0.165, 0.310), 0.15).cut(
            vec3(0., 2.475, 0.),
            -Vec3::Y,
            0.02,
        ),
    );
    f.last().lines = Lines::Ribs;
    f.fit(
        Of::Band,
        1.,
        Solid::drum(
            vec3(0.0, 2.462, 0.),
            [0.325, 0.320],
            vec3(0.0, 2.535, 0.),
            [0.325, 0.320],
            2.7,
            0.015,
        ),
    );
    for side in [-1., 1.] {
        f.fit(
            Of::Eye,
            0.35,
            slanted(vec3(0.307, 2.360, 0.125 * side), vec3(0.033, 0.023, 0.070)),
        );
        f.fit(
            Of::Bronze,
            0.7,
            horn(&[
                (vec3(-0.02, 2.55, 0.25 * side), 0.085),
                (vec3(-0.09, 2.65, 0.38 * side), 0.060),
                (vec3(-0.20, 2.785, 0.44 * side), 0.014),
            ]),
        );
    }
    // The sun behind its head.
    f.stone(torso, disc(vec3(-0.42, 2.26, 0.), 0.36, 0.10));
    f.last().of = Of::Bronze;
    for i in 0..7 {
        let (s, c) = ((i as f32 / 6. - 0.5) * 2.52).sin_cos();
        let way = vec3(0., c, s);
        let at = vec3(-0.37, 2.26, 0.);
        let ray = horn(&[
            (at + 0.30 * way, 0.085),
            (at + 0.42 * way, 0.080),
            (at + vec3(-0.05, 0.535 * c, 0.93 * s), 0.014),
        ]);
        f.fit(
            Of::Bronze,
            0.8,
            ray.cut(at + 0.028 * Vec3::X, Vec3::X, 0.012).cut(
                at - 0.040 * Vec3::X,
                -Vec3::X,
                0.012,
            ),
        );
    }
    f
}

/// How large the triangles of each are, close to the eye (m).
fn grain(tier: u8) -> f32 {
    [0.029, 0.036, 0.033, 0.056][usize::from(tier.clamp(1, 4)) - 1]
}

fn figure(tier: u8, lod: usize) -> Figure {
    let cell = grain(tier) * [1., 2., 4.][lod];
    match tier {
        0 | 1 => scarab(cell),
        2 => brute(cell),
        3 => sentinel(cell),
        _ => giant(cell),
    }
}

pub(crate) fn build(tier: u8, lod: usize) -> Statue {
    figure(tier, lod).carved()
}

/// About the color of what a part is of, for a renderer without guardian.wgsl.
#[cfg(target_arch = "wasm32")]
pub(crate) fn paint(tier: u8, of: usize) -> [f32; 3] {
    let tier = usize::from(tier.clamp(1, 4)) - 1;
    match of {
        0 => [
            [0.47, 0.47, 0.44],
            [0.60, 0.59, 0.57],
            [0.27, 0.31, 0.35],
            [0.28, 0.27, 0.26],
        ][tier],
        1 => [
            [0.38, 0.44, 0.27],
            [0.40, 0.45, 0.36],
            [0.70, 0.66, 0.60],
            [0.40, 0.24, 0.21],
        ][tier],
        2 => [
            [0.55, 0.42, 0.25],
            [0.55, 0.42, 0.25],
            [0.70, 0.54, 0.28],
            [0.85, 0.66, 0.34],
        ][tier],
        6 => [
            [0.85, 1.00, 0.47],
            [1.00, 0.79, 0.44],
            [0.71, 1.00, 0.94],
            [1.00, 0.56, 0.28],
        ][tier],
        _ => [0.15, 0.27, 0.50],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_guardian_has_its_height_and_its_eyes_at_every_distance() {
        for (tier, height, eyes) in [(1, 0.9, 0.66), (2, 1.5, 1.), (3, 2., 1.), (4, 2.8, 1.)] {
            let mut most = 40_000;
            for lod in 0..3 {
                let Statue { skin, lumps } = build(tier, lod);
                let count = skin.positions.len() / 3;
                assert!(skin.indices.len() / 3 < most, "tier {tier}, lod {lod}");
                most = skin.indices.len() / 6;
                assert!(skin
                    .positions
                    .iter()
                    .chain(&skin.normals)
                    .all(|v| v.is_finite()));
                assert_eq!(skin.colors.len(), 4 * count);

                let up = skin.positions.chunks(3).map(|p| p[1]);
                let (low, high) = up.fold((f32::MAX, f32::MIN), |(a, b), y| (a.min(y), b.max(y)));
                assert!(low.abs() < 0.02, "tier {tier}, lod {lod}: {low}");
                assert!(
                    high < 1.02 * height && high > 0.9 * height,
                    "{tier}: {high}"
                );

                // Its limbs and its stones are those that gait.wgsl and the joints
                // of the fallen know, and no face is of two.
                for face in skin.indices.chunks(3) {
                    let of = |i: u32| {
                        let i = 2 * i as usize;
                        (skin.uv[i], skin.uv[i + 1].round(), skin.uv2[i + 1])
                    };
                    let (limb, _, lump) = of(face[0]);
                    assert!(face.iter().all(|&i| of(i) == of(face[0])));
                    assert!((-21. ..=-1.).contains(&limb));
                    assert!((lump as usize) < lumps.len());
                }
                let glows = (0..count)
                    .filter(|i| skin.uv[2 * i + 1].round() as i32 % 8 == Of::Eye as i32)
                    .map(|i| skin.positions[3 * i + 1]);
                assert!(glows.fold(0., f32::max) > eyes, "tier {tier}, lod {lod}");
            }
        }
    }

    #[test]
    fn a_walking_guardian_stands_on_its_sole() {
        for (tier, radius) in [(2, 0.70), (3, 0.80), (4, 1.20)] {
            let skin = build(tier, 0).skin;
            let sole = (skin.uv.chunks(2).zip(skin.positions.chunks(3)))
                .filter(|(limb, _)| limb[0] == -4. - FOOT)
                .map(|(_, p)| [p[0], p[1]]);
            let sole: Vec<_> = sole.collect();
            for step in -8..=5 {
                let (s, c) = (0.05 * step as f32).sin_cos();
                let low = |x: f32, y: f32| x * s + y * c;
                let real = sole
                    .iter()
                    .map(|p| low(p[0], p[1]))
                    .fold(f32::MAX, f32::min);
                // The two ends that gait_ground_offset of gait.wgsl puts on the ground.
                let rim = 0.075 * radius;
                let ends = [-0.115, 0.35].map(|x| low(x * radius, rim) - rim);
                let off = real - ends[0].min(ends[1]);
                assert!(off.abs() < 0.012, "tier {tier}, {step}: {off}");
            }
        }
    }

    #[test]
    fn the_stones_of_a_guardian_fit_without_running_into_each_other() {
        for tier in 1..=4 {
            let figure = figure(tier, 0);
            let stone = |p: &&Part| matches!(p.of, Of::Stone | Of::Other);
            for a in figure.parts.iter().filter(stone) {
                let (corners, _) = a.solid.skin(2. * figure.cell);
                // Those of its body do not move against each other.
                let other = |b: &&Part| b.lump != a.lump && a.limb as u8 + b.limb as u8 > 2;
                for b in figure.parts.iter().filter(stone).filter(other) {
                    let deep = corners.iter().map(|&p| -b.solid.far(p));
                    let deep = deep.fold(f32::MIN, f32::max);
                    let (a, b, most) = (a.lump, b.lump, 1.2 * figure.cell);
                    assert!(deep < most, "tier {tier}, {a} into {b}: {deep}");
                }
            }
        }
    }
}
