//! Extract compact acoustic controls from already prepared physical room
//! state. Called solely by the opt-in, rate-limited audio frame endpoint.
use super::*;
use crate::audio_layout;
use distributed_game_world::sound::ForgeAudio;
use game_sim::mobpit::living;

fn location(origin: (u32, i32, i32), room: (i32, i32), local: [f32; 2], level: f32) -> Vector3 {
    let size = f64::from(ROOM_SIZE);
    Vector3::new(
        f64::from(room.0 - origin.1) * size + f64::from(local[0]),
        f64::from(level),
        -f64::from(room.1 - origin.2) * size - f64::from(local[1]),
    )
}

fn pan(delta: Vector3, right: Vector3) -> f32 {
    let horizontal = Vector3::new(delta.x, 0., delta.z);
    right.dot(horizontal.normalize_or_zero()).clamp(-1., 1.) as f32
}

/// Keep a landing across the gap between two sound frames. The listener
/// follows the owner and the panning follows the camera, even in portrait.
#[derive(Default)]
pub(super) struct Footfalls {
    recent: [Option<Step>; audio_layout::IMPACT_SLOTS],
    next: u32,
    voice: u8,
}

#[derive(Clone, Copy)]
struct Step {
    id: u32,
    code: u8,
    force: f32,
    offset: Vector3,
    age: f32,
}

impl Footfalls {
    pub fn begin(&mut self, dt: f32) {
        if self.voice == 0 {
            self.recent.fill(None);
        }
        self.voice = 0;
        for step in self.recent.iter_mut().flatten() {
            step.age += dt;
        }
    }

    pub fn listen(&mut self, voice: u8) {
        self.voice = voice;
    }

    pub fn add(&mut self, surface: u8, force: f32, offset: Vector3) {
        let code = self.voice + surface;
        // A diagonal trot lands on two feet together. Give it one attack.
        if self.recent[0].is_some_and(|hit| hit.age < 0.051) {
            return;
        }
        self.recent.rotate_right(1);
        // Exact even u24 IDs. Street impacts use odd IDs.
        self.next = (self.next + 2) & 0xff_ffff;
        self.next = self.next.max(2);
        self.recent[0] = Some(Step {
            id: self.next,
            code,
            force,
            offset,
            age: 0.,
        });
    }

    pub fn write(&self, right: Vector3, frame: &mut [f32]) {
        if self.voice == 0 {
            return;
        }
        // Always give traffic first choice of the three impact slots.
        let empty = frame[audio_layout::IMPACT_START..]
            .as_chunks_mut::<{ audio_layout::IMPACT_WIDTH }>()
            .0
            .iter_mut()
            .filter(|row| row[0] == 0.);
        let fresh =
            self.recent.iter().flatten().filter(|hit| {
                hit.age < 0.095 && hit.code & !audio_layout::paw::SURFACE == self.voice
            });
        for (row, hit) in empty.zip(fresh) {
            *row = [
                hit.id as f32,
                -f32::from(hit.code),
                hit.force,
                hit.offset.length() as f32,
                pan(hit.offset, right),
            ];
        }
    }
}

