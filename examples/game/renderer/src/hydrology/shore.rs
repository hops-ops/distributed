//! The shoreline simulation outlives an individual meshed room. Pin every
//! resident room until focus changes, then recover old tiles by exact key.
//! Only the GPU copy is quantized. Drainage and ice integrate in f32.
use super::{phase, shore_field, PitRoomContext, RoomTerrain, HALF, ROOM_SIZE};
use distributed_game_world::water::{
    interaction::Impacts,
    shore::{FoamControls, ShoreForcing, ShoreTile},
    spectral::SeaState,
};
use std::collections::HashSet;

const SHORE_SIZE: usize = 40;
const SHORE_SLOTS: usize = 49;
const SHORE_LOOKUP: usize = 32 * 32;
const SHORE_CELLS: usize = SHORE_SIZE * SHORE_SIZE;
pub(crate) const PHASE_PERIOD: f32 = 32. * ROOM_SIZE;
const SHORE_STEP: f32 = 0.1;

struct RoomShore {
    ctx: PitRoomContext,
    touched: u64,
    resident: bool,
    last_step: Option<f32>,
    tile: ShoreTile,
    phases: Vec<[f32; 2]>,
    current: Vec<f32>,
}

pub(crate) struct ShoreAtlas {
    rooms: Vec<Option<RoomShore>>,
    clock: u64,
    pub(crate) bytes: Vec<u8>,
    accumulator: f32,
}

impl ShoreAtlas {
    pub(crate) fn new() -> Self {
        Self {
            rooms: (0..SHORE_SLOTS).map(|_| None).collect(),
            clock: 0,
            bytes: vec![0; 4 * (SHORE_LOOKUP + SHORE_SLOTS * SHORE_CELLS)],
            accumulator: SHORE_STEP,
        }
    }
    fn key(ctx: &PitRoomContext) -> usize {
        ctx.y.rem_euclid(32) as usize * 32 + ctx.x.rem_euclid(32) as usize
    }
    // Full 5×5 residency is smaller than the 49-slot history. A room
    // in the centre of a loop can stay in view without ever remeshing.
    pub(crate) fn retain_residents(&mut self, wanted: &HashSet<(i32, i32)>) {
        self.clock += 1;
        for room in self.rooms.iter_mut().flatten() {
            room.resident = wanted.contains(&(room.ctx.x, room.ctx.y));
            if room.resident {
                room.touched = self.clock;
            }
        }
    }

    pub(crate) fn occupied_bytes(&self) -> &[u8] {
        // Registration fills the first empty slot and evictions replace
        // in place. No data beyond the occupied prefix needs uploading.
        let n = self.rooms.iter().take_while(|room| room.is_some()).count();
        &self.bytes[..4 * (SHORE_LOOKUP + n * SHORE_CELLS)]
    }

    pub(crate) fn register(&mut self, ctx: &PitRoomContext, terrain: &RoomTerrain) {
        self.clock += 1;
        if let Some(room) = self
            .rooms
            .iter_mut()
            .flatten()
            .find(|room| room.ctx == *ctx)
        {
            room.touched = self.clock;
            room.resident = true;
            return;
        }
        // A far warp can alias the bounded phase lattice; replace that room.
        let key = Self::key(ctx);
        let slot = self
            .rooms
            .iter()
            .position(|s| s.as_ref().is_some_and(|r| Self::key(&r.ctx) == key))
            .or_else(|| self.rooms.iter().position(Option::is_none))
            .unwrap_or_else(|| {
                self.rooms
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, r)| r.as_ref().map(|r| (r.resident, r.touched)))
                    .unwrap()
                    .0
            });
        if let Some(old) = &self.rooms[slot] {
            let i = Self::key(&old.ctx) * 4;
            self.bytes[i..i + 4].fill(0);
        }
        self.bytes[4 * key..4 * key + 4].copy_from_slice(&(slot as u32 + 1).to_le_bytes());
        let (bed, current) = shore_field(ctx, terrain, SHORE_SIZE);
        let tile = ShoreTile::new(
            &bed,
            &current,
            SHORE_SIZE,
            ctx.seed ^ (ctx.x as u32).rotate_left(11) ^ ctx.y as u32,
        );
        let phases = (0..SHORE_CELLS)
            .map(|i| {
                let x = (i % SHORE_SIZE) as f32 + 0.5;
                let y = (i / SHORE_SIZE) as f32 + 0.5;
                phase(
                    ctx,
                    x * ROOM_SIZE / SHORE_SIZE as f32 - HALF,
                    y * ROOM_SIZE / SHORE_SIZE as f32 - HALF,
                )
                .map(|p| p * ROOM_SIZE)
            })
            .collect();
        self.rooms[slot] = Some(RoomShore {
            ctx: *ctx,
            touched: self.clock,
            resident: true,
            last_step: None,
            tile,
            phases,
            current,
        });
        self.accumulator = SHORE_STEP;
    }
    pub(crate) fn advance(
        &mut self,
        dt: f32,
        time: f32,
        state: SeaState,
        controls: FoamControls,
        impacts: &Impacts,
    ) -> bool {
        self.accumulator += dt;
        if self.accumulator < SHORE_STEP {
            return false;
        }
        // Cap catch-up at two steps: streaming never stalls a frame to replay
        // an unobserved interval, and a cached room's film remains persistent.
        let steps = (self.accumulator / SHORE_STEP).floor().clamp(1., 2.) as usize;
        self.accumulator %= SHORE_STEP;
        for (slot, room) in self.rooms.iter_mut().enumerate() {
            let Some(room) = room else {
                continue;
            };
            // Unseen history keeps draining, at a lower tick rate. Never
            // apply a local impact to a distant alias of the wrapped field.
            if !room.resident && room.last_step.is_some_and(|last| time - last < 0.8) {
                continue;
            }
            for step in 0..steps {
                let t = time - (steps - 1 - step) as f32 * SHORE_STEP;
                let delta = room
                    .last_step
                    .replace(t)
                    .map_or(SHORE_STEP, |last| (t - last).clamp(0., 1.));
                if delta <= 0. {
                    continue;
                }
                let has_contact = room.resident
                    && impacts
                        .events()
                        .iter()
                        .any(|e| t >= e.born && t - e.born < 0.12);
                room.tile.advance(delta, controls, |i| {
                    let [x, z] = room.phases[i];
                    // A grouped incoming bore and its weaker backwash, with
                    // river-flow advection across the surveyed shore.
                    let k = std::f32::consts::TAU / PHASE_PERIOD;
                    let group = 0.58 + 0.42 * ((35. * x + 21. * z) * k - t * 0.68).cos();
                    let runup = ((134. * x + 80. * z) * k - t * 2.12).sin() * group;
                    let tide =
                        0.016 * (t * 0.19 + (4. * x + 3. * z) * k).sin() + state.rain * 0.021;
                    let level =
                        tide + runup * (0.038 + 0.044 * state.wind) * (1. - room.current[i] * 0.41);
                    ShoreForcing {
                        level,
                        foam: state.foam * (0.48 + 0.52 * runup.abs()),
                        wind: state.wind,
                        rain: state.rain,
                        frost: state.frost,
                        impact: if has_contact {
                            impacts.local_force([x, z], t, PHASE_PERIOD)
                        } else {
                            0.
                        },
                    }
                });
            }
            for (i, sample) in room.tile.samples().enumerate() {
                let start = 4 * (SHORE_LOOKUP + slot * SHORE_CELLS + i);
                self.bytes[start..start + 4].copy_from_slice(&pack(sample));
            }
        }
        true
    }
}

