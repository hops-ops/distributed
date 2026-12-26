//! Where a body can be struck: capsules for the head, the torso, both arms
//! and both legs (thigh and shin), standing, crouched or prone. This is the
//! only shape of a body for a round. The room judges against it, and the
//! browser judges the Warden against the same table (`regions.json`, read by
//! `client/src/mobpit/arms/regions.ts`; `client/tests/regions-cases.json` holds
//! rays both sides must answer alike).
//!
//! Coordinates are the room's: x east, y north, z up, metres. A body's
//! `facing` is its yaw in radians from +x toward +y, as `Player::face`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    Pelvis,
    Chest,
    Head,
    LeftArm,
    LeftForearm,
    LeftHand,
    LeftThigh,
    LeftShin,
    LeftFoot,
    RightArm,
    RightForearm,
    RightHand,
    RightThigh,
    RightShin,
    RightFoot,
}

use super::{CROUCH as SNEAK, PRONE as CRAWL};

const FOOT: u8 = 0;
const SLIDE: u8 = 4;
const ROLL: u8 = 5;
const fn body_height(mount: u8) -> f32 {
    match mount {
        SNEAK => 1.3,
        CRAWL => 0.8,
        SLIDE | ROLL => 1.04,
        _ => 1.74,
    }
}

/// Per stance, eight capsules in the body's own frame (x forward, y to its
/// left, z up from the soles), centimetres: two ends and a radius. Order is
/// [`CAPSULES`]. Each stance is drawn at its own reference height
/// ([`Stance::reference`]) and scaled to the body.
const TABLE: [[[i32; 7]; 8]; 3] = include!("../../../../../client/src/mobpit/arms/regions.json");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stance {
    Standing,
    Crouched,
    /// Lying along the facing, head first.
    Prone,
}
impl Stance {
    /// From a traveller's mount, as [`body_height`] reads it, so the room
    /// and movement agree on how tall a body is. A slide or roll is a low
    /// crouch until movement gives it a pose of its own.
    pub const fn of(mount: u8) -> Self {
        match mount {
            SNEAK | SLIDE | ROLL => Self::Crouched,
            CRAWL => Self::Prone,
            _ => Self::Standing,
        }
    }
    /// The height the table draws this stance at: the movement height of its mount.
    pub const fn reference(self) -> f32 {
        match self {
            Self::Standing => body_height(FOOT),
            Self::Crouched => body_height(SNEAK),
            Self::Prone => body_height(CRAWL),
        }
    }
}

/// The parts a round names. The zone byte of a reported hit is `Part as u8`
/// for a person: 0 torso, 1 head, 3 to 6 the limbs (2 stays the unsided limb
/// of a body without regions).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Part {
    Torso = 0,
    Head = 1,
    LeftArm = 3,
    RightArm = 4,
    LeftLeg = 5,
    RightLeg = 6,
}
impl Part {
    pub fn limb(self) -> bool {
        !matches!(self, Self::Torso | Self::Head)
    }
}

/// What each capsule of the table is.
pub const CAPSULES: [Part; 8] = [
    Part::Head,
    Part::Torso,
    Part::LeftArm,
    Part::RightArm,
    Part::LeftLeg,
    Part::LeftLeg,
    Part::RightLeg,
    Part::RightLeg,
];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Capsule {
    pub a: [f32; 3],
    pub b: [f32; 3],
    pub radius: f32,
}

/// How far a full lean carries the eye (ARMS-REQ-017), metres: the straight
/// line from where the head stood upright to where it leans.
pub const LEAN_REACH: f32 = 0.45;
/// The capsules a lean carries: the head, the torso and both arms. The legs stay.
const UPPER: usize = 4;