pub(super) fn append_water(
    inner: &Inner,
    env: &Environment,
    eye: Vector3,
    right: Vector3,
    frame: &mut [f32],
) {
    let Some(origin) = inner.focus else { return };
    let listener = inner.follow;
    // The nearest two active curtains, ranked by radiated energy rather
    // than room order. Stable signed room keys break equal-distance ties.
    let mut best = [(0_f32, (i32::MAX, i32::MAX), [0_f32; 3]); 2];
    for (&key, room) in &inner.rooms {
        let Some(fall) = &room.waterfall else {
            continue;
        };
        let (Some(point), Some([flow, solid])) = (fall.site(), fall.conditions()) else {
            continue;
        };
        let strength = flow.clamp(0., 1.) * (1. - solid.clamp(0., 1.)).powi(2);
        if strength < 0.001 {
            continue;
        }
        let level = room.living.field.at(living::uv(point));
        let delta = location(origin, key, point, level) - listener;
        let distance = delta.length() as f32;
        if distance > 64. {
            continue;
        }
        let score = strength / (1. + (distance / 7.).powi(2)).sqrt();
        let entry = (score, key, [strength, distance, pan(delta, right)]);
        for i in 0..best.len() {
            if score > best[i].0 || (score == best[i].0 && key < best[i].1) {
                if i == 0 {
                    best[1] = best[0];
                }
                best[i] = entry;
                break;
            }
        }
    }
    for (slot, (_, _, values)) in frame[audio_layout::CONTACT_END..audio_layout::FALL_END]
        .as_chunks_mut::<3>()
        .0
        .iter_mut()
        .zip(best)
    {
        *slot = values;
    }
    frame[audio_layout::FALL_END..audio_layout::SURF_END].copy_from_slice(&env.surf.sound_wash(
        &inner.rooms,
        origin,
        listener,
        right,
        inner.clock.seconds,
    ));

    // Use the same water-relative velocity as the pressure wave. A boat
    // adrift on a moving river adds very little wash of its own.
    let mut skiff = 0.;
    let mut skiff_pan = 0.;
    for boat in &inner.vessels {
        let delta = boat.position - listener;
        let distance = delta.length() as f32;
        if distance > 24. {
            continue;
        }
        let speed = boat.velocity[0].hypot(boat.velocity[1]);
        let energy = ((speed - 0.12) / 5.5).clamp(0., 1.) / (1. + (distance / 4.5).powi(2));
        skiff += energy;
        skiff_pan += energy
            * if distance < 1.8 {
                0.
            } else {
                pan(delta, right)
            };
    }
    frame[audio_layout::SURF_END..audio_layout::SKIFF_END].copy_from_slice(&[
        skiff.min(1.),
        if skiff > 0. { skiff_pan / skiff } else { 0. },
    ]);

    // The physical diver can be underwater while the orbit camera is
    // above water. The horizontal diving pose places the ears close to
    // the carried feet; surface swimmers retain their normal hearing.
    let camera_depth = env.camera_water_depth(eye);
    let body_depth = if inner.clock.travel == living::DIVE {
        inner.rooms.get(&(origin.1, origin.2)).map_or(0., |room| {
            let [x, y, z] = inner.clock.feet;
            let p = [x, y];
            let (owner, local) = living::water_owner(&room.context, p);
            let field = inner
                .rooms
                .get(&(owner.x, owner.y))
                .map_or(room.living.field, |r| r.living.field);
            field.at(living::uv(local)) - (z + 0.42)
        })
    } else {
        0.
    };
    frame[audio_layout::SKIFF_END..audio_layout::WATER_END].copy_from_slice(&[
        (camera_depth.max(body_depth) / 0.65).clamp(0., 1.),
        (inner.player_velocity[0].hypot(inner.player_velocity[1]) / 3.).clamp(0., 1.),
    ]);
    // Select at most two audible workshops using the authority-smoothed
    // animation state. The room hash is stable across a renderer remount.
    // The rocket's rising altitude also increases its acoustic distance.
    let mut workshops =
        [(0_f32, (i32::MAX, i32::MAX), ForgeAudio::default()); audio_layout::FORGE_SLOTS];
    for (&key, room) in &inner.rooms {
        let (Some(foundry), Some(site)) = (&room.foundry, room.living.sites.smithy) else {
            continue;
        };
        let (work, height) = foundry.sound_state();
        let level = room.terrain.surface(site[0], site[1]).map_or(0., |g| g.0);
        let delta = location(origin, key, site, level + height) - listener;
        let distance = delta.length() as f32;
        let source = ForgeAudio {
            id: game_sim::grid::mix(room.context.seed, 0x3c815, key.0, key.1).max(1),
            stage: work.stage,
            elapsed: work.elapsed,
            cycle: (inner.clock.seconds - f64::from(work.elapsed)).rem_euclid(65536.) as f32,
            heat: work.heat,
            liquid: work.liquid,
            distance,
            pan: pan(delta, right),
        };
        let Some(voice) = source.source(0.) else {
            continue;
        };
        let score = voice.gain * voice.intensity;
        for i in 0..workshops.len() {
            if score > workshops[i].0 || (score == workshops[i].0 && key < workshops[i].1) {
                if i == 0 {
                    workshops[1] = workshops[0];
                }
                workshops[i] = (score, key, source);
                break;
            }
        }
    }
    for (slot, (_, _, source)) in frame[audio_layout::WATER_END..audio_layout::ROAD_START]
        .as_chunks_mut::<{ audio_layout::FORGE_WIDTH }>()
        .0
        .iter_mut()
        .zip(workshops)
    {
        *slot = [
            (source.id & 0xffff) as f32,
            (source.id >> 16) as f32,
            f32::from(source.stage),
            source.elapsed,
            source.cycle,
            source.heat,
            source.liquid,
            source.distance,
            source.pan,
        ];
    }
}
