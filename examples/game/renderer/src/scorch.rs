//! Sparse, metre-scale burn field shared by grass, earth and flame. Only
//! GPU addresses wrap. Fire propagation always uses signed world cells.
use crate::room_window::MAX_ROOMS;
use distributed_game_world::{
    combustion::fireline::{self, Fireline, Key, Patch, SIDE},
    ecology::woodland::{Scar, GRID},
};

const STRIDE: usize = GRID * SIDE;
const HEADER: usize = 1 + 32 * 32;
// Two neighbouring RG8 (soot, heat) samples per storage word.
const ROOM_BYTES: usize = STRIDE * STRIDE * 2;
pub(crate) const BYTES: usize = HEADER * 4 + ROOM_BYTES * MAX_ROOMS;

pub(crate) fn key(x: i32, y: i32, i: usize) -> Key {
    [
        x as i64 * GRID as i64 + (i % GRID) as i64,
        y as i64 * GRID as i64 + (i / GRID) as i64,
    ]
}

pub(crate) fn corner(key: Key) -> [f32; 2] {
    key.map(|v| (v.rem_euclid(GRID as i64) * SIDE as i64) as f32 - game_sim::arena::HALF)
}

#[derive(Default)]
pub(crate) struct Survey {
    pub fireline: Fireline,
    staging: Vec<u8>,
    uploaded: Vec<u8>,
}

impl Survey {
    pub fn begin(&mut self, seed: u32, dt: f32) {
        self.staging.clear();
        self.fireline.begin(seed, dt);
    }

    pub fn record(&mut self, key: Key) -> Option<&Patch> {
        let patch = self.fireline.patch(key)?;
        if self.staging.is_empty() {
            self.staging.resize(HEADER * 4, 0);
            self.staging[0] = 1;
        }
        let [x, y] = key.map(|v| v.div_euclid(GRID as i64).rem_euclid(32) as usize);
        let at = 4 * (1 + y * 32 + x);
        let address = &mut self.staging[at..at + 4];
        let mut base = u32::from_le_bytes(address[..].try_into().unwrap()) as usize * 4;
        if base == 0 {
            base = self.staging.len();
            self.staging[at..at + 4].copy_from_slice(&((base / 4) as u32).to_le_bytes());
            self.staging.resize(base + ROOM_BYTES, 0);
            debug_assert!(self.staging.len() <= BYTES);
        }
        let [u, v] = key.map(|c| c.rem_euclid(GRID as i64) as usize * SIDE);
        for i in 0..fireline::SAMPLES {
            let Scar { heat, char } = patch.sample(i);
            let at = base + 2 * ((v + i / SIDE) * STRIDE + u + i % SIDE);
            self.staging[at] = (char.max(heat * 0.93) * 255.).round() as u8;
            self.staging[at + 1] = (heat * 255.).round() as u8;
        }
        Some(patch)
    }

    /// Idle and settled frames cost no upload. On clearing only the active
    /// flag needs resetting. Stale pages are unreachable, including on warp.
    pub fn update(&mut self) -> Option<&[u8]> {
        if self.staging == self.uploaded {
            return None;
        }
        std::mem::swap(&mut self.staging, &mut self.uploaded);
        if self.uploaded.is_empty() {
            Some(&[0; 4])
        } else {
            Some(&self.uploaded)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed_game_world::combustion::fireline::{Fuel, SAMPLES};

    fn read(bytes: &[u8], x: usize, y: usize) -> [u8; 2] {
        let at = 4 * (1 + (y / STRIDE) * 32 + x / STRIDE);
        let first = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        assert!(first >= HEADER);
        let offset = first * 4 + 2 * ((y % STRIDE) * STRIDE + x % STRIDE);
        bytes[offset..offset + 2].try_into().unwrap()
    }

    const ASH: Fuel = Fuel {
        anchor: [2.; 2],
        bed: [0.; SAMPLES],
        wind: [0.; 2],
        scar: Scar { char: 1., heat: 0. },
    };

    #[test]
    fn signed_room_edges_share_one_texel_spacing_and_retire_while_cold() {
        let mut atlas = Survey::default();
        let a = key(-1, -32, GRID - 1);
        let b = key(0, -32, 0);
        assert_eq!(corner(a), [16., -20.]);
        assert_eq!(corner(b), [-20., -20.]);
        let mut right = ASH;
        right.scar.char = 0.4;
        right.bed[0] = f32::NEG_INFINITY;
        for pass in 0..2 {
            atlas.begin(4, 0.05);
            atlas.fireline.observe(a, ASH);
            atlas.fireline.observe(b, right);
            atlas.fireline.finish();
            atlas.record(a);
            atlas.record(b);
            let upload = atlas.update();
            if pass == 0 {
                let bytes = upload.unwrap();
                assert_eq!(read(bytes, 1279, 0), [255, 0]);
                assert_eq!(read(bytes, 0, 0), [0, 0]);
                assert_eq!(read(bytes, 1, 0), [102, 0]);
                assert_eq!(read(bytes, 0, 1), [102, 0]);
                assert_eq!(read(bytes, 4, 1), [0; 2]);
            } else {
                assert!(upload.is_none());
            }
        }
        atlas.begin(4, 0.05);
        assert_eq!(atlas.update(), Some([0; 4].as_slice()));
        atlas.begin(4, 0.05);
        assert!(atlas.update().is_none());
    }

    #[test]
    fn a_whole_window_has_one_bounded_upload() {
        let mut atlas = Survey::default();
        atlas.begin(5, 0.05);
        let keys =
            || (0..MAX_ROOMS).flat_map(|r| (0..GRID * GRID).map(move |i| key(r as i32, 0, i)));
        for k in keys() {
            atlas.fireline.observe(k, ASH);
        }
        atlas.fireline.finish();
        for k in keys() {
            atlas.record(k);
        }
        let upload = atlas.update().unwrap();
        assert_eq!(upload.len(), BYTES);
        assert_eq!(BYTES, 84_100);
        assert_eq!(read(upload, STRIDE * MAX_ROOMS - 1, STRIDE - 1), [255, 0]);
    }
}
