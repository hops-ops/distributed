//! What a face does, apart from what it is: blinks, moods and talk, mixed into one weight for
//! each movement of it. Nothing here knows a model. `render/avatar/features.rs` finds the
//! movements in one, by name.
use crate::locomotion::smooth;
use crate::speech::Line;
use std::f64::consts::TAU;

macro_rules! movements {
    ($($name:ident)*) => {
        /// The movements of a face by the names of GNM (vesper/expressions.py).
        #[allow(non_camel_case_types)]
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum Move { $($name),* }
        pub const MOVES: &[&str] = &[$(stringify!($name)),*];
    };
}

movements! {
    jaw_drop lips_toward lip_pucker lip_funneler lip_stretcher lip_pressor lower_lip_suck
    lower_lip_depressor upper_lip_raiser_l upper_lip_raiser_r lip_corner_puller_l
    lip_corner_puller_r lip_corner_depressor chin_raiser tongue_up tongue_out
    cheek_raiser nose_wrinkler
    eyes_closed lid_tightener upper_lid_raiser brow_lowerer inner_brow_raiser
    outer_brow_raiser_l outer_brow_raiser_r
}
use Move::*;

pub type Weights = [f64; MOVES.len()];

impl Move {
    /// Whether it is of the mouth, which cannot talk and do all of this.
    fn mouth(self) -> bool {
        (self as usize) < cheek_raiser as usize
    }

    /// The same on the other side of the face.
    fn mirrored(self) -> Self {
        match self {
            upper_lip_raiser_l => upper_lip_raiser_r,
            upper_lip_raiser_r => upper_lip_raiser_l,
            lip_corner_puller_l => lip_corner_puller_r,
            lip_corner_puller_r => lip_corner_puller_l,
            outer_brow_raiser_l => outer_brow_raiser_r,
            outer_brow_raiser_r => outer_brow_raiser_l,
            other => other,
        }
    }
}

/// How far a movement takes the edge of the upper and of the lower lid up, in millimetres
/// above the middle of the eye.
const LIDS: [(Move, f64, f64); 3] = [
    (eyes_closed, -9.95, 0.),
    (lid_tightener, -0.64, 3.46),
    (upper_lid_raiser, 3.62, 0.),
];

/// The edges of both lids with these weights, in millimetres above where they are at rest.
pub fn lids(weights: &Weights) -> [f64; 2] {
    LIDS.iter().fold([0.; 2], |[upper, lower], &(m, up, low)| {
        let w = weights[m as usize];
        [upper + w * up, lower + w * low]
    })
}

/// Around a ring, so that two neighbours make sense as one face.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mood {
    Joy,
    Surprise,
    Fear,
    Anger,
    Pain,
    Effort,
}
use Mood::*;

/// A mood at its height, and how it comes and goes.
struct Look {
    /// Faces are uneven. This is one with its stronger side to the left, others mirror it.
    face: &'static [(Move, f64)],
    /// How the head turns, nods down and tilts, in radians.
    head: [f64; 3],
    /// About how many seconds it takes to come, and to go.
    rise: f64,
    fall: f64,
}

impl Mood {
    pub const ALL: [Mood; 6] = [Joy, Surprise, Fear, Anger, Pain, Effort];

    /// The two moods next to a place on a round pad, and how much there is of each. Joy is to
    /// the right, and the others follow counterclockwise. In the middle there is none.
    pub fn at(x: f64, y: f64) -> [(Mood, f64); 2] {
        let count = Self::ALL.len();
        let around = (y.atan2(x) / TAU).rem_euclid(1.) * count as f64;
        let (first, part) = (around as usize % count, around.fract());
        let strength = x.hypot(y).min(1.);
        [
            (Self::ALL[first], strength * (1. - part)),
            (Self::ALL[(first + 1) % count], strength * part),
        ]
    }