/// How a body stands. `regions` is this with nothing else; later poses add
/// fields with neutral defaults (a slide), so a caller that does not set
/// them keeps today's shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub stance: Stance,
    /// The movement height of the body's mount (`traversal::body_height`).
    pub height: f32,
    pub facing: f32,
    /// Leaning out of cover (ARMS-REQ-017): -1 full left to 1 full right of
    /// the facing, 0 upright. The upper body turns about the torso's lower end
    /// so the head's centre moves `LEAN_REACH` times this, in a straight line.
    /// A prone body does not lean.
    pub lean: f32,
}
impl Pose {
    pub const fn new(stance: Stance, height: f32, facing: f32) -> Self {
        Self {
            stance,
            height,
            facing,
            lean: 0.,
        }
    }
    /// A traveller's pose from its mount and facing.
    pub const fn of(mount: u8, facing: f32) -> Self {
        Self::new(Stance::of(mount), body_height(mount), facing)
    }
    /// The same pose leaning by `lean` (clamped to -1..=1).
    pub fn leaning(self, lean: f32) -> Self {
        Self {
            lean: if lean.is_finite() {
                lean.clamp(-1., 1.)
            } else {
                0.
            },
            ..self
        }
    }
    /// The turn of the upper body, in the body's frame (metres, x forward, y
    /// left, z up): the pivot's left and up, and the angle (radians, positive
    /// toward the body's right). None upright or prone.
    fn lean_turn(self) -> Option<([f32; 2], f32)> {
        let lean = if self.lean.is_finite() {
            self.lean.clamp(-1., 1.)
        } else {
            0.
        };
        if lean == 0. || self.stance == Stance::Prone {
            return None;
        }
        let rows = &TABLE[self.stance as usize];
        let k = self.height / self.stance.reference() / 100.;
        let pivot = [rows[1][1] as f32 * k, rows[1][2] as f32 * k];
        let head = [
            (rows[0][1] + rows[0][4]) as f32 * k / 2.,
            (rows[0][2] + rows[0][5]) as f32 * k / 2.,
        ];
        let r = (head[0] - pivot[0]).hypot(head[1] - pivot[1]);
        let angle = 2. * (lean.abs() * LEAN_REACH / (2. * r)).min(1.).asin();
        Some((pivot, angle.copysign(lean)))
    }
    /// Where the lean carries the eye (the head's centre) from where it stood
    /// upright, in room coordinates: never more than `LEAN_REACH` metres.
    pub fn lean_offset(self) -> [f32; 3] {
        let Some((pivot, angle)) = self.lean_turn() else {
            return [0.; 3];
        };
        let rows = &TABLE[self.stance as usize];
        let k = self.height / self.stance.reference() / 100.;
        let head = [
            (rows[0][1] + rows[0][4]) as f32 * k / 2.,
            (rows[0][2] + rows[0][5]) as f32 * k / 2.,
        ];
        let moved = lean_point(pivot, angle, head);
        let (dy, dz) = (moved[0] - head[0], moved[1] - head[1]);
        let (s, c) = self.facing.sin_cos();
        [-dy * s, dy * c, dz]
    }
    /// The capsules about the feet, turned to the facing.
    pub fn shape(self) -> Shape {
        let rows = &TABLE[self.stance as usize];
        let k = self.height / self.stance.reference() / 100.;
        let (s, c) = self.facing.sin_cos();
        let lean = self.lean_turn();
        let turn = |p: &[i32], upper: bool| {
            let [x, mut y, mut z] = [p[0] as f32 * k, p[1] as f32 * k, p[2] as f32 * k];
            if let (true, Some((pivot, angle))) = (upper, lean) {
                [y, z] = lean_point(pivot, angle, [y, z]);
            }
            [x * c - y * s, x * s + y * c, z]
        };
        let mut capsules = [Capsule::default(); 8];
        let mut reach: f32 = 0.;
        for (i, (out, row)) in capsules.iter_mut().zip(rows).enumerate() {
            *out = Capsule {
                a: turn(&row[0..3], i < UPPER),
                b: turn(&row[3..6], i < UPPER),
                radius: row[6] as f32 * k,
            };
            reach = reach.max(out.a[0].hypot(out.a[1]).max(out.b[0].hypot(out.b[1])) + out.radius);
        }
        let top = capsules
            .iter()
            .map(|c| c.a[2].max(c.b[2]) + c.radius)
            .fold(0., f32::max);
        Shape {
            capsules,
            reach,
            top,
        }
    }
}

