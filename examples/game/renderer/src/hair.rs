//! A head of hair, grown from the few ribbons that run down its locks
//! (vesper/fibre.mjs). A model holds a ribbon of some twenty points for each
//! lock. Baking the hair itself would take a hundred times the download.
//!
//! What grows is again made of ribbons, but only two millimetres wide, each with
//! a few hairs that shade.wgsl draws. All corners lie on the middle line of the
//! ribbon. deform.wgsl moves them apart, across the view, so it has its full
//! width from everywhere.
use glam::{Quat, Vec2, Vec3};

pub mod beard;
pub mod roots;

/// Where the first hairs are, in millimetres from the hairline.
const REACH: f32 = -9.;
/// Places on a square metre of skin where a few hairs can grow.
const DENSITY: f32 = 340_000.;
/// How far from a lock its hair can have its roots. A bun is farther than that from the skin.
const ROOTS: f32 = 0.03;
/// Half the width of a common ribbon, and its hairs. One hair to a ribbon leaves
/// the head bald at this budget, and ribbons of a centimetre look like tape.
const HALF: f32 = 0.0013;
const HAIRS: f32 = 7.;
/// A ribbon with so many has nothing between them (shade.wgsl).
const SOLID: u32 = 16;
/// Where the middle of a ribbon is across it. And where it is if that is inside a flat lock: with
/// few hairs all ribbons get wider (grown.wgsl), and this one would come out at the sides.
const MIDDLE: f32 = -0.01;
const FLAT: f32 = -1.;
/// Half the width of a lock for each solid ribbon inside it. With more of them there is no
/// budget left in a bun for its hairs.
const CORES: f32 = 0.0015;
/// One in so many ribbons casts the shadow of all, and is so much wider: 3.5 times
/// (`Avatar::show`), but less than half of a ribbon is hair.
const CASTS: usize = 8;
const WIDER: f32 = 1.4;
/// How far behind the hairline long hair grows from everywhere, in millimetres.
const EDGE: f32 = 18.;
/// A lock that begins this close to where others end begins at a tie.
const TIE: f32 = 0.05;
/// How many places in the skin a hair can choose from.
const TRIES: usize = 24;
/// Joints for a metre of straight hair, and the angle that takes one more.
const JOINTS: f32 = 90.;
const BEND: f32 = 0.16;
/// From this place in a ribbon to 1 its hairs end, and over how many metres of long hair,
/// which is cut straight.
const ENDS: f32 = 0.36;
const CUT: f32 = 0.04;
/// Along how many metres of a ribbon its hairs begin, and at most along what part of it.
const BEGIN: [f32; 2] = [0.014, 0.12];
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

