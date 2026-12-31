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
const REACH: f32 = -9.;
/// Places on a square metre of skin where a few hairs can grow.
const DENSITY: f32 = 340_000.;
/// How far from a lock its hair can have its roots. A bun is farther than that from the skin.
const ROOTS: f32 = 0.03;
/// Half the width of a common ribbon, and its hairs. One hair to a ribbon leaves
/// the head bald at this budget, and ribbons of a centimetre look like tape.
const HALF: f32 = 0.0013;
const HAIRS: f32 = 7.;
/// The width of a lock for each ribbon inside it, on the head and in a bun or a tail.
const CORES: [f32; 2] = [0.0018, 0.0007];
/// How far behind the hairline long hair grows from everywhere, in millimetres.
const EDGE: f32 = 18.;
/// A lock that begins this close to where others end begins at a tie.
const TIE: f32 = 0.05;
/// How many places in the skin a hair can choose from.
const TRIES: usize = 24;
/// Joints for a metre of straight hair, and the angle that takes one more.
const JOINTS: f32 = 90.;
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
        let ending = |at: Vec3| ends.iter().filter(|end| end.distance(at) < TIE).count();
        let skin = closest(roots, first).map_or(f32::MAX, |root| root.at.distance(first));
        self.loose = style == Style::Tail
            || self.is_tied() && (ending(first) > 4 || skin > ROOTS + self.wide);
        self.few = self.is_tied()
            && !self.loose
            && last.y < first.y - 0.03
            && ending(last) < ends.len() / 8;
    }

    /// Lay it on the skin where it begins, if it is tied, and where it ends, if it hangs
    /// down to the nape. The locks of the pit are thick there, and end in the air.
    fn settle(&mut self, roots: &[Root]) {
        let total = self.length();
        let [end, before] = [0., 0.02].map(|back| self.at(total - back).at);
        let falls = end.y < before.y;
        let nape = closest(roots, end).is_some_and(|root| root.at.distance(end) < 0.016);
        if self.loose || self.few || self.curl.x > 0. || !(self.is_tied() || falls && nape) {
            return;
        }
        let tied = self.is_tied();
        for knot in &mut self.knots {
            // A few of them show where the skin is.
            let Some(root) = closest(roots.iter().step_by(16), knot.at) else {
                return;
            };
            let far = if tied { knot.arc } else { total - knot.arc };
            let off = knot.at - root.at;
            if off.length() < ROOTS {
                let most = if tied {
                    0.002 + 0.13 * far
                } else {
                    0.004 + 0.5 * far
                };
                knot.at -= root.out * (off.dot(root.out) - most).max(0.);
                knot.up *= mix(0.3, 1., smooth(0., 0.05, far));
            }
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

    /// Combed to a tie, or away from it.
    fn is_tied(&self) -> bool {
        matches!(self.style, Style::Tied | Style::Tail)
    }

    /// 1 for hair that is cut, and 0 for hair that is tied and lies closer.
    fn free(&self) -> f32 {
        f32::from(self.style == Style::Cut || self.few)
    }

    /// Its part of all the hair.
    fn share(&self) -> f32 {
        self.length() * if self.few { 0.015 } else { self.wide }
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
            Part::Stray => 0.8 * total * dice.roll(),
            Part::Core => 0.05 * total,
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
                let most = if self.layered() {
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
                    Style::Spikes => 0.6,
                    _ => 0.85,
                };
                total * most - start
            }
        }
    }

    /// The place in the skin for a hair that begins there. Most locks begin at the hairline
    /// or before it, and all their hairs would come out of its very edge. So look from
    /// somewhat farther along the lock, and only at some of the places.
    fn root<'a>(&self, start: f32, roots: &[&'a Root], dice: &mut Dice) -> Option<&'a Root> {
        let (back, tries) = if self.few {
            (0.01, 10 * TRIES)
        } else {
            (0.035, TRIES)
        };
        let from = self.at(start.max(0.) + back * dice.roll()).at;
        let some: Vec<&Root> = (0..tries.min(roots.len()))
            .map(|_| roots[(dice.roll() * 0.9999 * roots.len() as f32) as usize])
            .collect();
        closest(some, from)
    }

    /// Half the width of a ribbon in it, and its hairs. A few wide ribbons give it body, and
    /// many narrow ones single hairs. At the hairline there are only those, and also in a
    /// lock that is thin itself.
    fn ribbon(&self, part: Part, inside: f32, dice: &mut Dice) -> (f32, u32) {
        if self.curl.x > 0. {
            return (0.45 * self.curl.x, HAIRS as u32);
        }
        let wide = mix(0.45, 1.7, dice.roll().powi(2)) * mix(0.15, 1., smooth(4., 28., inside));
        match part {
            Part::Wisp if self.few => (0.25 * HALF * wide, 2),
            Part::Wisp => (HALF * wide, (HAIRS * wide).ceil() as u32),
            Part::Stray => (0.00013, 1),
            Part::Core if self.few => (0.0004, 16),
            Part::Core => (0.7 * self.wide, 16),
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
    /// The dark inside of a lock, as wide as that. Without it one sees through a bun.
    Core,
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

    /// Its hairs begin one by one from 0 to .2, and end from .4 to 1 (shade.wgsl). `part`
    /// is what there is of that. What has its root in the skin begins at .2.
    fn ribbon(&mut self, joints: &[Joint], half: f32, hairs: u32, part: [f32; 2], seed: f32) {
        let last = joints.len() - 1;
        for (i, joint) in joints.iter().enumerate() {
            let run = (joints[(i + 1).min(last)].at - joints[i.max(1) - 1].at).normalize_or_zero();
            let t = i as f32 / last as f32;
            let first = self.position.len() as u32 / 3;
            for side in [-1., 1.] {
                self.position.extend(joint.at.to_array());
                self.along.extend(run.to_array());
                self.out.extend(joint.out.extend(1.).to_array());
                self.uv
                    .extend([side * half * mix(1., 0.55, t * t) - 0.01, joint.sway]);
                self.place.extend([side, mix(part[0], part[1], t)]);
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
        if style != Style::Tail {
            for root in &roots {
                hair.short(root, &mut dice);
            }
        }
        hair.volume(&locks, &roots, budget, &mut dice);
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
    fn volume(&mut self, locks: &[Lock], roots: &[Root], budget: usize, dice: &mut Dice) {
        self.hairline(locks, roots, budget, dice);
        let mut left: f32 = locks.iter().map(Lock::share).sum();
        for lock in locks {
            let room = budget.saturating_sub(self.triangles()) as f32;
            let end = self.triangles() + (room * (lock.share() / left).min(1.)) as usize;
            left -= lock.share();
            // A strand beside the face comes out of the other hair.
            let least = if lock.few { 18. } else { REACH };
            let near = roots
                .iter()
                .filter(|root| root.inside > least && lock.reaches(root.at));
            let near: Vec<_> = near.filter(|_| !lock.loose).collect();
            let wisps = Wisps::of(lock, dice);
            // A core must not be seen, and at the hairline there is nothing to hide it.
            let deep = (0..10).map(|i| 0.1 * i as f32 * lock.length()).find(|arc| {
                let root = closest(near.iter().copied(), lock.at(*arc).at);
                root.is_none_or(|root| root.inside > EDGE)
            });
            let mut cores = match deep {
                _ if lock.curl.x > 0. => 0,
                _ if lock.few => (lock.wide / 0.001) as usize,
                None => 0,
                // The thin ones hide nothing.
                _ if !lock.is_tied() && lock.wide < 0.0035 => 0,
                _ => (lock.wide / CORES[usize::from(lock.loose)]) as usize,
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
                let mut start = lock.start(part, dice);
                if part == Part::Core && !lock.few {
                    start = start.max(deep.unwrap_or(0.));
                }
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
            .filter(|root| root.inside < EDGE && root.aside < 0.012)
            .collect();
        // Not from one end to the other, or there is none left for the last.
        edge.sort_by_cached_key(|_| (dice.roll() * 1e9) as u32);
        let most = self.triangles() + budget.saturating_sub(self.triangles()) / 5;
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
        let curly = lock.curl.x > 0.;
        let stray = part == Part::Stray;
        let rooted = !curly && (part == Part::Wisp || part == Part::Core && lock.few);
        let root = if rooted {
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
                _ if curly => 0.,
                _ if lock.few => 0.006 * dice.roll().powi(2),
                Style::Tied if !lock.loose => 0.0075,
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
        let away = Vec2::new(dice.around(), dice.roll()) * 0.05 * dice.roll().powf(1.5);
        let layer = match part {
            Part::Wisp => wisp.layer,
            Part::Stray => 1.05,
            // Up to just under its surface, or the head is seen through it.
            Part::Core => mix(0.3, 0.65, dice.roll()),
        };
        let [from, to] = [start, start + length].map(|arc| lock.at(arc).joints);
        let n = match part {
            Part::Wisp => to - from,
            Part::Stray => (to - from).max(5.),
            // Nobody sees the corners of that.
            Part::Core if !lock.few => 0.5 * (to - from),
            Part::Core => to - from,
        };
        let inside = root.map_or(f32::MAX, |root| root.inside);
        // Those are seen one by one, and their corners too, most of all where they rise.
        let (n, crowd) = match (lock.few, inside < EDGE) {
            (true, _) => (3. * n, 1.),
            (_, true) => (1.4 * n, 1.5),
            _ => (n, 1.),
        };
        let n = (n.ceil() as usize).max(3);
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
            let wave = wisp.wave * smooth(0., 0.45, t);
            let own = own * mix(1., close, t);
            at += side * (own.x + wave * (wisp.phase[1] + bend).sin() + wisp.drift * t);
            at += up
                * (own.y.abs() * 0.6
                    + 0.4 * wave * (1. + (wisp.phase[2] + bend).sin())
                    + wisp.lift * t * t);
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
                light: knot.light
                    * wisp.light
                    * match part {
                        Part::Core if lock.few => 0.35,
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
            plant(&mut joints, root, length, lock.is_tied());
        }
        let (half, hairs) = lock.ribbon(part, inside, dice);
        // What is tied is all as long as the way to the tie.
        let ends = if lock.is_tied() && !lock.few {
            0.35
        } else {
            1.
        };
        let begins = if root.is_some() || lock.loose && part == Part::Wisp {
            0.2
        } else {
            0.
        };
        self.ribbon(&joints, half, hairs, [begins, ends], dice.roll());
    }

    /// Hair that is short, where nothing longer covers the skin: thin and fine at the
    /// hairline, and lying the way of the locks nearby.
    fn short(&mut self, root: &Root, dice: &mut Dice) {
        // Nobody would see most of what is under a lock.
        let under = root.inside > 16. && root.near.min(root.aside) < 0.004;
        if under && dice.roll() < if root.above > 0.006 { 0.95 } else { 0.6 } {
            return;
        }
        let side = root.out.cross(root.way);
        let way = (root.way + side * 0.9 * dice.around()).normalize_or_zero();
        // Far from the locks it is cut shorter and shorter.
        let length = mix(0.3, 1., smooth(-2., 14., root.inside))
            * mix(1., 0.12, smooth(0.008, 0.032, root.aside))
            * mix(0.6, 1.3, dice.roll())
            * 0.022;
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
                    at: root.at + way * s + root.out * up + side * (curve * s * t),
                    out: root.out,
                    sway: 0.,
                    light: light * mix(0.7, 1., t),
                }
            })
            .collect();
        let fine = root.inside < 11. * dice.roll() + 3.;
        let (half, hairs) = if fine { (0.00018, 1) } else { (0.0006, 3) };
        self.ribbon(&joints, half, hairs, [0.2, 1.], dice.roll());
    }
}

fn closest<'a>(roots: impl IntoIterator<Item = &'a Root>, to: Vec3) -> Option<&'a Root> {
    let far = |root: &Root| root.at.distance_squared(to);
    let near = roots.into_iter();
    near.min_by(|a, b| far(a).total_cmp(&far(b)))
}

/// Let a hair begin at a root, and from there join the others.
fn plant(joints: &mut [Joint], root: &Root, length: f32, tied: bool) {
    let first = joints[0].at;
    let from = root.at - root.out * 0.0006;
    let off = from - first;
    // What is tied is pulled straight from its root to where the others are.
    let reach = if tied { 0.045 } else { 0.012 };
    let reach = (3. * off.length()).max(reach).min(0.8 * length);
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
    let start = ((to - from).normalize_or_zero() + root.out * 0.25) * far;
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
            self.another(lock, dice)
        }
    }

    fn of(lock: &Lock, dice: &mut Dice) -> Self {
        let mut wisps = Self {
            all: Vec::new(),
            phase: dice.roll() * std::f32::consts::TAU,
            turn: mix(0.055, 0.09, dice.roll()),
        };
        let n = (lock.wide / 0.0018).clamp(3., 10.) as usize;
        wisps.all = (0..n).map(|_| wisps.another(lock, dice)).collect();
        wisps
    }

    fn another(&self, lock: &Lock, dice: &mut Dice) -> Wisp {
        let mut wisp = Wisp::new(lock, dice);
        wisp.turn = self.turn;
        if lock.curl.x == 0. {
            wisp.phase[1] = self.phase + 1.4 * dice.around();
            wisp.phase[2] = wisp.phase[1] + 1.6;
        }
        wisp
    }
}

impl Wisp {
    fn new(lock: &Lock, dice: &mut Dice) -> Self {
        let curly = lock.curl.x > 0.;
        let free = if lock.few {
            0.4
        } else {
            mix(0.3, 1., lock.free())
        };
        // Short hair has no room for a wave, and long hair hangs straight. A few strands
        // beside a face are curved already.
        let long = lock.hair.min(lock.length());
        let wave = if lock.few {
            0.002
        } else if lock.style == Style::Tied && !lock.loose {
            0.004
        } else if lock.style != Style::Cut {
            0.0015
        } else {
            0.0085 * smooth(0.02, 0.08, long) * mix(1., 0.17, smooth(0.09, 0.16, long))
        };
        // Mostly on the outside, but ringlets are all through the lock.
        let (around, least) = if curly {
            (6.28, 0.)
        } else {
            (3.3 * mix(0.5, 1.1, dice.roll()), 0.62)
        };
        Self {
            angle: around * dice.around(),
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
                // What no lock combs falls, if any of it does.
                let down = if falls { smooth(0.01, 0.025, near) } else { 0. };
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
                inside: &[-5., -5., 45., 45.],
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