/// A point of the body's frame (left, up) turned about `pivot` by `angle`
/// toward the body's right (its -y).
fn lean_point(pivot: [f32; 2], angle: f32, p: [f32; 2]) -> [f32; 2] {
    let (s, c) = angle.sin_cos();
    let (y, z) = (p[0] - pivot[0], p[1] - pivot[1]);
    [pivot[0] + y * c - z * s, pivot[1] + y * s + z * c]
}

/// Capsules for a body at the origin (its soles), standing, crouched or prone.
pub fn regions(stance: Stance, height: f32, facing: f32) -> Shape {
    Pose::new(stance, height, facing).shape()
}

/// A posed body: eight capsules, the horizontal reach of any of them from
/// the feet and the height of the highest point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub capsules: [Capsule; 8],
    pub reach: f32,
    pub top: f32,
}

/// Where a round met a body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strike {
    /// Distance along the ray.
    pub t: f32,
    /// Index into [`CAPSULES`].
    pub capsule: usize,
    /// Share of the way from the capsule's first end to its second.
    pub along: f32,
}
impl Strike {
    pub fn part(&self) -> Part {
        CAPSULES[self.capsule]
    }
    /// The trauma region (`specs/combat/trauma`) under the strike.
    pub fn region(&self) -> Region {
        use Region::*;
        let f = self.along;
        match self.capsule {
            0 => Head,
            1 if f < 0.3 => Pelvis,
            1 => Chest,
            2 if f < 0.45 => LeftArm,
            2 if f < 0.85 => LeftForearm,
            2 => LeftHand,
            3 if f < 0.45 => RightArm,
            3 if f < 0.85 => RightForearm,
            3 => RightHand,
            4 => LeftThigh,
            5 if f < 0.9 => LeftShin,
            5 => LeftFoot,
            6 => RightThigh,
            7 if f < 0.9 => RightShin,
            _ => RightFoot,
        }
    }
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// First entry of a unit ray into a sphere, ahead of the origin.
fn sphere(o: [f32; 3], d: [f32; 3], centre: [f32; 3], r: f32) -> Option<f32> {
    let oc = sub(o, centre);
    let b = dot(d, oc);
    let h = b * b - (dot(oc, oc) - r * r);
    if h < 0. {
        return None;
    }
    let t = -b - h.sqrt();
    (t >= 0.).then_some(t)
}

impl Capsule {
    /// First entry of a unit ray, 0 from inside, and the share along the axis there.
    pub fn meet(&self, o: [f32; 3], d: [f32; 3]) -> Option<(f32, f32)> {
        let ba = sub(self.b, self.a);
        let oa = sub(o, self.a);
        let baba = dot(ba, ba);
        let along = |p: [f32; 3]| {
            if baba > 1e-12 {
                (dot(sub(p, self.a), ba) / baba).clamp(0., 1.)
            } else {
                0.
            }
        };
        // Inside already.
        let s = along(o);
        let q = sub(oa, [ba[0] * s, ba[1] * s, ba[2] * s]);
        if dot(q, q) <= self.radius * self.radius {
            return Some((0., s));
        }
        if baba > 1e-12 {
            let (bard, baoa) = (dot(ba, d), dot(ba, oa));
            let a = baba - bard * bard;
            if a > 1e-9 {
                let b = baba * dot(d, oa) - baoa * bard;
                let c = baba * dot(oa, oa) - baoa * baoa - self.radius * self.radius * baba;
                let h = b * b - a * c;
                if h < 0. {
                    return None;
                }
                let t = (-b - h.sqrt()) / a;
                let y = baoa + t * bard;
                if t >= 0. && y > 0. && y < baba {
                    return Some((t, y / baba));
                }
            }
        }
        // Through an end: the nearer of the two spheres.
        let t = match (
            sphere(o, d, self.a, self.radius),
            sphere(o, d, self.b, self.radius),
        ) {
            (Some(p), Some(q)) => p.min(q),
            (p, q) => p.or(q)?,
        };
        Some((
            t,
            along([o[0] + d[0] * t, o[1] + d[1] * t, o[2] + d[2] * t]),
        ))
    }
}

impl Shape {
    /// The nearest capsule a unit ray from `from` meets short of `reach`, with the body's soles at `feet`.
    pub fn meet(
        &self,
        feet: [f32; 3],
        from: [f32; 3],
        dir: [f32; 3],
        reach: f32,
    ) -> Option<Strike> {
        let o = sub(from, feet);
        // Past the whole body (a vertical cylinder round it): no capsule can be met.
        let (h, w) = (
            dir[0] * dir[0] + dir[1] * dir[1],
            o[0] * dir[0] + o[1] * dir[1],
        );
        let closest = if h > 1e-9 {
            (o[0] * o[0] + o[1] * o[1]) - w * w / h
        } else {
            o[0] * o[0] + o[1] * o[1]
        };
        if closest > self.reach * self.reach {
            return None;
        }
        let mut best: Option<Strike> = None;
        for (capsule, c) in self.capsules.iter().enumerate() {
            if let Some((t, along)) = c.meet(o, dir) {
                if t <= reach && best.is_none_or(|b| t < b.t) {
                    best = Some(Strike { t, capsule, along });
                }
            }
        }
        best
    }