/// What holds the hair.
#[derive(Clone, Copy, PartialEq)]
pub enum Style {
    /// Nothing: it ends in the air.
    Cut,
    /// The same, but each lock closes to a point.
    Spikes,
    /// Most of it runs from the skin to a tie. What begins there is a bun, a tail or a plait.
    Tied,
    /// Only what begins at a tie.
    Tail,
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
    /// Joints for a metre of its hair where it is straight.
    coil: f32,
    style: Style,
    /// Of a bun or a tail: it begins at the tie, and not in the skin.
    loose: bool,
    /// Not tied with the others, but one of a few strands beside the face.
    few: bool,
    /// It ends at the nape, and lies on it.
    nape: bool,
    /// From where to where it is behind the hairline. Its inside must not be seen, and at
    /// the hairline there is nothing to hide it.
    deep: [f32; 2],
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
                    lock.wide = lock.wide.max(knot.side.length());
                    lock.knots.push(knot);
                }
                _ => {
                    let [curl, turn] = ribbons.curl[i];
                    locks.push(Self {
                        wide: knot.side.length(),
                        knots: vec![knot],
                        hair: ribbons.size[i][1],
                        curl: Vec2::new(curl, turn),
                        coil: if curl > 0. { TURN / turn } else { JOINTS },
                        style: Style::Cut,
                        loose: false,
                        few: false,
                        nape: false,
                        deep: [0.; 2],
                    });
                }
            }
        }
        for lock in &mut locks {
            lock.measure();
        }
        locks.retain(|lock| lock.length() > 1e-3);
        locks
    }

    fn measure(&mut self) {
        let k = &mut self.knots;
        for i in 1..k.len() {
            let [a, b] = [k[i - 1], k[i]];
            let c = k[(i + 1).min(k.len() - 1)];
            let turn = (b.at - a.at).angle_between(c.at - b.at);
            let turn = if turn.is_finite() { turn } else { 0. };
            let run = a.at.distance(b.at);
            k[i].arc = a.arc + run;
            k[i].joints = a.joints + run * self.coil + turn / BEND;
        }
    }

    /// Which part of the hair it is, from where the other locks end.
    fn tell(&mut self, style: Style, ends: &[Vec3], roots: &[Root]) {
        self.style = style;
        let [first, last] = [0., self.length()].map(|arc| self.at(arc).at);
        let ending = |at: Vec3| ends.iter().filter(move |end| end.distance(at) < TIE);
        let skin = closest(roots, first).map_or(f32::MAX, |root| root.at.distance(first));
        self.loose = style == Style::Tail
            || self.is_tied() && (ending(first).count() > 4 || skin > ROOTS + self.wide);
        if !self.is_tied() || self.loose {
            return;
        }
        let tied = |at: Vec3| ending(at).count() >= ends.len() / 8;
        let apart = !tied(last);
        self.few = apart && last.y < first.y - 0.03;
        let far = |end: &Vec3| end.distance_squared(last);
        let near = ends.iter().copied().filter(|end| tied(*end));
        if let (false, Some(tie)) = (self.few, near.min_by(|a, b| far(a).total_cmp(&far(b)))) {
            let all = ending(tie);
            self.gather(all.clone().sum::<Vec3>() / all.count() as f32, apart, roots);
        }
    }

    /// Go all the way to the middle of the tie. In the pit a lock may end beside it, or
    /// `apart` from it under other hair. Single hairs would not hide that.
    fn gather(&mut self, tie: Vec3, apart: bool, roots: &[Root]) {
        let total = self.length();
        let center = roots.iter().map(|root| root.at).sum::<Vec3>() / roots.len() as f32;
        // And a little out of the head there, into what it is tied to.
        let tie = tie + (tie - center).normalize() * 0.008;
        let short = tie - self.at(total).at;
        let from = self.at(0.).at - center;
        let to = tie - center;
        let was: Vec<Vec3> = self.knots.iter().map(|knot| knot.at).collect();
        for knot in &mut self.knots {
            let t = knot.arc / total;
            if apart {
                // Around the head, once it has left the hairline the way it did.
                let turn = Quat::from_rotation_arc(from.normalize(), to.normalize());
                let way = Quat::IDENTITY.slerp(turn, t) * from.normalize();
                let around = center + way * mix(from.length(), to.length(), t);
                knot.at = knot.at.lerp(around, smooth(0., 0.7, t));
            } else {
                knot.at += short * smooth(0.6, 1., t);
            }
        }
        if apart {
            for i in 0..was.len() {
                let [a, b] = [i.max(1) - 1, (i + 1).min(was.len() - 1)];
                let turn = |of: &dyn Fn(usize) -> Vec3| (of(b) - of(a)).normalize_or_zero();
                let turn = Quat::from_rotation_arc(turn(&|i| was[i]), turn(&|i| self.knots[i].at));
                self.knots[i].side = turn * self.knots[i].side;
                self.knots[i].up = turn * self.knots[i].up;
            }
        }
        self.measure();
    }

    /// Lay it on the skin where it begins, if it is tied, and where it ends, if it hangs
    /// down to the nape. The locks of the pit are thick there, and end in the air.
    fn settle(&mut self, roots: &[Root]) {
        let total = self.length();
        let [end, before] = [0., 0.02].map(|back| self.at(total - back).at);
        if self.few {
            // It falls from the hair above the temple, not in an arc before the forehead.
            let begins = self.knots.iter().rposition(|knot| {
                let near = |root: &Root| root.inside > 2. && root.at.distance(knot.at) < ROOTS;
                roots.iter().any(near)
            });
            let most = self.knots.len().saturating_sub(4);
            self.knots.drain(..begins.unwrap_or(0).min(most));
            // Where a clip of the pit held it there is a corner.
            for _ in 0..8 {
                for i in 1..self.knots.len() - 1 {
                    let middle = (self.knots[i - 1].at + self.knots[i + 1].at) * 0.5;
                    self.knots[i].at = self.knots[i].at.lerp(middle, 0.7);
                }
            }
            (self.knots[0].arc, self.knots[0].joints) = (0., 0.);
            self.measure();
            return;
        }
        if self.loose && self.style == Style::Tied {
            // The hair under it lies closer than in the pit, and it has to sit on that.
            if let Some(root) = closest(roots, self.knots[0].at) {
                let down = root.out * 0.011;
                self.knots.iter_mut().for_each(|knot| knot.at -= down);
            }
        }
        let tied = self.is_tied();
        if !tied && self.curl.x == 0. {
            self.unhook();
        }
        self.nape = !tied
            && self.curl.x == 0.
            && end.y < before.y
            && closest(roots, end).is_some_and(|root| root.at.distance(end) < 0.035);
        if self.loose || !(tied || self.nape) {
            return;
        }
        let was: Vec<Vec3> = self.knots.iter().map(|knot| knot.at).collect();
        self.lay(&was, roots);
        // The locks of the pit turn to the tie at the last moment. What is pulled goes there
        // by the shortest way that the head allows.
        for _ in 0..if tied { 12 } else { 0 } {
            for i in 1..self.knots.len() - 1 {
                let middle = (self.knots[i - 1].at + self.knots[i + 1].at) * 0.5;
                let near = smooth(0.1, 0.5, self.knots[i].arc / self.length());
                self.knots[i].at = self.knots[i].at.lerp(middle, 0.7 * near);
            }
            self.lay(&was, roots);
        }
        let total = self.length();
        for knot in &mut self.knots {
            let far = if tied { knot.arc } else { total - knot.arc };
            knot.up *= mix(0.3, 1., smooth(0., 0.05, far));
        }
    }

    /// The ends of a lock turn under in the pit, where that makes it look thick. A few hairs
    /// that do so are a loop.
    fn unhook(&mut self) {
        let from = 0.5 * self.length();
        let was: Vec<Vec3> = self.knots.iter().map(|knot| knot.at).collect();
        for i in 2..was.len() {
            if self.knots[i].arc > from {
                let run = was[i] - was[i - 1];
                let last = (self.knots[i - 1].at - self.knots[i - 2].at).normalize_or_zero();
                let way = last.lerp(run.normalize_or_zero(), 0.6).normalize_or_zero();
                self.knots[i].at = self.knots[i - 1].at + way * run.length();
            }
        }
        self.measure();
    }

    /// Down to the skin, and out of it again where it was not under it before.
    fn lay(&mut self, was: &[Vec3], roots: &[Root]) {
        let (tied, total) = (self.is_tied(), self.length());
        for (knot, was) in self.knots.iter_mut().zip(was) {
            // A few of them show where the skin is.
            let Some(root) = closest(roots.iter().step_by(24), knot.at) else {
                return;
            };
            let far = if tied { knot.arc } else { total - knot.arc };
            let off = knot.at - root.at;
            let (least, most, lets_go) = if tied {
                let most = 0.002 + 0.13 * far;
                let least = (*was - root.at).dot(root.out).min(0.002).min(most);
                (least, most, ROOTS)
            } else {
                (f32::MIN, 0.002 + 0.2 * far, 0.045)
            };
            // Not at once, or the lock has a corner there.
            let high = off.dot(root.out);
            let hold = 1. - smooth(0.4 * lets_go, lets_go, high);
            knot.at -= root.out * (high - high.clamp(least, most)) * hold;
        }
        self.measure();
    }

    fn length(&self) -> f32 {
        self.knots[self.knots.len() - 1].arc
    }

    /// Its hair is shorter than the lock, and begins all along it.
    fn layered(&self) -> bool {
        self.hair < 0.9 * self.length()
    }

    /// It hangs, and is straight.
    fn long(&self) -> bool {
        !self.is_tied() && self.hair.min(self.length()) > 0.15
    }

    /// Combed to a tie, or away from it.
    fn is_tied(&self) -> bool {
        matches!(self.style, Style::Tied | Style::Tail)
    }

    /// A tail or a plait, and not a bun.
    fn hangs(&self) -> bool {
        self.loose && self.at(self.length()).at.y < self.at(0.).at.y - 0.1
    }

    /// 1 for hair that is cut, and 0 for hair that is tied and lies closer.
    fn free(&self) -> f32 {
        f32::from(self.style == Style::Cut || self.few)
    }

    /// Its part of all the hair.
    fn share(&self) -> f32 {
        let wide = if self.few { 0.004 } else { self.wide };
        // Nothing else covers the inside of a bun, and it is next to the light.
        let bun = self.loose && !self.hangs();
        self.length() * wide * if bun { 2.5 } else { 1. }
    }

    /// Where a hair of it begins.
    fn start(&self, part: Part, dice: &mut Dice) -> f32 {
        let total = self.length();
        match part {
            // Not all from one line: that is where the skin is seen.
            Part::Wisp if self.layered() && !self.few => {
                mix(-0.25 * self.hair, total - 0.7 * self.hair, dice.roll())
            }
            Part::Wisp => {
                let most = if self.loose { 0. } else { 0.1 * total };
                // A lock of a crop is shorter than that.
                mix(-0.008, most.max(0.013).min(0.3 * total), dice.roll())
            }
            // One that begins before the hairline would hang in the air.
            Part::Stray => mix(self.deep[0], self.deep[1].min(0.8 * total), dice.roll()),
            Part::Core if self.loose => 0.,
            // Not all from one place, or the hair has an edge there.
            Part::Core => {
                let [first, last] = self.deep;
                first + (0.2 * (last - first)).min(0.03) * dice.roll()
            }
        }
    }

    /// How far along it a hair of it goes on from its start.
    fn reach(&self, part: Part, start: f32, dice: &mut Dice) -> f32 {
        let total = self.length();
        match part {
            // All of it goes as far as the tie, or what is tied there hangs in the air.
            Part::Wisp | Part::Core if self.is_tied() && !self.loose && !self.few => {
                total * mix(0.94, 1., dice.roll()) - start
            }
            Part::Wisp => {
                let most = if self.few {
                    mix(0.45, 1.04, dice.roll())
                } else if self.layered() {
                    1.04
                } else {
                    mix(0.88, 1.04, dice.roll())
                };
                (self.hair * mix(0.65, 1.3, dice.roll())).min(total * most - start)
            }
            Part::Stray => mix(0.015, 0.07, dice.roll()).min(total),
            Part::Core => {
                let most = match self.style {
                    _ if self.loose => 0.95,
                    // Not all at one height, or it is a curtain.
                    _ if self.long() => mix(0.7, 1., dice.roll()),
                    Style::Spikes => 0.6,
                    _ => mix(0.6, 0.85, dice.roll()),
                };
                // A fringe is before the hairline, and has to be dense all the same.
                let last = if self.long() { total } else { self.deep[1] };
                (last - start) * most
            }
        }
    }

    /// The place in the skin for a hair that begins there. Most locks begin at the hairline
    /// or before it, and all their hairs would come out of its very edge. So look from
    /// somewhat farther along the lock, and only at some of the places.
    fn root<'a>(&self, start: f32, roots: &[&'a Root], dice: &mut Dice) -> Option<&'a Root> {
        let from = if self.few {
            self.above()
        } else {
            self.at(start.max(0.) + 0.035 * dice.roll()).at
        };
        let some: Vec<&Root> = (0..TRIES.min(roots.len()))
            .map(|_| roots[(dice.roll() * 0.9999 * roots.len() as f32) as usize])
            .collect();
        closest(some, from)
    }

    /// Where a strand beside the face has its roots.
    fn above(&self) -> Vec3 {
        self.at(0.).at + Vec3::Y * 0.055
    }

    /// Half the width of a ribbon in it, and its hairs. A few wide ribbons give it body, and
    /// many narrow ones single hairs. At the hairline there are only those, and also in a
    /// lock that is thin itself.
    fn ribbon(&self, part: Part, inside: f32, dice: &mut Dice) -> (f32, u32) {
        // A thin lock is a few hairs, not a few ribbons.
        let edge = mix(0.15, 1., smooth(4., 28., inside)) * (self.wide / 0.006).min(1.);
        let wide = mix(0.45, 1.7, dice.roll().powi(2)) * edge;
        match part {
            Part::Wisp if self.curl.x > 0. => (0.45 * self.curl.x, HAIRS as u32),
            // Where hair is pulled away from the skin, two to a ribbon run side by side, and
            // three look like one that is thick.
            Part::Wisp if self.few || self.is_tied() && inside < 4. + 12. * dice.roll() => {
                (0.00015, 1)
            }
            Part::Wisp if self.is_tied() && HAIRS * wide < 3. => (HALF * 2. / HAIRS, 3),
            Part::Wisp => (HALF * wide, (HAIRS * wide).ceil() as u32),
            Part::Stray => (0.00013, 1),
            // They turn to the eye, and must not come out at the side of a flat lock.
            Part::Core => {
                // The sky shines through a head of curls where they are apart.
                let (part, thick) = if self.curl.x > 0. {
                    (0.65, 0.85)
                } else if self.loose {
                    (0.35, 0.58)
                } else {
                    (0.2, 0.58)
                };
                let depth = self.knots.iter().map(|knot| knot.up.length());
                let most = thick * depth.fold(0., f32::max);
                ((part * self.wide).min(most), SOLID)
            }
        }
    }

    /// How far it is, squared.
    fn far(&self, p: Vec3) -> f32 {
        let far = self.knots.iter().map(|knot| knot.at.distance_squared(p));
        far.fold(f32::MAX, f32::min)
    }

    /// The closest place along it.
    fn beside(&self, p: Vec3) -> f32 {
        let far = |knot: &&Knot| knot.at.distance_squared(p);
        let near = self.knots.iter().min_by(|a, b| far(a).total_cmp(&far(b)));
        let knot = near.unwrap_or(&self.knots[0]);
        let run = self.at(knot.arc + 0.002).at - self.at(knot.arc - 0.002).at;
        knot.arc + (p - knot.at).dot(run.normalize_or_zero())
    }

    fn reaches(&self, root: Vec3) -> bool {
        self.far(root).sqrt() < ROOTS + self.wide
    }

    /// Past its ends a lock goes straight on.
    fn at(&self, arc: f32) -> Knot {
        let k = &self.knots;
        let inside = arc.clamp(0., self.length());
        let past = arc - inside;
        let arc = inside;
        let i = k[1..k.len() - 1].partition_point(|k| k.arc <= arc);
        let [a, b, c, d] = [i.max(1) - 1, i, i + 1, (i + 2).min(k.len() - 1)].map(|i| k[i]);
        let t = ((arc - b.arc) / (c.arc - b.arc)).clamp(0., 1.);
        Knot {
            at: bend(a.at, b.at, c.at, d.at, t) + (c.at - b.at).normalize_or_zero() * past,
            side: b.side.lerp(c.side, t),
            up: b.up.lerp(c.up, t),
            sway: mix(b.sway, c.sway, t),
            light: mix(b.light, c.light, t),
            arc,
            joints: mix(b.joints, c.joints, t) + past * self.coil,
        }
    }

    /// The place after so many joints.
    fn arc(&self, joints: f32) -> f32 {
        let k = &self.knots;
        let i = k[1..k.len() - 1].partition_point(|k| k.joints <= joints);
        let inside = joints.clamp(0., k[k.len() - 1].joints);
        let t = (inside - k[i].joints) / (k[i + 1].joints - k[i].joints);
        mix(k[i].arc, k[i + 1].arc, t) + (joints - inside) / self.coil
    }
}

