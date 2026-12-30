//! Shared Vesper control poses. The compiler stores 0.1 mm pelvis offsets
//! followed by 22 signed-normalized xyzw rotations. There are no skeletons,
//! skin weights or per-avatar track copies here. See vesper/motion/pack.mjs.
#[cfg(target_arch = "wasm32")]
use distributed_game_three::three_rs_wasm::math::{Quaternion, Vector3};
#[cfg(not(target_arch = "wasm32"))]
use glam::{DQuat as Quaternion, DVec3 as Vector3};

const BANK: &[u8] = include_bytes!("../vesper/motion/poses.bin");
pub const NAMES: [&str; 22] = [
    "hips",
    "spine_1",
    "spine_2",
    "spine_3",
    "neck",
    "head",
    "right_shoulder",
    "right_arm",
    "right_elbow",
    "right_hand",
    "left_shoulder",
    "left_arm",
    "left_elbow",
    "left_hand",
    "right_leg",
    "right_knee",
    "right_foot",
    "right_toe_base",
    "left_leg",
    "left_knee",
    "left_foot",
    "left_toe_base",
];
pub(crate) const SIZE: usize = 6 + NAMES.len() * 8;

#[derive(Clone, Copy, Debug)]
pub enum Clip {
    Idle,
    Walk,
    Run,
    BackWalk,
    BackRun,
    LeftWalk,
    RightWalk,
    LeftRun,
    RightRun,
    Jog,
    Guard,
    Takeoff,
    Air,
    Land,
    Strike,
    Recover,
    Hit,
    Death,
}

#[derive(Clone, Copy)]
pub struct Frame {
    pub hips: Vector3,
    pub q: [Quaternion; NAMES.len()],
}

impl Frame {
    fn read(offset: usize) -> Self {
        Self::decode(&BANK[offset..offset + SIZE])
    }

    pub(crate) fn decode(bytes: &[u8]) -> Self {
        let scalar = |i| f64::from(i16::from_le_bytes([bytes[i], bytes[i + 1]]));
        let hips = Vector3::new(scalar(0), scalar(2), scalar(4)) / 10000.;
        let q = std::array::from_fn(|i| {
            let k = 6 + 8 * i;
            Quaternion::from_xyzw(scalar(k), scalar(k + 2), scalar(k + 4), scalar(k + 6))
                .normalize()
        });
        Self { hips, q }
    }

    pub fn blend(&mut self, other: &Self, amount: f64) {
        self.hips = self.hips.lerp(other.hips, amount);
        for (q, target) in self.q.iter_mut().zip(&other.q) {
            *q = q.slerp(*target, amount);
        }
    }
}

impl Clip {
    fn entry(self) -> (usize, usize, f64) {
        let i = self as usize * 12;
        let word = |j: usize| BANK[j..j + 4].try_into().unwrap();
        (
            u32::from_le_bytes(word(i)) as usize,
            u32::from_le_bytes(word(i + 4)) as usize,
            f32::from_le_bytes(word(i + 8)).into(),
        )
    }

    pub fn duration(self) -> f64 {
        self.entry().2
    }

    /// One-shots clamp at their end pose. Loops blend across the seam.
    pub fn sample(self, phase: f64) -> Frame {
        let (base, count, _) = self.entry();
        let looping = !matches!(
            self,
            Self::Takeoff | Self::Land | Self::Strike | Self::Recover | Self::Hit | Self::Death
        );
        let t = if looping {
            phase.rem_euclid(1.) * count as f64
        } else {
            phase.clamp(0., 1.) * (count - 1) as f64
        };
        let first = t as usize % count;
        let mut frame = Frame::read(base + first * SIZE);
        if t.fract() > 0. {
            frame.blend(&Frame::read(base + (first + 1) % count * SIZE), t.fract());
        }
        frame
    }

    fn between(self, other: Self, phase: f64, amount: f64) -> Frame {
        if amount >= 0.999 {
            return other.sample(phase);
        }
        let mut frame = self.sample(phase);
        if amount > 0.001 {
            frame.blend(&other.sample(phase), amount);
        }
        frame
    }

    /// Heading relative to the body. All cycles begin on right contact, so
    /// a diagonal is a phase-aligned blend of two adjacent cardinal moves.
    pub fn stride(phase: f64, heading: f64, run: f64, fast: f64) -> Frame {
        let (left, forward) = heading.sin_cos();
        let side = left.abs() / (left.abs() + forward.abs());
        let lateral = || {
            if left > 0. {
                Self::LeftWalk.between(Self::LeftRun, phase, run)
            } else {
                Self::RightWalk.between(Self::RightRun, phase, run)
            }
        };
        if side >= 0.999 {
            return lateral();
        }
        let mut frame = if forward < 0. {
            Self::BackWalk.between(Self::BackRun, phase, run)
        } else {
            // The longer stride fades in before the walk has fully faded
            // out. Keep that contribution continuous through acceleration.
            let mut forward = Self::Walk.between(Self::Run, phase, run);
            if fast > 0. {
                forward.blend(&Self::Jog.sample(phase), fast);
            }
            forward
        };
        if side > 0.001 {
            frame.blend(&lateral(), side);
        }
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Clip::*;

    #[test]
    fn all_tracks_are_finite_and_match_the_redistribution_record() {
        let source: serde_json::Value =
            serde_json::from_str(include_str!("../vesper/motion/sources.json")).unwrap();
        assert_eq!(source["joints"], serde_json::json!(NAMES));
        let mut end = 0;
        for clip in [
            Idle, Walk, Run, BackWalk, BackRun, LeftWalk, RightWalk, LeftRun, RightRun, Jog, Guard,
            Takeoff, Air, Land, Strike, Recover, Hit, Death,
        ] {
            let record = &source["clips"][clip as usize];
            let (offset, count, _) = clip.entry();
            assert_eq!(record["name"], format!("{clip:?}"));
            assert_eq!(record["samples"], count);
            assert!(matches!(
                record["license"].as_str(),
                Some("CC0-1.0" | "CC-BY-4.0")
            ));
            assert_eq!(record["sha256"].as_str().unwrap().len(), 64);
            assert!(clip.duration() > 0.);
            assert!(offset >= end);
            end = offset + count * SIZE;
            for i in 0..count {
                let pose = Frame::read(offset + i * SIZE);
                assert!(pose.hips.length() < 1.6, "{clip:?} {i}");
                assert!(pose.q.iter().all(|q| q.is_normalized()));
            }
        }
        assert_eq!(end, BANK.len());
        assert!(end < 1024 * 1024);
    }

    #[test]
    fn adding_the_long_stride_preserves_the_walk_run_transition() {
        for step in 0..16 {
            let phase = f64::from(step) / 16.;
            let before = Clip::stride(phase, 0., 0.62, 0.);
            let after = Clip::stride(phase, 0., 0.62, 0.0001);
            for (a, b) in before.q.into_iter().zip(after.q) {
                assert!(a.dot(b).abs() > 0.9999999);
            }
        }
    }

    #[test]
    fn diagonals_loop_and_death_holds() {
        for i in 0..8 {
            let yaw = std::f64::consts::FRAC_PI_4 * i as f64;
            let a = Clip::stride(0., yaw, 0.7, 0.);
            let b = Clip::stride(1., yaw, 0.7, 0.);
            assert_eq!(a.q, b.q);
        }
        assert_eq!(Death.sample(1.).q, Death.sample(2.).q);
        assert!(Death.sample(1.).hips.y < -0.5);
    }
}