    /// The capsule a unit ray from `from` passes nearest, by the angle seen
    /// from `from`, with the soles at `feet`: the point on its surface closest
    /// to the ray (in room coordinates), and that point's angle off the ray in
    /// radians (0 when the ray meets the body, then the capsule it meets first). The point is the nearest on
    /// the nearest capsule, so a ray that misses past an arm is near the arm,
    /// never the head. Nothing behind the origin is near. Assist reads this:
    /// the room's draw onto a body (`zone/arms.rs`) and the browser's
    /// slowdown, following and nudge (`regions.ts::nearShape`).
    pub fn nearest(&self, feet: [f32; 3], from: [f32; 3], dir: [f32; 3]) -> Option<Near> {
        let o = sub(from, feet);
        let mut best: Option<Near> = None;
        for (capsule, c) in self.capsules.iter().enumerate() {
            let Some((point, along, angle)) = c.nearest(o, dir) else {
                continue;
            };
            let point = [point[0] + feet[0], point[1] + feet[1], point[2] + feet[2]];
            let t = dot(sub(point, from), sub(point, from)).sqrt();
            // On the body (angle 0), the capsule met first.
            if best.is_none_or(|b| angle < b.angle || angle == b.angle && t < b.strike.t) {
                best = Some(Near {
                    angle,
                    point,
                    strike: Strike { t, capsule, along },
                });
            }
        }
        best
    }
}

/// How near a ray passes a body: the point on the nearest capsule's surface,
/// its angle off the ray (radians) and the strike a round sent to it makes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Near {
    pub angle: f32,
    pub point: [f32; 3],
    pub strike: Strike,
}

