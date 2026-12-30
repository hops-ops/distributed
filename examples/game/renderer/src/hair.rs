//! A head of hair, grown from the few ribbons that run down its locks
//! (vesper/fibre.mjs). A model holds a ribbon of some twenty points for each
//! lock. Baking the hair itself would take a hundred times the download.
//!
//! What grows is again made of ribbons, but only two millimetres wide, each with
//! a few hairs that shade.wgsl draws. All corners lie on the middle line of the
//! ribbon. deform.wgsl moves them apart, across the view, so it has its full
//! width from everywhere.
use glam::{Vec2, Vec3};

/// Where the first hairs are, in millimetres from the hairline.
const REACH: f32 = -6.;
/// Short hairs on a square metre of skin.
const DENSITY: f32 = 340_000.;
/// Half the width of a common ribbon, and its hairs. One hair to a ribbon leaves
/// the head bald at this budget, and ribbons of a centimetre look like tape.
const HALF: f32 = 0.0015;
const HAIRS: f32 = 6.;
/// Joints for a metre of straight hair, and the angle that takes one more.
const JOINTS: f32 = 35.;
const BEND: f32 = 0.22;
/// Joints for a turn of a curl.
const TURN: f32 = 10.;

/// The attributes of a mesh that matter here. Everything is in metres.
pub struct Ribbons<'a> {
    pub position: &'a [[f32; 3]],
    pub normal: &'a [[f32; 3]],
    /// Across, and how far along the hair for its sway.
    pub uv: &'a [[f32; 2]],
    /// Half the thickness of the lock under the ribbon, and how long hair gets.
    pub size: &'a [[f32; 2]],
    /// The radius of a curl, and the length of a turn.
    pub curl: &'a [[f32; 2]],
    pub light: &'a [f32],
}

/// The skin of the head, with the distance to the hairline in millimetres.
pub struct Scalp<'a> {
    pub position: &'a [[f32; 3]],
    pub normal: &'a [[f32; 3]],
    pub inside: &'a [f32],
    pub index: &'a [u32],
}

#[derive(Default)]
pub struct Hair {
    pub position: Vec<f32>,
    /// Towards the tip.
    pub along: Vec<f32>,
    /// Out of the head, and a one.
    pub out: Vec<f32>,
    /// Half the width with the sign of the side, and the sway.
    pub uv: Vec<f32>,
    /// The side, and how far along the ribbon.
    pub place: Vec<f32>,
    /// Light, a number for the hairs to differ by, and their count.
    pub tone: Vec<f32>,
    pub index: Vec<u32>,
}

#[derive(Clone, Copy)]
struct Knot {
    at: Vec3,
    side: Vec3,
    up: Vec3,
    sway: f32,
    light: f32,
    /// Metres from the root of the lock.
    arc: f32,
    /// How many joints a hair needs up to here.
    joints: f32,
}

struct Lock {
    knots: Vec<Knot>,
    /// The widest half width.
    wide: f32,
    hair: f32,
    curl: Vec2,
}

/// Any good spread will do, as long as a character always gets the same hair.
/// This is PCG (pcg-random.org), as for the grass.
struct Dice(u32);

impl Dice {
    fn roll(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
        let word = ((self.0 >> ((self.0 >> 28) + 4)) ^ self.0).wrapping_mul(277_803_737);
        ((word >> 22) ^ word) as f32 / u32::MAX as f32
    }

