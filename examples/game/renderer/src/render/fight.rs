//! Drive the two existing room avatars from the same accepted input history.
//! The regular city camera, physics and root transforms stay in place.
use super::{sparring::status, Body, Drawn, GpuApp, HashMap, Vector3};
use crate::sparring::{street::Stream, Bank};
use crate::traffic::ground;
use game_sim::mobpit::fight::Playback;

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
    ground_aim: f64,
}

struct Track {
    stream: Stream,
    presented: Option<f64>,
    actors: [Option<String>; 2],
    offsets: [Vector3; 2],
    mobile: bool,
    yaw: f64,
}

impl Fights {
    pub fn ground_aim(&self) -> f64 {
        self.ground_aim
    }

    pub fn presented(&self, key: &str) -> Option<f64> {
        self.tracks.get(key)?.presented
    }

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
            stream: Stream::new(&frame),
            presented: None,
            actors: [None, None],
            mobile: false,
            yaw: 0.,
            offsets: [Vector3::ZERO; 2],
        });
        track.stream.observe(frame, &latest);
        track.offsets = if let Some(run) = latest.run {
            run.positions(f64::from(latest.players[0].age))
                .map(|[x, z]| Vector3::new(x, 0., z))
        } else {
            latest
                .room_positions()
                .map(|mm| Vector3::Z * (f64::from(mm) * 0.001))
        };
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
        mut contacts: Option<(&[u64], &mut ground::Contacts)>,
        ms: f64,
        reduced: bool,
    ) -> Result<(), String> {
        self.ground_aim = 0.;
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
            t.presented = None;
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
            let scales = [p.outfit_scale(), q.outfit_scale()];
            t.stream
                .fit_run(bank, &rigs, scales, || q.chest_vertices(scene))?;
            let (mut poses, tick) = t.stream.draw(bank, &rigs, scales, ms);
            let clock = tick / f64::from(game_sim::mobpit::sparring::HZ);
            t.presented = Some(tick);
            if a == "controlled" || b == "controlled" {
                self.ground_aim = self.ground_aim.max(t.stream.ground_aim(&rigs, &poses));
            }
            partner.down_in_fight = poses[1].knocked_out;
            // In the lab both skeletons start at the same mounting point.
            // Here each already has its own authoritative root, which can
            // be ahead of the pose by a tick. Subtract the corresponding
            // snapshot positions, including the travel during a throw.
            let actors = [(p, &a, owner.root), (q, &b, partner.root)];
            for (i, (avatar, key, root)) in actors.into_iter().enumerate() {
                if i == 0 && t.mobile {
                    continue;
                }
                let pose = &mut poses[i];
                pose.frame.hips -= t.offsets[i];
                let reaction = crate::sparring::reaction(t.stream.presented_bout(), i, tick);
                avatar.street_pose(scene, pose, clock, t.yaw, reaction)?;
                avatar.practice_effects(scene, pose, reduced)?;
                if let Some((people, rows)) = &mut contacts {
                    let identity = ground::identity(key);
                    if let Some(slot) = people.iter().position(|&id| id == identity) {
                        let soles = avatar.soles(scene, root)?;
                        let node = scene.get(root).map_err(|e| e.to_string())?;
                        let world =
                            soles.map(|foot| foot.map(|p| node.position + node.quaternion * p));
                        ground::soles(rows, slot, world);
                    }
                }
            }
        }
        Ok(())
    }
}