/// What a ribbon is for.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    /// Some hairs of a wisp.
    Wisp,
    /// A single hair that has come loose, and is seen against what is behind it.
    Stray,
    /// The dark inside of a lock, as wide as that. Without it one sees through the hair.
    Core,
}

/// One corner pair of a ribbon.
struct Joint {
    at: Vec3,
    out: Vec3,
    sway: f32,
    light: f32,
    /// The hairs of a ribbon begin one by one from 0 to .2, and end from `ENDS` to 1
    /// (shade.wgsl). What has its root in the skin begins at .2.
    place: f32,
}

impl Hair {
    pub fn triangles(&self) -> usize {
        self.index.len() / 3
    }

    fn truncate(&mut self, (corners, index): (usize, usize)) {
        self.index.truncate(index);
        for (values, size) in [
            (&mut self.position, 3),
            (&mut self.along, 3),
            (&mut self.out, 4),
            (&mut self.uv, 2),
            (&mut self.place, 2),
            (&mut self.tone, 3),
        ] {
            values.truncate(corners * size);
        }
    }

    fn ribbon(&mut self, joints: &[Joint], half: f32, hairs: u32, seed: f32) {
        let last = joints.len() - 1;
        for (i, joint) in joints.iter().enumerate() {
            let run = (joints[(i + 1).min(last)].at - joints[i.max(1) - 1].at).normalize_or_zero();
            let first = self.position.len() as u32 / 3;
            // The fewer of its hairs are left, the narrower, and so is its shadow.
            let half = half * mix(1., 0.3, smooth(ENDS, 1., joint.place));
            for side in [-1., 1.] {
                self.position.extend(joint.at.to_array());
                self.along.extend(run.to_array());
                self.out.extend(joint.out.extend(1.).to_array());
                self.uv.extend([side * half + MIDDLE, joint.sway]);
                self.place.extend([side, joint.place]);
                self.tone.extend([joint.light, seed, hairs as f32 / 8.]);
            }
            if i > 0 {
                let [a, b, c, d] = [first - 2, first - 1, first, first + 1];
                self.index.extend([a, c, d, d, b, a]);
            }
        }
    }

    pub fn grow(ribbons: &Ribbons, scalp: &Scalp, style: Style, budget: usize) -> Self {
        let mut locks = Lock::all(ribbons);
        let mut hair = Self::default();
        if locks.is_empty() {
            return hair;
        }
        let mut dice = Dice(4099);
        let roots = scalp.roots(
            &locks,
            matches!(style, Style::Cut | Style::Spikes),
            &mut dice,
        );
        let ends: Vec<_> = locks.iter().map(|lock| lock.at(lock.length()).at).collect();
        for lock in &mut locks {
            lock.tell(style, &ends, &roots);
            lock.settle(&roots);
        }
        locks.retain(|lock| {
            let [first, last] = [0., lock.length()].map(|arc| lock.at(arc).at);
            // The braid around a bun is a ring as thin as a finger. Seen from its end it
            // is a stub. And what is left of the strands before the ear is none.
            let ring = lock.loose && first.distance(last) < 0.01;
            !ring && (!lock.few || lock.length() > 0.06)
        });
        if style != Style::Tail {
            for root in &roots {
                hair.short(root, style, &mut dice);
                // Pulled back, it leaves its edge to the short hair alone.
                if style == Style::Tied && root.inside < 20. {
                    hair.short(root, style, &mut dice);
                }
            }
        }
        hair.volume(&mut locks, &roots, budget, &mut dice);
        hair.spread();
        hair
    }