    fn around(&mut self) -> f32 {
        self.roll() - 0.5
    }
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Through `b` at 0 and `c` at 1.
fn bend(a: Vec3, b: Vec3, c: Vec3, d: Vec3, t: f32) -> Vec3 {
    b + 0.5 * t * (c - a + t * (2. * a - 5. * b + 4. * c - d + t * (3. * (b - c) + d - a)))
}

impl Lock {
    fn all(ribbons: &Ribbons) -> Vec<Self> {
        let mut locks: Vec<Self> = Vec::new();
        for i in (0..ribbons.position.len() / 2).map(|i| 2 * i) {
            let [a, b] = [i, i + 1].map(|i| Vec3::from(ribbons.position[i]));
            let up = Vec3::from(ribbons.normal[i]) * ribbons.size[i][0];
            let knot = Knot {
                at: (a + b) * 0.5 - up,
                side: (b - a) * 0.5,
                up,
                sway: ribbons.uv[i][1],
                light: ribbons.light[i],
                arc: 0.,
                joints: 0.,
            };
            // Every lock starts over at its root.
            match locks.last_mut() {
                Some(lock) if lock.knots.last().is_some_and(|k| k.sway < knot.sway) => {
                    let last = lock.knots[lock.knots.len() - 1];
                    let arc = last.arc + last.at.distance(knot.at);
                    lock.wide = lock.wide.max(knot.side.length());
                    lock.knots.push(Knot { arc, ..knot });
                }
                _ => locks.push(Self {
                    wide: knot.side.length(),
                    knots: vec![knot],
                    hair: ribbons.size[i][1],
                    curl: ribbons.curl[i].into(),
                }),
            }
        }
        locks.retain(|lock| lock.length() > 1e-3);
        for lock in &mut locks {
            for i in 1..lock.knots.len() {
                let [a, b] = [lock.knots[i - 1], lock.knots[i]];
                let c = lock.knots[(i + 1).min(lock.knots.len() - 1)];
                let turn = (b.at - a.at).angle_between(c.at - b.at);
                let turn = if turn.is_finite() { turn } else { 0. };
                let coil = if lock.curl.x > 0. {
                    TURN / lock.curl.y
                } else {
                    JOINTS
                };
                lock.knots[i].joints = a.joints + (b.arc - a.arc) * coil + turn / BEND;
            }
        }
        locks
    }

    fn length(&self) -> f32 {
        self.knots[self.knots.len() - 1].arc
    }

    fn at(&self, arc: f32) -> Knot {
        let k = &self.knots;
        let i = k[1..k.len() - 1].partition_point(|k| k.arc <= arc);
        let [a, b, c, d] = [i.max(1) - 1, i, i + 1, (i + 2).min(k.len() - 1)].map(|i| k[i]);
        let t = ((arc - b.arc) / (c.arc - b.arc)).clamp(0., 1.);
        Knot {
            at: bend(a.at, b.at, c.at, d.at, t),
            side: b.side.lerp(c.side, t),
            up: b.up.lerp(c.up, t),
            sway: mix(b.sway, c.sway, t),
            light: mix(b.light, c.light, t),
            arc,
            joints: mix(b.joints, c.joints, t),
        }
    }

    /// The place after so many joints.
    fn arc(&self, joints: f32) -> f32 {
        let k = &self.knots;
        let i = k[1..k.len() - 1].partition_point(|k| k.joints <= joints);
        let t = (joints - k[i].joints) / (k[i + 1].joints - k[i].joints);
        mix(k[i].arc, k[i + 1].arc, t.clamp(0., 1.))
    }
}

/// One corner pair of a ribbon.
struct Joint {
    at: Vec3,
    out: Vec3,
    sway: f32,
    light: f32,
}

impl Hair {
    pub fn triangles(&self) -> usize {
        self.index.len() / 3
    }

    fn ribbon(&mut self, joints: &[Joint], half: f32, hairs: u32, seed: f32) {
        let last = joints.len() - 1;
        for (i, joint) in joints.iter().enumerate() {
            let along =
                (joints[(i + 1).min(last)].at - joints[i.max(1) - 1].at).normalize_or_zero();
            let t = i as f32 / last as f32;
            let first = self.position.len() as u32 / 3;
            for side in [-1., 1.] {
                self.position.extend(joint.at.to_array());
                self.along.extend(along.to_array());
                self.out.extend(joint.out.extend(1.).to_array());
                self.uv
                    .extend([side * half * mix(1., 0.55, t * t) - 0.01, joint.sway]);
                self.place.extend([side, t]);
                self.tone.extend([joint.light, seed, hairs as f32 / 8.]);
            }
            if i > 0 {
                let [a, b, c, d] = [first - 2, first - 1, first, first + 1];
                self.index.extend([a, c, d, d, b, a]);
            }
        }
    }

