//! The marker of a stroke shares the authority's polar floor survey. Angles
//! are measured from +x in the gameplay plane. GPU local +z points south.
use game_sim::{
    arena::PLAYER_RADIUS,
    mobpit::{attack_patch, living, FloorPatch, PitRoomContext, STRIKE_HEIGHT},
};
use std::f64::consts::{FRAC_PI_3, TAU};

// Sampling the full circle lets a stationary player change aim without
// surveying the ground again. The cone itself spans one third of a turn.
const RINGS: usize = 6;
const SAMPLES: usize = 64;
const SEGMENTS: usize = 16;
const POINTS: usize = 1 + RINGS * (SEGMENTS + 1);

/// Where each point is across the stroke and from its middle outward, up to 1.
pub(crate) fn uvs() -> Vec<f32> {
    let rings = (1..=RINGS).flat_map(|r| {
        (0..=SEGMENTS).flat_map(move |k| [k as f32 / SEGMENTS as f32, r as f32 / RINGS as f32])
    });
    [0.5, 0.].into_iter().chain(rings).collect()
}

#[derive(Default)]
pub(crate) struct Strike {
    patch: FloorPatch,
    feet: f32,
    heights: Vec<f32>,
    angle: Option<f32>,
}

impl Strike {
    pub fn origin(&self) -> [f32; 2] {
        [self.patch.x, self.patch.y]
    }

    /// Return a new projected mesh only when its shape changes. The parent
    /// node compensates for changes in player altitude, including jumps.
    pub fn update(
        &mut self,
        room: &PitRoomContext,
        [x, y, feet]: [f32; 3],
        face: f32,
        mut level: impl FnMut(PitRoomContext, [f32; 2]) -> f32,
    ) -> Option<(Vec<f32>, Vec<u32>)> {
        if self.heights.is_empty()
            || self.patch.seed != room.seed
            || (feet - self.feet).abs() > 1.
            || (self.patch.room_x, self.patch.room_y) != (room.x, room.y)
            || (x - self.patch.x).hypot(y - self.patch.y) >= 0.04
        {
            self.patch = FloorPatch {
                seed: room.seed,
                room_x: room.x,
                room_y: room.y,
                x,
                y,
                radius: 2.2 + PLAYER_RADIUS,
                rings: RINGS as u8,
                segments: SAMPLES as u8,
            };
            self.feet = feet;
            self.heights = attack_patch(&self.patch, feet, STRIKE_HEIGHT);
        } else if self.angle == Some(face) {
            return None;
        }
        self.angle = Some(face);
        Some(self.project(f64::from(face), |a, b| {
            let (owner, p) = living::water_owner(room, [self.patch.x + a, self.patch.y + b]);
            level(owner, p)
        }))
    }

    fn project(&self, face: f64, mut level: impl FnMut(f32, f32) -> f32) -> (Vec<f32>, Vec<u32>) {
        let index = |ring: usize, k: usize| 1 + (ring - 1) * (SEGMENTS + 1) + k;
        let mut positions = vec![0.; POINTS * 3];
        let mut valid = [false; POINTS];
        let mut set = |i: usize, x: f32, y: f32, h: f32| {
            valid[i] = h.is_finite() && h >= -100.;
            let surface = h.max(level(x, y) + 0.025) + 0.05;
            positions[i * 3..i * 3 + 3].copy_from_slice(&[x, surface, -y]);
        };
        set(0, 0., 0., self.heights[0]);
        for k in 0..=SEGMENTS {
            let angle = face - FRAC_PI_3 + 2. * FRAC_PI_3 * k as f64 / SEGMENTS as f64;
            let (dy, dx) = angle.sin_cos();
            let sample = angle.rem_euclid(TAU) * SAMPLES as f64 / TAU;
            let lo = sample.floor() as usize % SAMPLES;
            let t = sample.fract() as f32;
            for r in 1..=RINGS {
                let start = 1 + (r - 1) * SAMPLES;
                let a = self.heights[start + lo];
                let b = self.heights[start + (lo + 1) % SAMPLES];
                let h = if t == 0. || a < -100. {
                    a
                } else if b < -100. {
                    b
                } else {
                    a + (b - a) * t
                };
                let d = self.patch.radius * r as f32 / RINGS as f32;
                set(index(r, k), d * dx as f32, d * dy as f32, h);
            }
        }
        let mut triangles = Vec::with_capacity(SEGMENTS * (3 + 6 * (RINGS - 1)));
        let mut add = |a: usize, b: usize, c: usize| {
            // A real gap has no surface to warn on. Keep the index buffer
            // nonempty even if the whole footprint lies over a trench.
            if valid[a] && valid[b] && valid[c] {
                triangles.extend([a as u32, b as u32, c as u32]);
            } else {
                triangles.extend([0, 0, 0]);
            }
        };
        for k in 0..SEGMENTS {
            add(0, index(1, k), index(1, k + 1));
            for r in 1..RINGS {
                add(index(r, k), index(r + 1, k + 1), index(r, k + 1));
                add(index(r, k), index(r + 1, k), index(r + 1, k + 1));
            }
        }
        crate::warning::clip_faces(&positions, &mut triangles);
        (positions, triangles)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::{drainage::BASIN, DEFAULT_SEED, ROOM_SIZE, TERRAIN_HOLE};

    #[test]
    fn strike_projects_across_the_submerged_cut_and_turns_in_place() {
        let mut room = PitRoomContext {
            seed: DEFAULT_SEED,
            x: -1,
            y: -2,
        };
        let mut marker = Strike::default();
        let water = |_, _| BASIN.level();
        let half = ROOM_SIZE / 2.;
        let (west, indices) = marker.update(&room, [half, 0., 0.], 0., water).unwrap();
        assert_eq!(marker.origin(), [half, 0.]);
        assert_eq!(uvs().len() / 2, west.len() / 3);
        let tip = POINTS - 1 - SEGMENTS / 2;
        assert!((west[tip * 3] - (2.2 + PLAYER_RADIUS)).abs() < 1e-5);
        assert!(west[tip * 3 + 2].abs() < 1e-5);
        assert_eq!(west[tip * 3 + 1], BASIN.level() + 0.075);
        assert!(indices.contains(&(tip as u32)));
        assert!(marker
            .update(&room, [half - 0.01, 0., 0.], 0., water)
            .is_none());
        room.x = 0;
        assert_eq!(
            marker.update(&room, [-half, 0., 0.], 0., water).unwrap().0,
            west
        );
        let (north, _) = marker
            .update(&room, [-half, 0., 0.], std::f32::consts::FRAC_PI_2, water)
            .unwrap();
        assert!((north[tip * 3 + 2] + 2.2 + PLAYER_RADIUS).abs() < 1e-5);
        assert!(north[tip * 3 + 1] > west[tip * 3 + 1]);
        // A sealed crater lies below the river, but has no water sheet.
        marker.heights.fill(-1.3);
        let (dry, _) = marker.project(0., |_, _| -4.);
        assert!(dry
            .as_chunks::<3>()
            .0
            .iter()
            .all(|p| (p[1] + 1.25).abs() < 1e-5));
        marker.heights.fill(TERRAIN_HOLE);
        assert!(marker
            .project(0., |_, _| BASIN.level())
            .1
            .iter()
            .all(|&i| i == 0));
    }
}