    /// Put the ribbons in an order in which any number of them, from the first on, is
    /// an even part of the whole: so many of every lock, and of the short hair. Only what is
    /// solid comes earlier where it is few triangles: a fifth of big curls with a fifth of
    /// that has holes.
    fn spread(&mut self) {
        let quads = self.index.as_chunks::<6>().0;
        let solid = quads.iter().filter(|quad| self.is_solid(quad[0])).count();
        let sooner = (4. * solid as f64 / quads.len() as f64).clamp(0.15, 1.);
        let mut ribbons: Vec<_> = quads.chunk_by(|a, b| b[0] == a[1]).zip(0_u32..).collect();
        // Steps of the golden section never crowd (Knuth, The Art of Computer
        // Programming 3, 6.4).
        ribbons.sort_unstable_by_key(|&(ribbon, i)| {
            let at = i.wrapping_mul(2_654_435_769);
            if self.is_solid(ribbon[0][0]) {
                (f64::from(at) * sooner) as u32
            } else {
                at
            }
        });
        self.index = ribbons
            .iter()
            .flat_map(|(ribbon, _)| ribbon.as_flattened())
            .copied()
            .collect();
    }

    /// Whether a corner is one of the inside of a lock.
    fn is_solid(&self, corner: u32) -> bool {
        self.tone[3 * corner as usize + 2] * 8. >= SOLID as f32
    }

    /// As many of its ribbons from the first on as have that share of the triangles, and none of
    /// the corners of the others.
    pub fn part(&self, share: f64) -> Self {
        let quads = self.index.as_chunks::<6>().0;
        let most = (quads.len() as f64 * share) as usize;
        let mut some = Self::default();
        let mut drawn = 0;
        for ribbon in quads.chunk_by(|a, b| b[0] == a[1]) {
            drawn += ribbon.len();
            if drawn > most {
                break;
            }
            // The corners of a ribbon are beside each other.
            let first = ribbon[0][0];
            let corners = 2 * ribbon.len() + 2;
            let moved = some.position.len() as u32 / 3;
            let of = |size| size * first as usize..size * (first as usize + corners);
            some.position.extend(&self.position[of(3)]);
            some.along.extend(&self.along[of(3)]);
            some.out.extend(&self.out[of(4)]);
            some.uv.extend(&self.uv[of(2)]);
            some.place.extend(&self.place[of(2)]);
            some.tone.extend(&self.tone[of(3)]);
            let index = ribbon.as_flattened().iter();
            some.index.extend(index.map(|i| i - first + moved));
        }
        some
    }

    /// What casts its shadow: the inside of the locks, and some of the other ribbons, all
    /// with half of their joints. No single hair casts one.
    pub fn coarse(&self) -> Self {
        let quads = self.index.as_chunks::<6>().0;
        let hairs = |ribbon: &[[u32; 6]]| 8. * self.tone[3 * ribbon[0][0] as usize + 2];
        let mut some = Self::default();
        for (n, ribbon) in quads.chunk_by(|a, b| b[0] == a[1]).enumerate() {
            let solid = self.is_solid(ribbon[0][0]);
            if !solid && (n % CASTS > 0 || hairs(ribbon) < 3.5) {
                continue;
            }
            let wider = if solid { 1. } else { WIDER };
            // From where most of its hairs have begun up to where most have ended.
            let place = |quad: &[u32; 6]| self.place[2 * quad[1] as usize + 1];
            let begin = ribbon
                .iter()
                .position(|quad| place(quad) > 0.1)
                .unwrap_or(0);
            // The left corner of each joint. The right one is the next.
            let last = ribbon.iter().position(|quad| place(quad) > 0.75);
            let last = last.unwrap_or(ribbon.len()).max(begin + 1);
            let left = |i: usize| {
                if i < last {
                    ribbon[i][0]
                } else {
                    ribbon[last - 1][1]
                }
            };
            for i in (begin..last).step_by(2).chain([last]) {
                let first = some.position.len() as u32 / 3;
                for corner in [left(i), left(i) + 1].map(|corner| corner as usize) {
                    let [x, sway] = [self.uv[2 * corner], self.uv[2 * corner + 1]];
                    let middle = if x < 0.5 * FLAT { FLAT } else { MIDDLE };
                    some.position.extend(&self.position[3 * corner..][..3]);
                    some.along.extend(&self.along[3 * corner..][..3]);
                    some.out.extend(&self.out[4 * corner..][..4]);
                    some.uv.extend([(x - middle) * wider + MIDDLE, sway]);
                    some.place.extend(&self.place[2 * corner..][..2]);
                    some.tone.extend(&self.tone[3 * corner..][..3]);
                }
                if i > begin {
                    let [a, b, c, d] = [first - 2, first - 1, first, first + 1];
                    some.index.extend([a, c, d, d, b, a]);
                }
            }
        }
        some
    }

    /// Fill and cover the locks. A lock should not be seen as such: hair also
    /// runs beside it and over its ends.
    fn volume(&mut self, locks: &mut [Lock], roots: &[Root], budget: usize, dice: &mut Dice) {
        self.hairline(locks, roots, budget, dice);
        let mut left: f32 = locks.iter().map(Lock::share).sum();
        for lock in locks {
            let room = budget.saturating_sub(self.triangles()) as f32;
            let end = self.triangles() + (room * (lock.share() / left).min(1.)) as usize;
            left -= lock.share();
            let near = roots.iter().filter(|root| {
                if lock.few {
                    root.inside > 12. && root.at.distance(lock.above()) < 0.04
                } else {
                    root.inside > REACH && lock.reaches(root.at)
                }
            });
            let near: Vec<_> = near.filter(|_| !lock.loose).collect();
            let wisps = Wisps::of(lock, dice);
            // A puff hides its own inside, and no hair grows along the edge under it.
            let edge = if lock.curl.x > 0. { 15. } else { EDGE };
            let tenth = 0.1 * lock.length();
            let mut deep = (0..10).map(|i| i as f32 * tenth).filter(|arc| {
                let root = closest(near.iter().copied(), lock.at(*arc).at);
                root.is_none_or(|root| root.inside > edge)
            });
            let first = deep.next();
            let last = deep.next_back();
            lock.deep = [first, last.map(|arc| arc + tenth)].map(Option::unwrap_or_default);
            // What is wide lies up to a lock's width beside the middle of a curl, and one that
            // is deep at both ends can come close to the edge in between.
            let within = lock.deep[0]..=lock.deep[1];
            let edge = (0..=10).map(|i| i as f32 * tenth).any(|arc| {
                let root = closest(roots, lock.at(arc).at);
                within.contains(&arc) && root.is_some_and(|root| root.inside < 30.)
            });
            let mut cores = match last {
                // A few ringlets on a forehead are a scribble.
                None if lock.curl.x > 0. => continue,
                None => 0,
                // On a forehead what is wide is a black comb.
                _ if lock.curl.x > 0. && edge => 0,
                // A loc is solid (`Avatar::dress`).
                _ if lock.curl.x > 0. && lock.layered() => 0,
                // A short piece would be a square.
                Some(last) if last - lock.deep[0] < 1.5 * lock.wide => 0,
                // The thin ones hide nothing.
                _ if lock.few || !lock.is_tied() && lock.wide < 0.0035 => 0,
                _ => (lock.wide / CORES) as usize,
            };
            while self.triangles() < end {
                let part = if cores > 0 {
                    cores -= 1;
                    Part::Core
                } else if lock.curl.x == 0. && dice.roll() < 0.14 {
                    Part::Stray
                } else {
                    Part::Wisp
                };
                let before = (self.position.len() / 3, self.index.len());
                let start = lock.start(part, dice);
                self.strand(lock, &wisps.one(lock, dice), part, start, &near, dice);
                if self.triangles() > budget {
                    self.truncate(before);
                    return;
                }
            }
        }
    }