// Matches unpack4x8unorm in render/water/shore.wgsl. A 125 mm range
// includes the largest wind setup and resolves retained water to 0.49 mm.
fn pack([film, foam, held, ice]: [f32; 4]) -> [u8; 4] {
    [film, foam, held * 8., ice].map(|v| (v * 255. + 0.5) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::{terrain, DEFAULT_SEED};
    #[test]
    fn a_visible_shore_survives_a_loop_larger_than_the_history() {
        let mut atlas = ShoreAtlas::new();
        let centre = PitRoomContext {
            seed: DEFAULT_SEED,
            x: -1,
            y: -2,
        };
        let ground = terrain(&centre);
        atlas.register(&centre, &ground);
        assert!(atlas.advance(
            0.11,
            0.11,
            SeaState::HARBOR,
            FoamControls::default(),
            &Impacts::default()
        ));
        let start = 4 * SHORE_LOOKUP;
        let data = atlas.occupied_bytes()[start..].to_vec();
        assert!(data.iter().any(|&x| x != 0));
        let mut prior = HashSet::from([(centre.x, centre.y)]);
        for (dx, dy) in [(-2, -2), (2, -2), (2, 2), (-2, 2), (0, 0)] {
            let mut visible = HashSet::new();
            for y in -2..=2 {
                for x in -2..=2 {
                    visible.insert((centre.x + dx + x, centre.y + dy + y));
                }
            }
            atlas.retain_residents(&visible);
            for &(x, y) in visible.difference(&prior) {
                atlas.register(&PitRoomContext { x, y, ..centre }, &ground);
            }
            for &(x, y) in &visible {
                let ctx = PitRoomContext { x, y, ..centre };
                let k = 4 * ShoreAtlas::key(&ctx);
                let slot = u32::from_le_bytes(atlas.bytes[k..k + 4].try_into().unwrap()) as usize;
                assert_ne!(slot, 0);
                assert!(atlas.rooms[slot - 1]
                    .as_ref()
                    .is_some_and(|r| r.ctx == ctx && r.resident));
            }
            assert_eq!(&atlas.bytes[start..start + data.len()], data.as_slice());
            prior = visible;
        }
        assert_eq!(atlas.occupied_bytes().len(), atlas.bytes.len());
        let warp = PitRoomContext {
            x: centre.x - 32,
            ..centre
        };
        atlas.retain_residents(&HashSet::from([(warp.x, warp.y)]));
        atlas.register(&warp, &ground);
        assert!(atlas.rooms[0].as_ref().is_some_and(|r| r.ctx == warp));
    }
    #[test]
    fn film_quantization_resolves_half_a_millimetre() {
        for mm in 0..=125 {
            let level = mm as f32 * 0.001;
            let texel = pack([0., 0.5, level, 1.]);
            assert!((texel[2] as f32 / (8. * 255.) - level).abs() < 0.00025);
            assert_eq!([texel[0], texel[1], texel[3]], [0, 128, 255]);
        }
    }
}