    fn look(self) -> Look {
        match self {
            Joy => Look {
                face: &[
                    (lip_corner_puller_l, 1.),
                    (lip_corner_puller_r, 0.86),
                    (cheek_raiser, 0.8),
                    (upper_lip_raiser_l, 0.16),
                    (upper_lip_raiser_r, 0.1),
                    (jaw_drop, 0.1),
                    (lid_tightener, 0.22),
                    (inner_brow_raiser, 0.15),
                    (outer_brow_raiser_l, 0.15),
                    (outer_brow_raiser_r, 0.08),
                ],
                head: [0., -0.02, 0.045],
                rise: 0.35,
                fall: 0.9,
            },
            Anger => Look {
                face: &[
                    (brow_lowerer, 0.75),
                    (upper_lid_raiser, 0.8),
                    (lid_tightener, 0.55),
                    (nose_wrinkler, 0.3),
                    (upper_lip_raiser_l, 0.26),
                    (upper_lip_raiser_r, 0.1),
                    (lip_pressor, 0.6),
                    (lip_corner_depressor, 0.3),
                    (chin_raiser, 0.25),
                ],
                head: [0., 0.07, 0.],
                rise: 0.25,
                fall: 0.9,
            },
            Fear => Look {
                face: &[
                    (inner_brow_raiser, 1.),
                    (outer_brow_raiser_l, 0.45),
                    (outer_brow_raiser_r, 0.3),
                    (brow_lowerer, 0.45),
                    (upper_lid_raiser, 1.),
                    (lid_tightener, 0.25),
                    (lip_stretcher, 0.75),
                    (lower_lip_depressor, 0.3),
                    (jaw_drop, 0.2),
                ],
                head: [0., -0.06, 0.02],
                rise: 0.16,
                fall: 0.7,
            },
            Surprise => Look {
                face: &[
                    (inner_brow_raiser, 0.9),
                    (outer_brow_raiser_l, 1.),
                    (outer_brow_raiser_r, 0.8),
                    (upper_lid_raiser, 0.8),
                    (jaw_drop, 0.5),
                    (lip_funneler, 0.15),
                ],
                head: [0., -0.05, 0.],
                rise: 0.1,
                fall: 0.45,
            },
            Pain => Look {
                face: &[
                    (brow_lowerer, 0.7),
                    (inner_brow_raiser, 0.3),
                    (eyes_closed, 0.08),
                    (cheek_raiser, 0.85),
                    (lid_tightener, 0.85),
                    (nose_wrinkler, 0.55),
                    (upper_lip_raiser_l, 0.55),
                    (upper_lip_raiser_r, 0.3),
                    (lip_stretcher, 0.6),
                    (lower_lip_depressor, 0.35),
                    (jaw_drop, 0.16),
                ],
                head: [0.07, 0.08, 0.06],
                rise: 0.12,
                fall: 0.6,
            },
            Effort => Look {
                face: &[
                    (brow_lowerer, 0.5),
                    (lid_tightener, 0.6),
                    (cheek_raiser, 0.35),
                    (nose_wrinkler, 0.35),
                    (upper_lip_raiser_l, 0.3),
                    (upper_lip_raiser_r, 0.2),
                    (lip_stretcher, 0.45),
                    (lower_lip_depressor, 0.6),
                ],
                head: [0., 0.03, 0.],
                rise: 0.1,
                fall: 0.4,
            },
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Level {
    wanted: f64,
    /// For how many more seconds.
    hold: f64,
    /// Each follows the one before, so that nothing starts with a jerk and the eyes lead.
    drive: f64,
    eyes: f64,
    mouth: f64,
}

/// How long a lid takes to fall and to rise, in seconds.
const BLINK: [f64; 2] = [0.09, 0.19];

#[derive(Default)]
pub struct Face {
    pub weights: Weights,
    /// How talk and mood turn the head, nod it down and tilt it, in radians.
    pub head: [f64; 3],
    moods: [Level; Mood::ALL.len()],
    line: Option<(Line, f64)>,
    clock: f64,
    /// Since the next blink began, so below zero until then, and how many there were.
    lid: f64,
    blinks: f64,
    /// How far a blink has shut the lids, 0 to 1.
    pub blink: f64,
}

/// A pose at one instant of an exchange, already eased on the combat
/// clock. Sampling it never restarts a blink, word or lasting mood.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reaction {
    pub effort: f64,
    pub pain: f64,
    pub fear: f64,
    pub anger: f64,
    pub flinch: f64,
}

/// What happens to somebody, as far as a face answers it.
#[derive(Default)]
pub struct Events {
    /// A hit lands now, and whether nobody was fighting before.
    pub hurt: bool,
    pub startled: bool,
    pub strikes: bool,
    pub guards: bool,
    /// How close somebody is to a blow they wind up for, 0 to 1.
    pub threat: f64,
    /// Hauls or dodges.
    pub strains: bool,
    /// Falls from high enough to be afraid of it.
    pub plunges: bool,
    /// Has little health left.
    pub weak: bool,
    /// Is with an animal or meets somebody they greet.
    pub greets: bool,
}

/// Something between -1 and 1 that never repeats soon, for a clock in seconds.
fn drift(t: f64) -> f64 {
    0.6 * (t * 0.83).sin() + 0.4 * (t * 1.97 + 1.3).sin()
}

impl Face {
    /// Have a mood for so many seconds. A weaker one of the same kind does not end it early.
    pub fn feel(&mut self, mood: Mood, strength: f64, seconds: f64) {
        let level = &mut self.moods[mood as usize];
        if level.hold <= 0. || strength >= level.wanted {
            level.wanted = strength;
            level.hold = level.hold.max(seconds);
        }
    }

    pub fn answer(&mut self, to: &Events) {
        if to.hurt {
            self.lid = self.lid.max(0.);
            self.feel(Pain, 1., if to.startled { 0.7 } else { 0.5 });
            if to.startled {
                self.feel(Surprise, 1., 0.12);
            }
        }
        for (now, mood, strength) in [
            (to.strikes, Effort, 1.),
            (to.strains, Effort, 0.7),
            (to.guards, Anger, 0.6),
            (to.threat > 0., Anger, 0.5 + 0.5 * to.threat),
            (to.plunges, Fear, 1.),
            (to.weak, Pain, 0.35),
            (to.greets, Joy, 0.8),
        ] {
            if now {
                self.feel(mood, strength, 0.25);
            }
        }
    }

    pub fn say(&mut self, line: Line) {
        self.line = Some((line, 0.));
    }

    fn talks(&self) -> bool {
        self.line.is_some()
    }

    /// Whether it says nothing, and no mood comes or goes.
    #[cfg(target_arch = "wasm32")]
    pub fn settled(&self) -> bool {
        let there = |l: &Level| (l.mouth - if l.hold > 0. { l.wanted } else { 0. }).abs() < 0.01;
        !self.talks() && self.moods.iter().all(there)
    }

    /// `who` is from 0 to TAU and makes one face not do the same as the next one. Nobody who
    /// is `down` does anything but lie there.
    pub fn advance(&mut self, dt: f64, who: f64, down: f64, still: bool) {
        // Once in 2 to 6 seconds. Nobody begins with a blink.
        let wait = -4. - 2. * drift(2.3 * self.blinks + who);
        if self.clock == 0. {
            self.lid = wait;
        }
        self.clock += dt;
        for (level, mood) in self.moods.iter_mut().zip(Mood::ALL) {
            let Look { rise, fall, .. } = mood.look();
            let wanted = if level.hold > 0. { level.wanted } else { 0. };
            level.hold -= dt;
            let toward = |now: f64, wanted: f64| {
                let seconds = if wanted > now { rise } else { fall } / 4.;
                now + (wanted - now) * (1. - (-dt / seconds).exp())
            };
            level.drive = toward(level.drive, wanted);
            level.eyes = toward(level.eyes, level.drive);
            level.mouth = toward(level.mouth, level.eyes);
        }
        if let Some((line, at)) = &mut self.line {
            *at += dt;
            if *at > line.seconds() {
                self.line = None;
            }
        }
        if !still {
            let [fall, rise] = BLINK;
            self.blink = smooth(self.lid / fall) * smooth((fall + rise - self.lid) / rise);
            // They come more often while talking.
            let hurry = self.talks() && self.lid < 0.;
            self.lid += if hurry { 1.6 * dt } else { dt };
            if self.lid > fall + rise {
                self.lid = wait;
                self.blinks += 1.;
            }
        }
        (self.weights, self.head) = self.sample(who, down, still, Reaction::default());
    }

    /// Speech still shapes the mouth and the eyelids still follow the
    /// gaze. A paired pose uses the weights and owns its own head turn.
    pub fn sample(
        &self,
        who: f64,
        down: f64,
        still: bool,
        reaction: Reaction,
    ) -> (Weights, [f64; 3]) {
        let t = self.clock + 7. * who;
        let mut moods = self.moods;
        for (mood, amount) in [
            (Effort, reaction.effort),
            (Pain, reaction.pain),
            (Fear, reaction.fear),
            (Anger, reaction.anger),
        ] {
            let level = &mut moods[mood as usize];
            level.eyes = level.eyes.max(amount);
            level.mouth = level.mouth.max(amount);
        }
        let alive = |x: f64| if still { 0. } else { drift(x) };
        let mirror = who > TAU / 2.;
        let mut weights = [0.; MOVES.len()];
        let mut head = [0.; 3];
        // Two moods at once are a mix, not both of them.
        let all = moods.iter().map(|level| level.eyes).sum::<f64>().max(1.);
        for (level, mood) in moods.iter().zip(Mood::ALL) {
            if level.eyes + level.mouth < 1e-3 {
                continue;
            }
            let look = mood.look();
            for (i, &(part, w)) in look.face.iter().enumerate() {
                let level = if part.mouth() {
                    level.mouth
                } else {
                    level.eyes
                };
                let part = if mirror { part.mirrored() } else { part };
                // No muscle holds still.
                let w = w * (1. + 0.13 * alive(1.3 * t + 2.1 * i as f64));
                weights[part as usize] += w * level / all;
            }
            for (sum, turn) in head.iter_mut().zip(look.head) {
                *sum += turn * level.eyes / all * if mirror { -1. } else { 1. };
            }
            // A nod has no other side.
            if mirror {
                head[1] += 2. * look.head[1] * level.eyes / all;
            }
        }
        // Brows are never quite at rest.
        let calm = 1. - moods.iter().map(|l| l.eyes).fold(0., f64::max).min(1.);
        for (part, much, phase) in [
            (inner_brow_raiser, 0.09, 0.),
            (outer_brow_raiser_l, 0.1, 0.4),
            (outer_brow_raiser_r, 0.07, 0.7),
            (lip_pressor, 0.12, 11.),
        ] {
            weights[part as usize] += calm * much * (alive(0.6 * t + phase) - 0.3).max(0.);
        }
        if let Some((line, at)) = &self.line {
            let mouth = line.mouth(*at);
            let stress = line.stress(*at);
            let talk = smooth(at / 0.15) * smooth((line.seconds() - at) / 0.2);
            // Words own the mouth. A trace of the mood stays, so one hears somebody smile.
            for (part, w) in weights.iter_mut().enumerate().take(cheek_raiser as usize) {
                *w *= 1. - if part == jaw_drop as usize { 1. } else { 0.7 } * talk;
            }
            weights[jaw_drop as usize] += mouth.jaw;
            weights[tongue_up as usize] += mouth.tongue[0];
            weights[tongue_out as usize] += mouth.tongue[1];
            for &(part, w) in &mouth.lips {
                weights[part as usize] += w;
            }
            // `lips_toward` closes what `jaw_drop` opens. What else parts lips has to stop.
            for part in [
                upper_lip_raiser_l,
                upper_lip_raiser_r,
                lower_lip_depressor,
                lip_funneler,
            ] {
                weights[part as usize] *= 1. - mouth.shut;
            }
            weights[lips_toward as usize] = mouth.shut * weights[jaw_drop as usize];
            weights[lip_pressor as usize] += 0.45 * mouth.shut;
            for part in [inner_brow_raiser, outer_brow_raiser_l, outer_brow_raiser_r] {
                weights[part as usize] += 0.28 * stress * calm;
            }
            head[0] += 0.03 * talk * alive(1.9 * t);
            head[1] += 0.045 * stress + 0.02 * talk * alive(1.5 * t + 2.);
            head[2] += 0.025 * talk * alive(1.3 * t + 5.);
        }
        for w in &mut weights {
            *w = (*w * (1. - down)).clamp(0., 1.);
        }
        // Lids that are open wider have further to go, and tight ones less.
        let shut = self
            .blink
            .max(reaction.flinch)
            .max(weights[eyes_closed as usize])
            .max(down);
        weights[eyes_closed as usize] = 0.;
        let [upper, lower] = lids(&weights);
        weights[eyes_closed as usize] = (shut * (1. - (upper - lower) / LIDS[0].1)).max(0.);
        // A jaw that nobody holds.
        weights[jaw_drop as usize] += 0.12 * down;
        (weights, head.map(|turn| turn * (1. - down)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::speech::Sound;

    fn run(face: &mut Face, seconds: f64, who: f64) {
        for _ in 0..(seconds * 60.) as usize {
            face.advance(1. / 60., who, 0., false);
        }
    }

    #[test]
    fn the_names_are_those_of_the_table() {
        let table: serde_json::Value =
            serde_json::from_str(include_str!("../vesper/expressions.json")).unwrap();
        let names = table["moves"].as_array().unwrap().iter();
        let names: Vec<_> = names.map(|m| m["name"].as_str().unwrap()).collect();
        assert_eq!(names, MOVES);
    }

    #[test]
    fn a_mood_comes_holds_and_goes() {
        for mood in Mood::ALL {
            let mut face = Face::default();
            face.feel(mood, 1., 2.);
            let (part, height) = mood.look().face[0];
            face.advance(1. / 60., 1., 0., false);
            assert!(
                face.weights[part as usize] < 0.35 * height,
                "{mood:?} jumps"
            );
            run(&mut face, 1.9, 1.);
            assert!(face.weights[part as usize] > 0.8 * height, "{mood:?}");
            let before = face.weights;
            run(&mut face, 0.1, 1.);
            assert_ne!(face.weights, before, "{mood:?} is frozen");
            run(&mut face, 5., 1.);
            assert!(face.moods[mood as usize].mouth < 0.01, "{mood:?} stays");
        }
    }

    #[test]
    fn two_people_are_not_uneven_on_the_same_side() {
        let lead = |who| {
            let mut face = Face::default();
            face.feel(Mood::Joy, 1., 9.);
            run(&mut face, 3., who);
            face.weights[lip_corner_puller_l as usize] - face.weights[lip_corner_puller_r as usize]
        };
        assert!(lead(1.) > 0.02 && lead(5.) < -0.02);
    }

    #[test]
    fn the_pad_mixes_neighbours() {
        assert_eq!(Mood::at(0., 0.).map(|m| m.1), [0., 0.]);
        assert_eq!(Mood::at(2., 0.)[0], (Joy, 1.));
        let [(a, x), (b, y)] = Mood::at(-0.5, -1e-9);
        assert!((a, b) == (Anger, Pain) && (x - 0.5).abs() < 1e-6 && y < 1e-6);
        // Between the last one and the first.
        let [(a, x), (b, y)] = Mood::at(0.75_f64.sqrt(), -0.5);
        assert!((a, b) == (Effort, Joy) && (x - 0.5).abs() < 1e-9 && (y - 0.5).abs() < 1e-9);
    }

    #[test]
    fn blinks_close_the_eye_whatever_the_face_does() {
        for mood in Mood::ALL {
            let mut face = Face::default();
            face.feel(mood, 1., 60.);
            let mut shut = 0;
            for frame in 0..60 * 20 {
                face.advance(1. / 60., 1., 0., false);
                assert!(frame > 90 || face.blink == 0., "{mood:?} begins with one");
                if face.blink > 0.98 {
                    shut += 1;
                    let [upper, lower] = lids(&face.weights);
                    assert!((upper - lower - LIDS[0].1).abs() < 0.4, "{mood:?}");
                }
            }
            assert!(
                (3..40).contains(&shut),
                "{mood:?}: {shut} frames in 20 seconds"
            );
        }
    }

    /// Both lips of a model we ship: how far apart they are at rest in millimetres, and how
    /// much farther each movement takes them.
    fn lips(name: &str) -> (f64, Weights) {
        let skin = crate::rig_fixture::face(name);
        let (rest, jaw) = (&skin.points, skin.key("jaw_drop").unwrap());
        // Beside the dip in the middle, the lowest point that stays and the highest that goes
        // with the jaw.
        let middle = || (0..rest.len()).filter(|&i| (rest[i].x - 0.008).abs() < 0.002);
        let front = middle().filter(|&i| jaw[i].y < -0.008).map(|i| rest[i].z);
        let front = front.fold(0., f64::max);
        let near = |i: &usize| (front - rest[*i].z).abs() < 0.006;
        let high = |&a: &usize, &b: &usize| rest[a].y.total_cmp(&rest[b].y);
        let lower = middle().filter(near).filter(|&i| jaw[i].y < -0.008);
        let lower = lower.max_by(high).unwrap();
        let upper = middle().filter(near);
        let upper = upper.filter(|&i| rest[i].y > rest[lower].y - 0.001 && jaw[i].y > -0.004);
        let upper = upper.min_by(high).unwrap();
        let apart = |of: &Vec<glam::DVec3>| 1000. * (of[upper].y - of[lower].y);
        let each = MOVES.iter().map(|name| skin.key(name).map_or(0., apart));
        let each: Vec<f64> = each.collect();
        (apart(rest), each.try_into().unwrap())
    }

    #[test]
    fn lips_of_both_models_meet_on_p_b_and_m_in_every_mood_and_open_on_a() {
        for name in ["kael", "lyra"] {
            let (rest, each) = lips(name);
            for mood in Mood::ALL {
                let line = Line::read("[AA P AA B AA M AA]");
                let sounds: Vec<_> = line.sounds().collect();
                let mut face = Face::default();
                face.feel(mood, 1., 9.);
                run(&mut face, 2., 1.);
                face.say(line);
                let mut next = sounds.iter();
                let mut wanted = next.next();
                while let Some(&(sound, at)) = wanted {
                    face.advance(1. / 240., 1., 0., false);
                    if face.line.as_ref().unwrap().1 < at {
                        continue;
                    }
                    let open: f64 = each.iter().zip(face.weights).map(|(e, w)| e * w).sum();
                    let gap = rest + open;
                    match sound {
                        Sound::Aa => assert!(open > 4., "{name} {mood:?}: {open:.1} mm"),
                        Sound::Rest => {}
                        _ => assert!(gap < 1., "{name} {mood:?} {sound:?}: {gap:.1} mm apart"),
                    }
                    wanted = next.next();
                }
            }
        }
    }

    #[test]
    fn contact_keeps_speech_and_blinks_on_their_own_clock() {
        let mut face = Face::default();
        let line = Line::read("[AA P AA]");
        let closed = line
            .sounds()
            .find(|(s, _)| matches!(s, Sound::P))
            .unwrap()
            .1;
        face.say(line);
        face.advance(closed, 1., 0., false);
        let base = (face.weights, face.head);
        let contact = Reaction {
            pain: 0.9,
            flinch: 1.,
            ..Reaction::default()
        };
        let (wince, _) = face.sample(1., 0., false, contact);
        let [upper, lower] = lids(&wince);
        assert!((upper - lower - LIDS[0].1).abs() < 0.4);
        assert!(wince[brow_lowerer as usize] > base.0[brow_lowerer as usize]);
        assert_eq!(wince[jaw_drop as usize], base.0[jaw_drop as usize]);
        assert_eq!(face.sample(1., 0., false, contact).0, wince);
        assert_eq!(face.sample(1., 0., false, Reaction::default()), base);
        assert_eq!((face.weights, face.head), base);
        assert_eq!(face.line.as_ref().unwrap().1, closed);
    }

    #[test]
    fn who_is_down_has_closed_eyes_and_no_mood() {
        let mut face = Face::default();
        face.feel(Mood::Anger, 1., 9.);
        face.say(crate::speech::Line::read("No more of this"));
        face.advance(0.5, 1., 1., false);
        let mut expected = [0.; MOVES.len()];
        expected[eyes_closed as usize] = 1.;
        expected[jaw_drop as usize] = 0.12;
        assert_eq!(face.weights, expected);
    }

    #[test]
    fn a_still_face_at_rest_is_the_face_of_the_model() {
        let mut face = Face::default();
        face.advance(3., 1., 0., true);
        assert_eq!(face.weights, [0.; MOVES.len()]);
    }

    #[test]
    fn a_hit_hurts_and_somebody_who_did_not_expect_it_is_startled_first() {
        let mut face = Face::default();
        face.answer(&Events {
            hurt: true,
            startled: true,
            ..Default::default()
        });
        run(&mut face, 0.1, 1.);
        let brows = face.weights[outer_brow_raiser_l as usize];
        run(&mut face, 0.4, 1.);
        assert!(brows > 0.2 && face.weights[outer_brow_raiser_l as usize] < brows / 2.);
        assert!(face.weights[nose_wrinkler as usize] > 0.4);
    }
}