    pub fn grow(ribbons: &Ribbons, scalp: &Scalp, budget: usize) -> Self {
        let locks = Lock::all(ribbons);
        let mut hair = Self::default();
        let mut dice = Dice(4099);
        hair.scalp(&locks, scalp, &mut dice);
        hair.volume(&locks, budget, &mut dice);
        hair.spread();
        hair
    }

    /// Put the ribbons in an order in which any number of them, from the first on, is
    /// an even part of the whole: so many of every lock, and of the short hair.
    fn spread(&mut self) {
        let quads = self.index.as_chunks::<6>().0;
        let mut ribbons: Vec<_> = quads.chunk_by(|a, b| b[0] == a[1]).zip(0_u32..).collect();
        // Steps of the golden section never crowd (Knuth, The Art of Computer
        // Programming 3, 6.4).
        ribbons.sort_unstable_by_key(|&(_, i)| i.wrapping_mul(2_654_435_769));
        self.index = ribbons
            .iter()
            .flat_map(|(ribbon, _)| ribbon.as_flattened())
            .copied()
            .collect();
    }

    /// Fill and cover the locks. A lock should not be seen as such: hair also
    /// runs beside it and over its ends.
    fn volume(&mut self, locks: &[Lock], budget: usize, dice: &mut Dice) {
        let area: f32 = locks.iter().map(|l| l.length() * l.wide).sum();
        let room = budget.saturating_sub(self.triangles()) as f32;
        let whole = |lock: &Lock| lock.hair.min(lock.length());
        let cost: f32 = locks
            .iter()
            .map(|l| {
                l.length() * l.wide / area
                    * 2.
                    * (whole(l) / l.length() * l.knots[l.knots.len() - 1].joints).max(3.)
            })
            .sum();
        let count = room / cost * 0.96;
        for lock in locks {
            let share = lock.length() * lock.wide / area * count;
            let n = (share + dice.roll()) as usize;
            for _ in 0..n {
                let before = self.index.len();
                self.strand(lock, dice);
                if self.triangles() > budget {
                    self.index.truncate(before);
                    return;
                }
            }
        }
    }