    /// Long hair from all along the hairline. Between the ends of two locks one would see
    /// the skin.
    fn hairline(&mut self, locks: &[Lock], roots: &[Root], budget: usize, dice: &mut Dice) {
        let locks: Vec<_> = locks
            .iter()
            .filter(|lock| !lock.few && !lock.loose && lock.curl.x == 0.)
            .map(|lock| (lock, Wisps::of(lock, dice)))
            .collect();
        let mut edge: Vec<_> = roots
            .iter()
            .filter(|root| (-3. ..EDGE).contains(&root.inside) && root.aside < 0.008)
            .collect();
        // Not from one end to the other, or there is none left for the last.
        edge.sort_by_cached_key(|_| (dice.roll() * 1e9) as u32);
        let part = if locks.iter().any(|(lock, _)| lock.is_tied()) {
            3
        } else {
            5
        };
        let most = self.triangles() + budget.saturating_sub(self.triangles()) / part;
        for root in edge {
            let far = |lock: &Lock| lock.far(root.at).sqrt() - lock.wide;
            let near = locks
                .iter()
                .map(|(lock, wisps)| (far(lock) + 0.006 * dice.roll(), lock, wisps))
                .min_by(|a, b| a.0.total_cmp(&b.0));
            let Some((_, lock, wisps)) = near else {
                return;
            };
            let start = lock.beside(root.at);
            // Those that it would only reach at its end go another way.
            if start < 0.5 * lock.length() {
                let wisp = wisps.one(lock, dice);
                self.strand(lock, &wisp, Part::Wisp, start, &[root], dice);
            }
            if self.triangles() > most {
                return;
            }
        }
    }

    fn strand(
        &mut self,
        lock: &Lock,
        wisp: &Wisp,
        part: Part,
        start: f32,
        roots: &[&Root],
        dice: &mut Dice,
    ) {
        let total = lock.length();
        let curly = lock.curl.x > 0. && part != Part::Core;
        let stray = part == Part::Stray;
        let root = if part == Part::Wisp && !curly {
            lock.root(start, roots, dice)
        } else {
            None
        };
        // It begins there, and does not come back to where the lock does. Half of a hair
        // has to be left.
        let start = root.map_or(start, |root| {
            let most = (start + 0.05).min(total - 0.5 * lock.hair.min(total));
            lock.beside(root.at).clamp(start - 0.02, most)
        });
        let length = lock.reach(part, start, dice);
        // Its own place in the wisp, which closes towards the tip.
        let own = Vec2::new(dice.around() + dice.around(), dice.around() + dice.around())
            * match lock.style {
                _ if curly || part == Part::Core => 0.,
                _ if lock.few => 0.005 * dice.roll().powi(2),
                Style::Tied if !lock.loose => 0.0075,
                // A bun is smooth.
                Style::Tied => 0.0008,
                _ => 0.0035,
            };
        let close = match lock.style {
            Style::Cut => 0.35,
            Style::Spikes => 0.2,
            _ => 0.8,
        };
        // Where the lock closes, for hair that is not cut to a point.
        let tip = match lock.style {
            Style::Spikes => 0.1,
            _ if lock.few => 0.25,
            _ => 0.42,
        };
        let root_width = if lock.few { tip } else { 2.2 };
        // What is inside of a lock stays there.
        let leaves = if part == Part::Core { 0. } else { 1. };
        let away = Vec2::new(dice.around(), dice.roll()) * 0.05 * dice.roll().powf(1.5);
        let layer = match part {
            Part::Wisp => wisp.layer,
            Part::Stray => 1.05,
            // Straight hair lies flat, and what is wide would come out between it.
            Part::Core if lock.long() => mix(0., 0.4, dice.roll()),
            // What is wide cuts through the round side of a bun, a piece here and there.
            Part::Core if lock.loose => mix(0., 0.35, dice.roll()),
            // The puffs of an afro only touch.
            Part::Core if lock.curl.x > 0. => mix(0.2, 0.9, dice.roll()),
            // Up to just under its surface, or the head is seen through it.
            Part::Core => mix(0.1, 0.5, dice.roll()),
        };
        let [from, to] = [start, start + length].map(|arc| lock.at(arc).joints);
        let n = match part {
            Part::Stray => (to - from).max(5.),
            // There are many, and nobody sees the corners where hair is straight.
            Part::Core if lock.long() => 0.5 * (to - from),
            // Inside of curls it is straight.
            Part::Core if lock.curl.x > 0. => length * JOINTS,
            _ => to - from,
        };
        let inside = root.map_or(f32::MAX, |root| root.inside);
        let pulled = lock.is_tied() && !lock.few && !lock.loose;
        // Those are seen one by one, and their corners too, most of all where they rise.
        let (n, crowd) = match (lock.few, inside < EDGE) {
            (true, _) => (3. * n, 1.),
            (_, true) => (1.4 * n, 1.5),
            _ if pulled => (1.3 * n, 1.),
            _ => (n, 1.),
        };
        let n = (n.ceil() as usize).max(3);
        let (half, hairs) = lock.ribbon(part, inside, dice);
        // The hairs of a ribbon do not come out of the skin side by side.
        let apart = if root.is_some() && hairs > 1 { 0.2 } else { 0. };
        let begins = if root.is_some() || lock.loose && part != Part::Stray {
            0.2
        } else {
            0.
        };
        // What is tied is all as long as the way to the tie, where little room is left for it.
        let ends = match part {
            _ if lock.hangs() => 0.6,
            _ if lock.loose => ENDS,
            _ if pulled => 0.8,
            _ => 1.,
        };
        let cut = if pulled {
            0.8
        } else {
            1. - (CUT / length).min(0.5)
        };
        let mut joints = Vec::with_capacity(n + 1);
        for i in 0..=n {
            // Not at the same place in all of them, or together they show a corner.
            let odd = if i == 0 || i == n {
                0.
            } else {
                dice.around() * if lock.few { 0.3 } else { 0.8 }
            };
            let t = ((i as f32 + odd) / n as f32).powf(crowd);
            // Closer together where the lock bends.
            let arc = lock.arc(mix(from, to, t));
            let t = ((arc - start) / length).clamp(0., 1.);
            let knot = lock.at(arc);
            let half = knot.side.length();
            // A lock is a point at both ends. Hair is not, and least of all at
            // the roots, or a row of locks looks like a comb.
            let wide = lock.wide * mix(root_width, tip, smooth(0., 0.035, arc));
            let full = (wide / half.max(1e-5)).max(if tip < 0.4 { 0.5 } else { 1.25 });
            let rise = if lock.layered() {
                mix(0.72, 1.08, smooth(0., 0.8, t))
            } else {
                1.
            };
            let turn = wisp.angle + 0.25 * (wisp.phase[0] + 3. * t).sin();
            let r = layer * rise;
            let side = knot.side / half.max(1e-6);
            let up = knot.up.normalize_or_zero();
            let mut at = knot.at + knot.side * (turn.sin() * r * full) + knot.up * (turn.cos() * r);
            let bend = arc * std::f32::consts::TAU / wisp.turn;
            let held = if pulled {
                mix(1., 0.4, smooth(0.6, 1., t))
            } else {
                1.
            };
            let wave = wisp.wave * smooth(0., 0.45, t) * held;
            let own = own * mix(1., close, t) * held;
            at += side * (own.x + wave * (wisp.phase[1] + bend).sin() + leaves * wisp.drift * t);
            at += up
                * (own.y.abs() * 0.6
                    + 0.4 * wave * (1. + (wisp.phase[2] + bend).sin())
                    + leaves * wisp.lift * t * t);
            if stray {
                at += (side * away.x + up * away.y) * t.powf(1.5);
            }
            if curly {
                let a = wisp.phase[0] + std::f32::consts::TAU * length * t / lock.curl.y;
                let run = (lock.at((arc + 0.002).min(total)).at
                    - lock.at((arc - 0.002).max(0.)).at)
                    .normalize_or_zero();
                let b = run.cross(side).normalize_or_zero();
                let r = lock.curl.x * wisp.coil * smooth(0., 0.15, t);
                at += side * (a.cos() * r) + b * (a.sin() * r);
            }
            let round = (side * turn.sin() + up * turn.cos()).normalize_or_zero();
            joints.push(Joint {
                at,
                out: (round * 0.55 + up).normalize_or_zero(),
                sway: knot.sway,
                place: if !pulled && !lock.long() {
                    mix(begins, ends, t)
                } else if t < cut {
                    mix(begins, ENDS, t / cut)
                } else {
                    mix(ENDS, ends, (t - cut) / (1. - cut))
                } - apart * (1. - t / (BEGIN[0] / length).min(BEGIN[1])).max(0.),
                light: knot.light
                    * wisp.light
                    * match part {
                        // Between the hairs that hang over it there is no shine.
                        Part::Core if lock.long() => 0.35,
                        Part::Core => 0.6,
                        _ => 1.,
                    }
                    * if curly {
                        mix(0.3, 1.3, t)
                    } else {
                        mix(0.35, 1., smooth(0.55, 1.05, layer * rise))
                    },
            });
        }
        if let Some(root) = root {
            plant(&mut joints, root, length, lock);
        }
        let first = self.uv.len();
        self.ribbon(&joints, half, hairs, dice.roll());
        if part == Part::Core && lock.curl.x == 0. {
            for uv in self.uv[first..].as_chunks_mut::<2>().0 {
                uv[0] += FLAT - MIDDLE;
            }
        }
    }