impl Capsule {
    /// The point of the surface nearest a unit ray from `o` (both in the
    /// capsule's frame), the share along the axis there and its angle off the
    /// ray. The closest approach of the ray and the axis, then out to the surface
    /// toward the ray. None when that point lies behind the origin.
    fn nearest(&self, o: [f32; 3], d: [f32; 3]) -> Option<([f32; 3], f32, f32)> {
        let ba = sub(self.b, self.a);
        let ao = sub(self.a, o);
        let (baba, bad, aod, aoba) = (dot(ba, ba), dot(ba, d), dot(ao, d), dot(ao, ba));
        // Closest points of the line o + s d (s >= 0) and the segment a + u ba (0 <= u <= 1).
        let denom = baba - bad * bad;
        let mut u = if denom > 1e-9 && baba > 1e-12 {
            ((bad * aod - aoba) / denom).clamp(0., 1.)
        } else {
            0.
        };
        let mut s = aod + u * bad;
        if s < 0. {
            s = 0.;
            u = if baba > 1e-12 {
                (-aoba / baba).clamp(0., 1.)
            } else {
                0.
            };
        }
        let axis = [
            self.a[0] + ba[0] * u,
            self.a[1] + ba[1] * u,
            self.a[2] + ba[2] * u,
        ];
        let ray = [o[0] + d[0] * s, o[1] + d[1] * s, o[2] + d[2] * s];
        let w = sub(ray, axis);
        let gap = dot(w, w).sqrt();
        if gap <= self.radius {
            // The ray meets this capsule.
            let (t, along) = self.meet(o, d)?;
            return Some((
                [o[0] + d[0] * t, o[1] + d[1] * t, o[2] + d[2] * t],
                along,
                0.,
            ));
        }
        let k = self.radius / gap;
        let point = [axis[0] + w[0] * k, axis[1] + w[1] * k, axis[2] + w[2] * k];
        let v = sub(point, o);
        let along_ray = dot(v, d);
        (along_ray > 1e-6).then(|| (point, u, angle(v, d)))
    }
}