    fn strand(&mut self, lock: &Lock, dice: &mut Dice) {
        let total = lock.length();
        let layered = lock.hair < 0.9 * total;
        let length =
            (lock.hair * mix(0.65, 1.3, dice.roll())).min(total * mix(0.88, 1.04, dice.roll()));
        let start = if layered {
            // Not all from one line: that is where the skin is seen.
            mix(-0.25 * length, total - 0.7 * length, dice.roll()).max(0.024 * dice.roll())
        } else {
            (0.04 * total).max(0.013) * dice.roll()
        };
        let curly = lock.curl.x > 0.;
        // Mostly on the outside, but ringlets are all through the lock.
        let angle = if curly {
            6.28
        } else {
            3.3 * mix(0.5, 1.1, dice.roll())
        } * dice.around();
        let loose = dice.roll();
        // The more of it, the further out, and the outermost is the sparsest.
        let least = if curly { 0. } else { 0.62 };
        let layer = mix(least, 1.05, dice.roll().sqrt()) + 0.45 * loose.powi(6);
        let phase = [dice.roll(), dice.roll(), dice.roll()].map(|x| x * std::f32::consts::TAU);
        let wander = 0.0016 * mix(0.4, 1., loose);
        let stray = Vec3::new(dice.around(), dice.around(), dice.around()) * 0.012 * loose.powi(4);
        let [from, to] = [start, start + length].map(|arc| lock.at(arc.clamp(0., total)).joints);
        // A curl goes on past the ends of its lock, and needs its joints there too.
        let n = if curly {
            length * TURN / lock.curl.y
        } else {
            to - from
        };
        let n = (n.ceil() as usize).max(3);
        let mut joints = Vec::with_capacity(n + 1);
        for i in 0..=n {
            let t = i as f32 / n as f32;
            // Closer together where the lock bends. Past its ends there is no lock.
            let arc = if curly || start < 0. || start + length > total {
                start + length * t
            } else {
                lock.arc(mix(from, to, t))
            };
            let t = (arc - start) / length;
            let knot = lock.at(arc.clamp(0., total));
            let half = knot.side.length();
            // A lock is a point at both ends. Hair is not, and least of all at
            // the roots, or a row of locks looks like a comb.
            let wide = lock.wide * mix(2.2, 0.42, smooth(0., 0.035, arc));
            let full = (wide / half.max(1e-5)).max(1.25);
            let rise = if layered {
                mix(0.72, 1.08, smooth(0., 0.8, t))
            } else {
                1.
            };
            let turn = angle + 0.25 * (phase[0] + 3. * t).sin();
            let r = layer * rise;
            let side = knot.side / half.max(1e-6);
            let up = knot.up.normalize_or_zero();
            let mut at = knot.at + knot.side * (turn.sin() * r * full) + knot.up * (turn.cos() * r);
            at += side * (wander * (phase[1] + 6. * t).sin() * (0.3 + t));
            at += up * (0.6 * wander * (phase[2] + 4.6 * t).sin() * t);
            at += stray * t * t;
            if arc > total {
                at += (knot.at - lock.at(total - 0.004).at).normalize_or_zero() * (arc - total);
            }
            if lock.curl.x > 0. {
                let a = phase[0] + std::f32::consts::TAU * length * t / lock.curl.y;
                let run = (lock.at((arc + 0.002).min(total)).at
                    - lock.at((arc - 0.002).max(0.)).at)
                    .normalize_or_zero();
                let b = run.cross(side).normalize_or_zero();
                let r = lock.curl.x * mix(0.7, 1.3, loose) * smooth(0., 0.15, t);
                at += side * (a.cos() * r) + b * (a.sin() * r);
            }
            let round = (side * turn.sin() + up * turn.cos()).normalize_or_zero();
            joints.push(Joint {
                at,
                out: (round * 0.55 + up).normalize_or_zero(),
                sway: knot.sway,
                light: knot.light
                    * if lock.curl.x > 0. {
                        mix(0.3, 1.3, t)
                    } else {
                        mix(0.35, 1., smooth(0.55, 1.05, layer * rise))
                    },
            });
        }
        // A few wide ribbons give it body, and many narrow ones single hairs.
        let wide = if curly {
            1.
        } else {
            mix(0.45, 2.4, dice.roll().powi(2))
        };
        let half = if curly { 0.45 * lock.curl.x } else { HALF } * wide;
        self.ribbon(&joints, half, (HAIRS * wide).ceil() as u32, dice.roll());
    }

