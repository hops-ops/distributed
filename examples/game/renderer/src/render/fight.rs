//! Drive the two existing room avatars from the same accepted input history.
//! The regular city camera, physics and root transforms stay in place.
use super::{sparring::status, Body, Drawn, GpuApp, HashMap, Vector3};
use crate::sparring::{Bank, Director};
use game_sim::mobpit::{
    fight::Playback,
    sparring::{Bout, HZ},
};

/// The shared playback frame can face the opposite direction to this
/// actor. Keep the real facing for locomotion on release.
#[derive(serde::Deserialize)]
pub(super) struct Binding {
    key: String,
    side: usize,
    yaw: f64,
}

#[derive(Default)]
pub(super) struct Fights {
    bank: Option<Bank>,
    tracks: HashMap<String, Track>,
}

struct Track {
    director: Director,
    bout: Bout,
    frame: Playback,
    actors: [Option<String>; 2],
    offsets: [Vector3; 2],
    mobile: bool,
    yaw: f64,
    time: f64,
}

impl Fights {
    pub fn bank(&self) -> Option<&Bank> {
        self.bank.as_ref()
    }

    pub fn install(&mut self, bytes: Vec<u8>) -> Result<(), String> {
        self.bank = Some(Bank::parse(bytes)?);
        Ok(())
    }

    pub fn observe(&mut self, key: &str, bytes: &[u8]) -> Result<String, String> {
        let frame = Playback::decode(bytes).ok_or("Invalid fight checkpoint")?;
        let mut latest = frame.base.clone();
        for &input in frame.inputs() {
            latest.step([input, 0]);
        }
        let track = self.tracks.entry(key.into()).or_insert_with(|| Track {
            director: Director::default(),
            bout: frame.base.clone(),
            frame: frame.clone(),
            actors: [None, None],
            mobile: false,
            yaw: 0.,
            offsets: [Vector3::ZERO; 2],
            time: f64::from(frame.tick()),
        });
        if track.bout.tick < frame.base.tick
            || track.bout.tick > frame.tick()
            || track.bout.tick == frame.base.tick && track.bout != frame.base
        {
            // An incoming swing can rebase at contact after the player
            // moved. A late baseline or reconnect takes the same path.
            track.bout = frame.base.clone();
            track.director = Director::default();
            track.time = f64::from(frame.tick());
        }
        track.offsets = if let Some(run) = latest.run {
            run.positions(f64::from(latest.players[0].age))
                .map(|[x, z]| Vector3::new(x, 0., z))
        } else {
            latest
                .room_positions()
                .map(|mm| Vector3::Z * (f64::from(mm) * 0.001))
        };
        track.frame = frame;
        Ok(status(&latest))
    }

    pub fn bind(&mut self, binding: &Binding, actor: &Drawn) {
        if let Some(track) = self.tracks.get_mut(&binding.key) {
            if let Some(slot) = track.actors.get_mut(binding.side) {
                *slot = Some(actor.k.clone());
                track.yaw = binding.yaw;
                if binding.side == 0 {
                    track.mobile = actor.street_free;
                }
            }
        }
    }

    pub fn draw(
        &mut self,
        gpu: &mut GpuApp,
        bodies: &mut HashMap<String, Body>,
        ms: f64,
        reduced: bool,
    ) -> Result<(), String> {
        let Some(bank) = &self.bank else {
            return Ok(());
        };
        self.tracks
            .retain(|_, t| t.actors.iter().any(Option::is_some));
        if self.tracks.is_empty() {
            return Ok(());
        }
        let scene = gpu.scene_mut();
        for t in self.tracks.values_mut() {
            let [Some(a), Some(b)] = std::mem::take(&mut t.actors) else {
                continue;
            };
            let [Some(owner), Some(partner)] = bodies.get_disjoint_mut([&a, &b]) else {
                continue;
            };
            let (Some(p), Some(q)) = (&mut owner.avatar, &mut partner.avatar) else {
                continue;
            };
            let rigs = [p.measurements(scene)?, q.measurements(scene)?];
            t.director.set_outfits([p.outfit_scale(), q.outfit_scale()]);
            t.director.confirm_knockout(t.frame.knockout);
            // Keep up with a burst of several confirmed ticks. Between them
            // only sample the last segment, without predicting another hit.
            let end = f64::from(t.frame.tick());
            let elapsed = ms.clamp(0., 100.) * 0.001;
            let rate = 1. + (end - t.time - 0.45).clamp(-0.12, 0.38);
            t.time = (t.time + elapsed * f64::from(HZ) * rate).clamp((end - 1.).max(0.), end + 1.);
            while t.bout.winner.is_none()
                && t.bout.tick < t.frame.tick()
                && f64::from(t.bout.tick + 1) <= t.time
            {
                let i = (t.bout.tick - t.frame.base.tick) as usize;
                let inputs = [t.frame.inputs()[i], 0];
                if t.bout.run.is_some() {
                    t.bout.step(inputs);
                } else {
                    t.director.step(bank, &mut t.bout, &rigs, inputs);
                }
            }
            let stopped = t.bout.hit_stop > 0 || t.bout.winner.is_some() || t.bout.tick == 0;
            let alpha = if stopped {
                0.
            } else {
                (t.time - f64::from(t.bout.tick)).clamp(0., 1.)
            };
            let clock = (if t.bout.hit_stop > 0 {
                f64::from(t.bout.feedback.tick)
            } else {
                f64::from(t.bout.tick) + alpha
            }) / f64::from(HZ);
            let mut poses = if let Some(run) = t.bout.run {
                let age = f64::from(t.bout.players[0].age) + alpha;
                crate::sparring::clothesline::sample(bank, &rigs, run, age)
            } else {
                t.director.sample(bank, &t.bout, &rigs, alpha)
            };
            partner.down_in_fight = poses[1].knocked_out;
            // In the lab both skeletons start at the same mounting point.
            // Here each already has its own authoritative root, which can
            // be ahead of the pose by a tick. Subtract the corresponding
            // snapshot positions, including the travel during a throw.
            for (i, ((avatar, pose), offset)) in [p, q]
                .into_iter()
                .zip(poses.iter_mut())
                .zip(t.offsets)
                .enumerate()
            {
                if i == 0 && t.mobile {
                    continue;
                }
                pose.frame.hips -= offset;
                avatar.street_pose(scene, pose, clock, Vector3::ZERO, t.yaw)?;
                avatar.practice_effects(scene, pose, reduced)?;
            }
        }
        Ok(())
    }
}