    /// Hair that is short, where nothing longer covers the skin: thin and fine at the
    /// hairline, and lying the way of the locks nearby.
    fn short(&mut self, root: &Root, style: Style, dice: &mut Dice) {
        // Nobody would see most of what is under a lock.
        let under = root.inside > 16. && root.near.min(root.aside) < 0.004;
        if under && dice.roll() < if root.above > 0.006 { 0.95 } else { 0.6 } {
            return;
        }
        let side = root.out.cross(root.way);
        let way = (root.way + side * 0.9 * dice.around()).normalize_or_zero();
        // Far from the locks it is cut shorter and shorter, but not at once where they
        // fall, or they would end in a tuft above a bare nape.
        let fades = match style {
            Style::Cut => 0.09,
            Style::Spikes => 0.032,
            // Before the ear there is hardly any that is not tied.
            _ => 0.018,
        };
        let length = mix(0.3, 1., smooth(-2., 14., root.inside))
            * mix(1., 0.12, smooth(0.008, fades, root.aside))
            * mix(0.6, 1.3, dice.roll())
            * 0.022;
        // The rest is stubble, and in the paint of the skin.
        let edge = if style == Style::Tied { 20. } else { 3. };
        let fine = root.inside < 11. * dice.roll() + edge;
        if length < if fine { 0.0025 } else { 0.0045 } {
            return;
        }
        let lift = 0.0025 * mix(0.4, 1.3, dice.roll());
        let curve = 0.7 * dice.around();
        let light = 0.2 * mix(0.6, 1.2, dice.roll());
        let joints: Vec<_> = (0..=3)
            .map(|i| {
                let t = i as f32 / 3.;
                let s = length * t;
                // The head falls away under it.
                let up = lift * (2. * t - t * t) - s * s / 0.2 - 0.0004;
                Joint {
                    at: root.at + way * s + root.out * up + side * (curve * s * t),
                    out: root.out,
                    sway: 0.,
                    place: mix(0.2, 1., t),
                    light: light * mix(0.7, 1., t),
                }
            })
            .collect();
        // What nothing covers is seen hair by hair.
        let (half, hairs) = if fine { (0.00014, 1) } else { (0.0006, 3) };
        self.ribbon(&joints, half, hairs, dice.roll());
    }
}

fn closest<'a>(roots: impl IntoIterator<Item = &'a Root>, to: Vec3) -> Option<&'a Root> {
    let far = |root: &Root| root.at.distance_squared(to);
    let near = roots.into_iter();
    near.min_by(|a, b| far(a).total_cmp(&far(b)))
}

/// Let a hair begin at a root, and from there join the others.
fn plant(joints: &mut [Joint], root: &Root, length: f32, lock: &Lock) {
    let tied = lock.is_tied();
    let first = joints[0].at;
    let from = root.at - root.out * 0.0006;
    let off = from - first;
    // What is tied is pulled straight from its root to where the others are.
    let reach = if tied { 0.045 } else { 0.012 };
    let most = if lock.few { 0.04 } else { 0.8 * length };
    let reach = (3. * off.length()).max(reach).min(most);
    let mut s = 0.;
    let mut last = first;
    let arcs: Vec<f32> = joints
        .iter()
        .map(|joint| {
            s += joint.at.distance(last);
            last = joint.at;
            s
        })
        .collect();
    let i = arcs.partition_point(|s| *s < reach).min(joints.len() - 1);
    let (to, run) = (joints[i].at, joints[i].at - joints[i - 1].at);
    let far = from.distance(to);
    // A strand that falls over the temple has to get around it.
    let lift = if lock.few { 0.6 } else { 0.25 };
    let start = ((to - from).normalize_or_zero() + root.out * lift) * far;
    let end = run.normalize_or_zero() * far;
    for (joint, s) in joints.iter_mut().zip(&arcs) {
        let near = (1. - s / arcs[i]).max(0.);
        if tied {
            // A cubic with these ends and directions (Hermite).
            let t = 1. - near;
            let (a, b) = (near * near, t * t);
            if t < 1. {
                joint.at =
                    from * (a * (1. + 2. * t)) + start * (a * t) + to * (b * (1. + 2. * near))
                        - end * (b * near);
            }
        } else {
            joint.at += off * near * near;
        }
        joint.out = joint.out.lerp(root.out, near).normalize_or_zero();
        // It is dark between the roots, but not at the edge.
        joint.light *= 1. - 0.55 * near * smooth(2., 14., root.inside);
    }
}

/// Hairs that stay together, and bend the same way.
#[derive(Clone, Copy)]
struct Wisp {
    /// Around the lock, and how far out.
    angle: f32,
    layer: f32,
    phase: [f32; 3],
    /// How wide it waves, and how long one wave is.
    wave: f32,
    turn: f32,
    /// To the side and out of the lock, at the tip.
    drift: f32,
    lift: f32,
    coil: f32,
    light: f32,
}

/// Those of one lock. They wave together, or no wave is seen.
struct Wisps {
    all: Vec<Wisp>,
    phase: f32,
    turn: f32,
}

impl Wisps {
    /// Some hairs are in none of them, or there would be gaps in between. Fewer hairs stay
    /// together where they are combed and tied.
    fn one(&self, lock: &Lock, dice: &mut Dice) -> Wisp {
        if dice.roll() < mix(0.35, 0.8, lock.free()) {
            self.all[(dice.roll() * 0.999 * self.all.len() as f32) as usize]
        } else {
            let place = dice.around();
            self.another(lock, place, dice)
        }
    }

    fn of(lock: &Lock, dice: &mut Dice) -> Self {
        let mut wisps = Self {
            all: Vec::new(),
            phase: dice.roll() * std::f32::consts::TAU,
            turn: mix(0.055, 0.09, dice.roll()),
        };
        let n = (lock.wide / 0.0018).clamp(3., 10.) as usize;
        // One beside the other. By chance they leave a gap, and that is a black slit.
        wisps.all = (0..n)
            .map(|i| {
                let place = (i as f32 + dice.roll()) / n as f32 - 0.5;
                wisps.another(lock, place, dice)
            })
            .collect();
        wisps
    }

    /// `place` is where it lies around the lock, from -0.5 to 0.5.
    fn another(&self, lock: &Lock, place: f32, dice: &mut Dice) -> Wisp {
        let mut wisp = Wisp::new(lock, place, dice);
        wisp.turn = self.turn;
        if lock.curl.x == 0. {
            wisp.phase[1] = self.phase + 1.4 * dice.around();
            wisp.phase[2] = wisp.phase[1] + 1.6;
        }
        wisp
    }
}