    /// Short hair that grows from the skin: thin at the hairline, and lying the
    /// way of the locks nearby. It also covers the skin between them.
    fn scalp(&mut self, locks: &[Lock], scalp: &Scalp, dice: &mut Dice) {
        // Where hair is, and which way it runs.
        let flow: Vec<(Vec3, Vec3, Vec3, f32)> = locks
            .iter()
            .flat_map(|lock| {
                let n = (lock.length() / 0.008).ceil().max(2.) as usize;
                (0..n).map(move |i| {
                    let arc = lock.length() * i as f32 / n as f32;
                    let [a, b] = [arc, arc + 0.003].map(|arc| lock.at(arc));
                    (
                        a.at,
                        (b.at - a.at).normalize_or_zero(),
                        a.up,
                        a.side.length(),
                    )
                })
            })
            .collect();
        // At every corner of the skin: the way of the hair, how far it is to the
        // side, and how high above.
        let corners: Vec<(Vec3, f32, f32)> = (0..scalp.position.len())
            .map(|i| {
                if scalp.inside[i] < REACH {
                    return (Vec3::ZERO, 1., 0.);
                }
                let [root, out] = [scalp.position[i], scalp.normal[i]].map(Vec3::from);
                let (mut way, mut near, mut above) = (Vec3::ZERO, f32::MAX, 0.);
                for &(at, run, up, wide) in &flow {
                    let gap = at.distance(root) - wide;
                    if gap < 0.03 {
                        way += run * (0.004 + gap.max(0.)).powi(-2);
                    }
                    if gap < near {
                        (near, above) = (gap, (at - root).dot(out) + up.length());
                    }
                }
                (way.normalize_or_zero(), near, above)
            })
            .collect();
        for face in scalp.index.as_chunks::<3>().0 {
            let face = face.map(|i| i as usize);
            if face.iter().any(|&i| scalp.inside[i] < REACH) {
                continue;
            }
            let [a, b, c] = face.map(|i| Vec3::from(scalp.position[i]));
            let area = (b - a).cross(c - a).length() * 0.5;
            let n = (area * DENSITY + dice.roll()) as usize;
            for _ in 0..n {
                let u = 1. - dice.roll().sqrt();
                let v = dice.roll() * (1. - u);
                let w = [u, v, 1. - u - v];
                let blend =
                    |of: &dyn Fn(usize) -> f32| -> f32 { (0..3).map(|k| of(face[k]) * w[k]).sum() };
                let point = |of: &dyn Fn(usize) -> Vec3| -> Vec3 {
                    (0..3).map(|k| of(face[k]) * w[k]).sum()
                };
                let inside = blend(&|i| scalp.inside[i]);
                let near = blend(&|i| corners[i].1);
                let above = blend(&|i| corners[i].2);
                let root = point(&|i| scalp.position[i].into());
                // Thin at the hairline, not on shaved skin, and rarely where
                // nobody will see it. A fade is for the sides: over the forehead
                // the hair begins at the hairline.
                let shaved = mix(0.014, 0.05, smooth(0.03, 0.07, root.z));
                let under = inside > 16. && near < 0.004;
                if dice.roll() > smooth(-3., 9., inside + 5. * dice.around())
                    || dice.roll() < smooth(0.004, shaved, near)
                    || (under && dice.roll() < if above > 0.006 { 0.95 } else { 0.6 })
                {
                    continue;
                }
                let out = point(&|i| scalp.normal[i].into()).normalize_or_zero();
                let mut way = point(&|i| corners[i].0);
                way = (way - out * way.dot(out)).normalize_or_zero();
                let side = out.cross(way);
                way = (way + side * 0.9 * dice.around()).normalize_or_zero();
                let length =
                    mix(0.35, 1., smooth(-2., 14., inside)) * mix(0.6, 1.3, dice.roll()) * 0.02;
                let lift = 0.0025 * mix(0.4, 1.3, dice.roll());
                let curve = 0.06 * dice.around();
                let light = 0.2 * mix(0.6, 1.2, dice.roll());
                let joints: Vec<_> = (0..=3)
                    .map(|i| {
                        let t = i as f32 / 3.;
                        let s = length * t;
                        // The head falls away under it.
                        let up = lift * (2. * t - t * t) - s * s / 0.2 - 0.0004;
                        Joint {
                            at: root + way * s + out * up + side * (curve * s * t),
                            out,
                            sway: 0.,
                            light: light * mix(0.7, 1., t),
                        }
                    })
                    .collect();
                let fine = inside < 7. * dice.roll() + 3.;
                let (half, hairs) = if fine { (0.00025, 1) } else { (0.0006, 3) };
                self.ribbon(&joints, half, hairs, dice.roll());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Locks that lie on a flat piece of skin, five centimetres wide. Its hairline
    /// is at the front edge.
    fn grow(locks: usize, curl: [f32; 2], budget: usize) -> Hair {
        let (mut position, mut uv) = (vec![], vec![]);
        for lock in 0..locks {
            for ring in 0..5 {
                let v = ring as f32 / 4.;
                for side in [-1., 1.] {
                    let x = 0.01 * lock as f32 + 0.005 * side;
                    position.push([x, 0.006 + 0.004 * v, 0.1 * v]);
                    uv.push([side, v]);
                }
            }
        }
        let count = position.len();
        Hair::grow(
            &Ribbons {
                position: &position,
                normal: &vec![[0., 1., 0.]; count],
                uv: &uv,
                size: &vec![[0.004, 0.05]; count],
                curl: &vec![curl; count],
                light: &vec![0.2; count],
            },
            &Scalp {
                position: &[
                    [0., 0., 0.],
                    [0.05, 0., 0.],
                    [0., 0., 0.05],
                    [0.05, 0., 0.05],
                ],
                normal: &[[0., 1., 0.]; 4],
                inside: &[-5., -5., 45., 45.],
                index: &[0, 2, 1, 1, 2, 3],
            },
            budget,
        )
    }

    #[test]
    fn hair_fills_its_budget_and_no_more() {
        for curl in [[0., 1.], [0.004, 0.009]] {
            let hair = grow(5, curl, 20_000);
            assert!((15_000..=20_000).contains(&hair.triangles()));
            let corners = hair.position.len() / 3;
            assert!(hair.index.iter().all(|&i| (i as usize) < corners));
            for (values, size) in [
                (&hair.position, 3),
                (&hair.along, 3),
                (&hair.out, 4),
                (&hair.uv, 2),
                (&hair.place, 2),
                (&hair.tone, 3),
            ] {
                assert_eq!(values.len(), corners * size);
                assert!(values.iter().all(|x| x.is_finite()));
            }
        }
    }

    #[test]
    fn a_part_of_the_hair_is_an_even_part() {
        let hair = grow(5, [0., 1.], 20_000);
        // How many triangles are on each lock.
        let on = |index: &[u32]| {
            index.as_chunks::<3>().0.iter().fold([0.; 5], |mut on, t| {
                let x = hair.position[3 * t[0] as usize];
                on[((x + 0.005) / 0.01).clamp(0., 4.) as usize] += 1.;
                on
            })
        };
        let all = on(&hair.index);
        for part in [0.08, 0.3, 0.7] {
            let some = on(&hair.index[..(hair.index.len() as f32 * part) as usize]);
            for (some, all) in some.iter().zip(all) {
                assert!((some / all / part - 1.).abs() < 0.25, "{some} of {all}");
            }
        }
        // And nothing else has changed.
        let mut corners = hair.index.clone();
        corners.sort_unstable();
        corners.dedup();
        assert_eq!(corners.len(), hair.position.len() / 3);
    }

    #[test]
    fn hair_stays_with_its_locks() {
        let hair = grow(5, [0., 1.], 20_000);
        for at in hair.position.as_chunks::<3>().0 {
            assert!((-0.03..0.08).contains(&at[0]), "{at:?}");
            assert!((-0.01..0.03).contains(&at[1]), "{at:?}");
            assert!((-0.03..0.13).contains(&at[2]), "{at:?}");
        }
    }

    #[test]
    fn a_character_always_has_the_same_hair() {
        let [a, b] = [0; 2].map(|_| grow(5, [0., 1.], 9_000));
        assert_eq!(a.position, b.position);
        assert_eq!(a.index, b.index);
    }

    #[test]
    fn nothing_grows_without_locks_or_room() {
        assert_eq!(grow(0, [0., 1.], 9_000).triangles(), 0);
        let bare = grow(5, [0., 1.], 0).triangles();
        assert!(bare < 9_000, "{bare}");
    }

    #[test]
    fn what_shadows_share_needs_no_camera() {
        // The engine's shadow pass has only `u.model` and `u.custom`.
        let shared = include_str!("render/avatar/deform.wgsl");
        assert!(!shared.contains("u.view"));
    }
}