/// The angle between two vectors, exact for small angles (no `acos` near 1).
pub fn angle(a: [f32; 3], b: [f32; 3]) -> f32 {
    let x = [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ];
    dot(x, x).sqrt().atan2(dot(a, b))
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::f32::consts::{FRAC_PI_2, PI};

    const FEET: [f32; 3] = [10., -4., 2.];
    /// A level round from 20 m out along `toward` (unit, horizontal), `side` metres to the body's right of centre, at `z` above the soles.
    fn level(shape: &Shape, toward: [f32; 2], side: f32, z: f32) -> Option<Strike> {
        let right = [toward[1], -toward[0]];
        let from = [
            FEET[0] - toward[0] * 20. + right[0] * side,
            FEET[1] - toward[1] * 20. + right[1] * side,
            FEET[2] + z,
        ];
        shape.meet(FEET, from, [toward[0], toward[1], 0.], 100.)
    }
    /// Facing the shooter, who fires along +x: the body faces -x.
    fn facing_the_shooter(mount: u8) -> Shape {
        Pose::of(mount, PI).shape()
    }

    #[test]
    fn a_round_over_a_crouched_head_misses() {
        let standing = facing_the_shooter(FOOT);
        let crouched = facing_the_shooter(SNEAK);
        // Level at 1.55 m, square on: the standing head, and over the crouched one.
        assert_eq!(
            level(&standing, [1., 0.], 0., 1.55).map(|s| s.part()),
            Some(Part::Head)
        );
        assert_eq!(level(&crouched, [1., 0.], 0., 1.55), None);
        // Just over the crouched crown misses; just under it is the head.
        assert_eq!(level(&crouched, [1., 0.], 0., 1.32), None);
        assert_eq!(
            level(&crouched, [1., 0.], 0., 1.22).map(|s| s.region()),
            Some(Region::Head)
        );
        // The shape is as tall as the body movement carries, in each stance.
        for mount in [FOOT, SNEAK, SLIDE, ROLL] {
            let top = Pose::of(mount, 0.).shape().top;
            assert!(
                (top - body_height(mount)).abs() < 1e-4,
                "mount {mount}: {top}"
            );
        }
        assert!(Pose::of(CRAWL, 0.).shape().top < body_height(CRAWL));
    }

    #[test]
    fn a_round_between_the_legs_misses() {
        let standing = facing_the_shooter(FOOT);
        for z in [0.15, 0.3, 0.45, 0.6] {
            assert_eq!(
                level(&standing, [1., 0.], 0., z),
                None,
                "between the legs at {z}"
            );
        }
        // A hand's width to either side is a leg, named for the body's own side:
        // facing the shooter, its left is the shooter's right.
        let left = level(&standing, [1., 0.], 0.12, 0.3).unwrap();
        assert_eq!(
            (left.part(), left.region()),
            (Part::LeftLeg, Region::LeftShin)
        );
        let right = level(&standing, [1., 0.], -0.12, 0.65).unwrap();
        assert_eq!(
            (right.part(), right.region()),
            (Part::RightLeg, Region::RightThigh)
        );
        // A centred standing round still meets the torso at the chest and the pelvis above the fork.
        assert_eq!(
            level(&standing, [1., 0.], 0., 1.2).map(|s| s.region()),
            Some(Region::Chest)
        );
        assert_eq!(
            level(&standing, [1., 0.], 0., 0.82).map(|s| s.region()),
            Some(Region::Pelvis)
        );
        // The arms hang either side of the chest.
        let arm = level(&standing, [1., 0.], -0.2, 1.35).unwrap();
        assert_eq!(arm.part(), Part::RightArm);
    }

    #[test]
    fn a_prone_body_lies_along_its_facing() {
        for facing in [0., 0.7, FRAC_PI_2, 2.5, -1.9] {
            let shape = Pose::of(CRAWL, facing).shape();
            let (f, l) = ([facing.cos(), facing.sin()], [-facing.sin(), facing.cos()]);
            // Straight down onto the body at points along the facing: head ahead, torso, legs behind.
            let down = |ahead: f32, off: f32| {
                let from = [
                    FEET[0] + f[0] * ahead + l[0] * off,
                    FEET[1] + f[1] * ahead + l[1] * off,
                    FEET[2] + 3.,
                ];
                shape.meet(FEET, from, [0., 0., -1.], 10.).map(|s| s.part())
            };
            assert_eq!(down(0.72, 0.), Some(Part::Head), "facing {facing}");
            assert_eq!(down(0.2, 0.), Some(Part::Torso));
            assert_eq!(
                down(-0.5, 0.13),
                Some(Part::LeftLeg),
                "its left leg on its left"
            );
            assert_eq!(down(-0.8, -0.15), Some(Part::RightLeg));
            assert_eq!(down(1.3, 0.), None, "nothing past the hands");
            assert_eq!(down(-1.2, 0.), None, "nothing past the feet");
            // Across the body the shape is narrow; a level round across it a hand above the ground meets it end to end.
            let across = |ahead: f32, off: f32| {
                let from = [
                    FEET[0] + f[0] * ahead + l[0] * off,
                    FEET[1] + f[1] * ahead + l[1] * off,
                    FEET[2] + 0.1,
                ];
                shape.meet(FEET, from, [-l[0], -l[1], 0.], 2. * off)
            };
            for ahead in [-0.9, -0.4, 0.2, 0.7] {
                assert!(across(ahead, 3.).is_some(), "across at {ahead}");
            }
            assert!(
                across(0.2, 3.).unwrap().t > 3. - 0.25,
                "no wider than a body"
            );
            // Low: a round at standing chest height passes over it.
            let from = [FEET[0] - l[0] * 3., FEET[1] - l[1] * 3., FEET[2] + 1.2];
            assert!(shape.meet(FEET, from, [l[0], l[1], 0.], 6.).is_none());
        }
    }

    #[test]
    fn regions_scale_with_the_body_and_never_reach_past_their_bound() {
        let tall = regions(Stance::Standing, 1.76, 0.3);
        assert!((tall.top - 1.76).abs() < 1e-4);
        // Every capsule lies inside the reach the cheap test uses.
        for stance in [Stance::Standing, Stance::Crouched, Stance::Prone] {
            let shape = regions(stance, stance.reference(), 1.1);
            for c in shape.capsules {
                for p in [c.a, c.b] {
                    assert!(p[0].hypot(p[1]) + c.radius <= shape.reach + 1e-5);
                }
            }
        }
    }

    #[test]
    fn the_shared_near_cases_answer_alike() {
        // [stance, height cm, facing mrad, origin mm (3), direction ‰ (3), nearest capsule, angle µrad]: rays
        // that pass on or near a body, answered by `regions.ts::nearShape` in `field-arms.test.mjs` too.
        const CASES: &[[i32; 11]] =
            &include!("../../../../../client/tests/regions-near-cases.json");
        for (i, row) in CASES.iter().enumerate() {
            let stance = [Stance::Standing, Stance::Crouched, Stance::Prone][row[0] as usize];
            let shape = regions(stance, row[1] as f32 / 100., row[2] as f32 / 1000.);
            let from = [
                row[3] as f32 / 1000.,
                row[4] as f32 / 1000.,
                row[5] as f32 / 1000.,
            ];
            let d = [row[6] as f32, row[7] as f32, row[8] as f32];
            let n = dot(d, d).sqrt();
            let dir = [d[0] / n, d[1] / n, d[2] / n];
            let near = shape
                .nearest([0.; 3], from, dir)
                .unwrap_or_else(|| panic!("case {i}: near nothing"));
            assert_eq!(near.strike.capsule as i32, row[9], "case {i}");
            assert!(
                (near.angle * 1e6 - row[10] as f32).abs() <= 30.,
                "case {i}: {} µrad against {}",
                near.angle * 1e6,
                row[10]
            );
            // A ray that meets the body is near it at no angle, and at the point it meets.
            if row[10] == 0 {
                let strike = shape.meet([0.; 3], from, dir, 50.).unwrap();
                assert!((near.strike.t - strike.t).abs() < 1e-3, "case {i}");
            } else {
                assert!(
                    shape.meet([0.; 3], from, dir, 50.).is_none(),
                    "case {i}: a near miss misses"
                );
                // The point is on the capsule's surface and the angle is the point's own.
                let c = shape.capsules[near.strike.capsule];
                let v = sub(near.point, from);
                assert!((angle(v, dir) - near.angle).abs() < 1e-6);
                let ba = sub(c.b, c.a);
                let u = if dot(ba, ba) > 1e-12 {
                    (dot(sub(near.point, c.a), ba) / dot(ba, ba)).clamp(0., 1.)
                } else {
                    0.
                };
                let axis = [c.a[0] + ba[0] * u, c.a[1] + ba[1] * u, c.a[2] + ba[2] * u];
                let r = dot(sub(near.point, axis), sub(near.point, axis)).sqrt();
                assert!((r - c.radius).abs() < 1e-3, "case {i}: {r} from the axis");
            }
        }
    }

    #[test]
    fn a_lean_carries_the_head_no_further_than_its_reach() {
        for mount in [FOOT, SNEAK] {
            for facing in [0., 0.7, FRAC_PI_2, -2.5] {
                let upright = Pose::of(mount, facing);
                let left = [-facing.sin(), facing.cos()];
                for lean in [-1., -0.5, 0.25, 1., 3., f32::NAN] {
                    let o = upright.leaning(lean).lean_offset();
                    let reach = (o[0] * o[0] + o[1] * o[1] + o[2] * o[2]).sqrt();
                    let want = if lean.is_nan() {
                        0.
                    } else {
                        lean.clamp(-1., 1.)
                    };
                    assert!(
                        (reach - want.abs() * LEAN_REACH).abs() < 1e-4,
                        "{mount} {lean}: {reach}"
                    );
                    // Sideways: to the body's right for a positive lean, never forward or back, and down.
                    assert!((o[0] * left[0] + o[1] * left[1]) * want <= 0. && o[2] <= 0.);
                    assert!((o[0] * facing.cos() + o[1] * facing.sin()).abs() < 1e-4);
                    // The head's capsule moves by exactly that; the legs stay where they were.
                    let (a, b) = (upright.shape(), upright.leaning(lean).shape());
                    for k in 0..3 {
                        assert!((b.capsules[0].a[k] - a.capsules[0].a[k] - o[k]).abs() < 0.03);
                    }
                    assert_eq!(a.capsules[4..], b.capsules[4..]);
                    for c in b.capsules {
                        for p in [c.a, c.b] {
                            assert!(p[0].hypot(p[1]) + c.radius <= b.reach + 1e-5);
                        }
                    }
                }
            }
        }
        // Prone does not lean.
        assert_eq!(Pose::of(CRAWL, 0.3).leaning(1.).lean_offset(), [0.; 3]);
        assert_eq!(
            Pose::of(CRAWL, 0.3).leaning(1.).shape(),
            Pose::of(CRAWL, 0.3).shape()
        );
    }

    #[test]
    fn a_leaning_body_is_struck_where_it_leans() {
        // Facing the shooter, leaning full to its right: the shooter's left (+y).
        let leaning = Pose::of(FOOT, PI).leaning(1.).shape();
        assert_eq!(
            level(&leaning, [1., 0.], 0., 1.59),
            None,
            "where the head stood upright"
        );
        assert_eq!(
            level(&leaning, [1., 0.], -0.42, 1.44).map(|s| s.part()),
            Some(Part::Head),
            "where it leans"
        );
        assert_eq!(
            level(&leaning, [1., 0.], 0., 1.0).map(|s| s.part()),
            Some(Part::Torso),
            "the hips stay"
        );
        assert_eq!(
            level(&leaning, [1., 0.], 0.12, 0.3).map(|s| s.part()),
            Some(Part::LeftLeg)
        );
    }

    #[test]
    fn the_shared_lean_cases_answer_alike() {
        // [stance, height cm, facing mrad, lean ‰, origin mm (3), direction ‰ (3), capsule or -1, distance mm,
        // lean offset mm (3)], made and answered by `regions.ts` in `field-arms.test.mjs` too.
        const CASES: &[[i32; 15]] =
            &include!("../../../../../client/tests/regions-lean-cases.json");
        for (i, row) in CASES.iter().enumerate() {
            let stance = [Stance::Standing, Stance::Crouched, Stance::Prone][row[0] as usize];
            let pose = Pose::new(stance, row[1] as f32 / 100., row[2] as f32 / 1000.)
                .leaning(row[3] as f32 / 1000.);
            let from = [
                row[4] as f32 / 1000.,
                row[5] as f32 / 1000.,
                row[6] as f32 / 1000.,
            ];
            let d = [row[7] as f32, row[8] as f32, row[9] as f32];
            let n = dot(d, d).sqrt();
            let strike = pose
                .shape()
                .meet([0.; 3], from, [d[0] / n, d[1] / n, d[2] / n], 50.);
            let got = strike.map_or([-1, 0], |s| {
                [s.capsule as i32, (s.t * 1000.).round() as i32]
            });
            assert_eq!(got[0], row[10], "case {i}");
            assert!(
                (got[1] - row[11]).abs() <= 1,
                "case {i}: {} against {}",
                got[1],
                row[11]
            );
            let o = pose.lean_offset();
            for k in 0..3 {
                assert!(
                    ((o[k] * 1000.).round() as i32 - row[12 + k]).abs() <= 1,
                    "case {i}: offset {o:?}"
                );
            }
        }
    }

    #[test]
    fn the_shared_cases_answer_alike() {
        // [stance, height cm, facing mrad, origin mm (3), direction ‰ (3), capsule or -1, distance mm]
        const CASES: &[[i32; 11]] = &include!("../../../../../client/tests/regions-cases.json");
        for (i, row) in CASES.iter().enumerate() {
            let stance = [Stance::Standing, Stance::Crouched, Stance::Prone][row[0] as usize];
            let shape = regions(stance, row[1] as f32 / 100., row[2] as f32 / 1000.);
            let from = [
                row[3] as f32 / 1000.,
                row[4] as f32 / 1000.,
                row[5] as f32 / 1000.,
            ];
            let d = [row[6] as f32, row[7] as f32, row[8] as f32];
            let n = dot(d, d).sqrt();
            let strike = shape.meet([0.; 3], from, [d[0] / n, d[1] / n, d[2] / n], 50.);
            let got = strike.map_or([-1, 0], |s| {
                [s.capsule as i32, (s.t * 1000.).round() as i32]
            });
            assert_eq!(got[0], row[9], "case {i}");
            assert!(
                (got[1] - row[10]).abs() <= 1,
                "case {i}: {} against {}",
                got[1],
                row[10]
            );
        }
    }
}