impl Wisp {
    fn new(lock: &Lock, place: f32, dice: &mut Dice) -> Self {
        let curly = lock.curl.x > 0.;
        let free = match lock.style {
            _ if lock.few => 0.8,
            // The strands of a braid are only a centimetre wide.
            Style::Tied if lock.loose => 0.04,
            _ if lock.nape => 0.12,
            _ => mix(0.3, 1., lock.free()),
        };
        // Short hair has no room for a wave, and long hair hangs straight. A few strands
        // beside a face are curved already.
        let long = lock.hair.min(lock.length());
        let wave = if lock.few {
            0.002
        } else if lock.style == Style::Tied {
            if lock.loose {
                0.0004
            } else {
                0.004
            }
        } else if lock.style != Style::Cut {
            0.0015
        } else {
            0.0085 * smooth(0.02, 0.08, long) * mix(1., 0.17, smooth(0.09, 0.16, long))
        };
        // Mostly on the outside, but ringlets are all through the lock.
        let (around, least) = if curly {
            (std::f32::consts::TAU, 0.)
        } else {
            (3.3 * mix(0.5, 1.1, dice.roll()), 0.62)
        };
        Self {
            angle: around * place,
            // The more of it, the further out.
            layer: mix(least, 1.05, dice.roll().sqrt()),
            phase: [dice.roll(), dice.roll(), dice.roll()].map(|x| x * std::f32::consts::TAU),
            wave: wave * mix(0.5, 1.2, dice.roll()),
            turn: 0.06,
            drift: free * 0.022 * (long / 0.08).min(1.) * dice.around(),
            lift: free * 0.012 * (long / 0.08).min(1.) * dice.roll().powi(2),
            coil: mix(0.7, 1.3, dice.roll()),
            light: mix(0.6, 1.4, dice.roll()),
        }
    }
}

/// Where a few hairs come out of the skin.
struct Root {
    at: Vec3,
    out: Vec3,
    /// The way they lie.
    way: Vec3,
    /// Millimetres from the hairline.
    inside: f32,
    /// Metres to the side of a lock, and under it.
    near: f32,
    above: f32,
    /// Metres along the skin to the next place that has a lock over it.
    aside: f32,
}

impl Scalp<'_> {
    /// They begin thin at the hairline, and not all of them at a line.
    fn roots(&self, locks: &[Lock], falls: bool, dice: &mut Dice) -> Vec<Root> {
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
        let corners: Vec<(Vec3, f32, f32, f32)> = (0..self.position.len())
            .map(|i| {
                if self.inside[i] < REACH {
                    return (Vec3::ZERO, 1., 0., 1.);
                }
                let [root, out] = [self.position[i], self.normal[i]].map(Vec3::from);
                let (mut way, mut near, mut above) = (Vec3::ZERO, f32::MAX, 0.);
                let mut aside = f32::MAX;
                for &(at, run, up, wide) in &flow {
                    let gap = at.distance(root) - wide;
                    let high = (at - root).dot(out).clamp(0., 0.06);
                    aside = aside.min((at - root - high * out).length() - wide);
                    if gap < 0.03 {
                        way += run * (0.004 + gap.max(0.)).powi(-2);
                    }
                    if gap < near {
                        (near, above) = (gap, (at - root).dot(out) + up.length());
                    }
                }
                // What no lock combs falls, if any of it does. On a forehead it lies back.
                let falls = if falls {
                    mix(1., -1., smooth(0.3, 0.7, out.z))
                } else {
                    0.
                };
                let down = falls * smooth(0.01, 0.025, near);
                let way = way.normalize_or_zero() - Vec3::Y * 1.5 * down;
                (way, near, above, aside)
            })
            .collect();
        let mut roots = Vec::new();
        for face in self.index.as_chunks::<3>().0 {
            let face = face.map(|i| i as usize);
            if face.iter().any(|&i| self.inside[i] < REACH) {
                continue;
            }
            let [a, b, c] = face.map(|i| Vec3::from(self.position[i]));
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
                let inside = blend(&|i| self.inside[i]);
                // No hairline is a line.
                let at = point(&|i| self.position[i].into());
                let s = 1000. * at.dot(Vec3::new(0.9, 1., 0.7));
                let bays = 3. * (0.17 * s).sin() + 1.8 * (0.47 * s + 2.).sin() + (1.3 * s).sin();
                let inside = inside + bays;
                // Full only a centimetre and a half behind it, and a few before it.
                if dice.roll() > 0.05 + 0.95 * smooth(-3., 18., inside).powf(1.4) {
                    continue;
                }
                let out = point(&|i| self.normal[i].into()).normalize_or_zero();
                let way = point(&|i| corners[i].0);
                roots.push(Root {
                    at,
                    out,
                    way: (way - out * way.dot(out)).normalize_or_zero(),
                    inside,
                    near: blend(&|i| corners[i].1),
                    above: blend(&|i| corners[i].2),
                    aside: blend(&|i| corners[i].3),
                });
            }
        }
        roots
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Locks that lie on a flat piece of skin, five centimetres wide. Its hairline
    /// is at the front edge.
    fn grow(locks: usize, curl: [f32; 2], budget: usize) -> Hair {
        held(Style::Cut, 0.1, 0.005, locks, curl, budget)
    }

    fn held(
        style: Style,
        long: f32,
        half: f32,
        locks: usize,
        curl: [f32; 2],
        budget: usize,
    ) -> Hair {
        behind(0., style, long, half, locks, curl, budget)
    }

    /// The front edge of the skin is so many millimetres behind the hairline.
    fn behind(
        back: f32,
        style: Style,
        long: f32,
        half: f32,
        locks: usize,
        curl: [f32; 2],
        budget: usize,
    ) -> Hair {
        let (mut position, mut uv) = (vec![], vec![]);
        for lock in 0..locks {
            for ring in 0..5 {
                let v = ring as f32 / 4.;
                for side in [-1., 1.] {
                    let x = 0.01 * lock as f32 + half * side;
                    position.push([x, 0.006 + 0.004 * v, long * v]);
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
                inside: &[-5., -5., 45., 45.].map(|inside| back + inside),
                index: &[0, 2, 1, 1, 2, 3],
            },
            style,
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
    fn nobody_sees_through_a_lock() {
        // But a curl at the hairline is hollow, or it is a comb on the forehead.
        for (curl, back, expected) in [
            ([0., 1.], 0., true),
            ([0.004, 0.009], 35., true),
            ([0.004, 0.009], 0., false),
        ] {
            // As long as its hair, or it is a loc.
            let hair = behind(back, Style::Cut, 0.05, 0.005, 5, curl, 20_000);
            let solid = |lock: usize| {
                let on = |corner: usize| {
                    let x = hair.position[3 * corner];
                    hair.is_solid(corner as u32) && (x - 0.01 * lock as f32).abs() < 0.005
                };
                (0..hair.position.len() / 3).any(on)
            };
            assert!(
                (0..5).all(|lock| solid(lock) == expected),
                "{curl:?} {back}"
            );
        }
    }

    #[test]
    fn a_few_ribbons_cast_the_shadow_of_all() {
        let hair = grow(5, [0., 1.], 20_000);
        let some = hair.coarse();
        assert!((1..hair.triangles() / 5).contains(&some.triangles()));
        let corners = some.position.len() / 3;
        assert!(some.index.iter().all(|&i| (i as usize) < corners));
        assert_eq!(some.uv.len(), 2 * corners);
        // All that is solid does, and no single hair.
        assert!((0..corners).any(|corner| some.is_solid(corner as u32)));
        assert!((0..corners).all(|corner| some.tone[3 * corner + 2] * 8. > 3.));
    }

    #[test]
    fn what_is_solid_runs_along_its_lock() {
        // Only the ends of short locks are far enough behind the hairline.
        for long in [0.032, 0.035, 0.05, 0.1] {
            let hair = held(Style::Cut, long, 0.004, 5, [0., 1.], 20_000);
            let quads = hair.index.as_chunks::<6>().0;
            let mut solid = quads.iter().filter(|quad| hair.is_solid(quad[0]));
            let along = |quad: &[u32; 6]| {
                let [from, to] = [quad[0], quad[1]].map(|i| hair.position[3 * i as usize + 2]);
                to > from
            };
            assert!(solid.clone().next().is_some(), "{long}");
            assert!(solid.all(along), "{long}");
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
    fn nobody_sees_through_a_part_of_curls() {
        let hair = behind(35., Style::Cut, 0.05, 0.005, 5, [0.004, 0.009], 20_000);
        let count = |hair: &Hair| {
            let quads = hair.index.as_chunks::<6>().0;
            let solid = quads.iter().filter(|quad| hair.is_solid(quad[0])).count();
            [solid as f64, quads.len() as f64]
        };
        let [all, of] = count(&hair);
        assert!((0. ..0.1).contains(&(all / of)), "{}", all / of);
        let [some, of] = count(&hair.part(0.2));
        assert!(some / all > 0.5, "{} of what is solid", some / all);
        // And most of it is still hair.
        assert!(some / of < 0.4, "{}", some / of);
    }

    #[test]
    fn what_is_inside_a_flat_lock_says_so() {
        let middles = |hair: &Hair| {
            let sides = hair.uv.as_chunks::<4>().0.iter();
            sides.map(|uv| 0.5 * (uv[0] + uv[2])).collect::<Vec<_>>()
        };
        for (curl, flat) in [([0., 1.], true), ([0.004, 0.009], false)] {
            let hair = behind(35., Style::Cut, 0.05, 0.005, 5, curl, 20_000);
            for (i, middle) in middles(&hair).into_iter().enumerate() {
                let solid = hair.is_solid(2 * i as u32);
                let expected = if flat && solid { FLAT } else { MIDDLE };
                assert!((middle - expected).abs() < 1e-6, "{curl:?}: {middle}");
            }
            // shadow.wgsl knows nothing of that.
            for middle in middles(&hair.coarse()) {
                assert!((middle - MIDDLE).abs() < 1e-6, "{curl:?}: {middle}");
            }
        }
    }

    #[test]
    fn a_part_of_the_hair_can_do_without_the_rest() {
        let hair = grow(5, [0., 1.], 20_000);
        let some = hair.part(0.3);
        let all = hair.triangles() as f64;
        assert!((0.29..=0.3).contains(&(some.triangles() as f64 / all)));
        let corners = some.position.len() / 3;
        assert!(corners < hair.position.len() / 3 / 2);
        for (values, size) in [
            (&some.along, 3),
            (&some.out, 4),
            (&some.uv, 2),
            (&some.place, 2),
            (&some.tone, 3),
        ] {
            assert_eq!(values.len(), corners * size);
        }
        // The same triangles, in the same order.
        for (new, old) in some.index.iter().zip(&hair.index) {
            let at = |hair: &Hair, i: u32| {
                let i = i as usize;
                let (place, tone) = (hair.place[2 * i + 1], hair.tone[3 * i + 1]);
                let at: [f32; 3] = hair.position[3 * i..][..3].try_into().unwrap();
                (at, hair.uv[2 * i], place, tone)
            };
            assert_eq!(at(&some, *new), at(&hair, *old));
        }
        assert_eq!(hair.part(1.).index.len(), hair.index.len());
        assert!(hair.part(0.).index.is_empty());
    }

    #[test]
    fn hair_stays_with_its_locks() {
        let hair = grow(5, [0., 1.], 20_000);
        for at in hair.position.as_chunks::<3>().0 {
            assert!((-0.05..0.1).contains(&at[0]), "{at:?}");
            assert!((-0.01..0.06).contains(&at[1]), "{at:?}");
            assert!((-0.03..0.15).contains(&at[2]), "{at:?}");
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

    /// Of a crop: shorter than the piece of a lock on which hair begins.
    #[test]
    fn a_lock_can_be_short() {
        for half in [0.002, 0.005] {
            for long in [0.002, 0.006, 0.012, 0.02] {
                for style in [Style::Cut, Style::Spikes, Style::Tied, Style::Tail] {
                    let hair = held(style, long, half, 5, [0., 1.], 20_000);
                    assert!(hair.position.iter().all(|x| x.abs() < 0.2));
                }
            }
        }
    }

    /// The first and the last corner of every ribbon.
    fn ends(hair: &Hair) -> Vec<[Vec3; 2]> {
        let at = |corner: u32| {
            let i = 3 * corner as usize;
            Vec3::from_slice(&hair.position[i..i + 3])
        };
        let quads = hair.index.as_chunks::<6>().0;
        quads
            .chunk_by(|a, b| b[0] == a[1])
            .map(|ribbon| [at(ribbon[0][0]), at(ribbon[ribbon.len() - 1][1])])
            .collect()
    }

    #[test]
    fn hair_begins_thin_at_the_hairline() {
        // The skin of `grow` has its hairline at five millimetres.
        let hair = held(Style::Cut, 0.1, 0.005, 5, [0., 1.], 0);
        let rows = |from: f32, to: f32| {
            let within = |[root, _]: &&[Vec3; 2]| (from..to).contains(&(1000. * root.z));
            ends(&hair).iter().filter(within).count()
        };
        let [before, edge, behind] = [rows(0., 5.), rows(5., 10.), rows(15., 20.)];
        assert!(before > 0, "a line");
        assert!(
            before < edge && 2 * edge < behind,
            "{before} {edge} {behind}"
        );
    }

    #[test]
    fn tied_hair_goes_around_the_head() {
        // A lock over half a ball, that is higher in the middle than pulled hair is.
        let on = |turn: f32, far: f32| far * Vec3::new(0., turn.sin(), turn.cos());
        let turns = |n: usize| (0..=n).map(move |i| std::f32::consts::PI * i as f32 / n as f32);
        let roots: Vec<_> = turns(960)
            .map(|turn| Root {
                at: on(turn, 0.09),
                out: on(turn, 1.),
                way: Vec3::ZERO,
                inside: 30.,
                near: 0.,
                above: 0.,
                aside: 0.,
            })
            .collect();
        let (mut position, mut normal, mut uv) = (vec![], vec![], vec![]);
        for turn in turns(12) {
            for side in [-1., 1.] {
                let at = on(turn, 0.092 + 0.025 * turn.sin()) + Vec3::X * 0.005 * side;
                position.push(at.to_array());
                normal.push(on(turn, 1.).to_array());
                uv.push([side, turn]);
            }
        }
        let count = position.len();
        let mut lock = Lock::all(&Ribbons {
            position: &position,
            normal: &normal,
            uv: &uv,
            size: &vec![[0., 1.]; count],
            curl: &vec![[0.; 2]; count],
            light: &vec![0.2; count],
        })
        .remove(0);
        lock.style = Style::Tied;
        lock.settle(&roots);
        let high = |lock: &Lock| -> Vec<_> {
            let knots = lock.knots.iter();
            knots
                .map(|knot| 1000. * (knot.at.length() - 0.09))
                .collect()
        };
        let settled = high(&lock);
        assert!((0. ..15.).contains(&settled[6]), "{settled:?}");

        // One that ends elsewhere is led to the tie, outside the head all the way.
        let tie = Vec3::new(0.05, 0.09, 0.);
        lock.gather(tie, true, &roots);
        let last = lock.at(lock.length()).at;
        assert!(last.distance(tie) < 0.01, "{last}");
        assert!(
            high(&lock).iter().all(|high| *high > -1.),
            "{:?}",
            high(&lock)
        );
    }

    #[test]
    fn tied_hair_goes_as_far_as_its_tie() {
        // Of the long hair from the front of the locks, how much comes to their end.
        let far = |style| {
            let mut ends = ends(&held(style, 0.1, 0.005, 5, [0., 1.], 40_000));
            ends.retain(|[root, tip]| root.z < 0.02 && root.distance(*tip) > 0.04);
            ends.iter().filter(|[_, tip]| tip.z > 0.09).count() as f32 / ends.len() as f32
        };
        let [tied, cut] = [Style::Tied, Style::Cut].map(far);
        assert!(tied > 0.8 && cut < 0.1, "{tied} {cut}");
    }
}
