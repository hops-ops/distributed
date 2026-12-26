//! Sparse, metre-scale burn field shared by grass, earth and flame. Only
//! GPU addresses wrap. Fire propagation always uses signed world cells.
use crate::room_window::MAX_ROOMS;
use distributed_game_world::{
    combustion::fireline::{self, Fireline, Key, Patch, SIDE},
    ecology::woodland::{Scar, GRID},
};

const STRIDE: usize = GRID * SIDE;
const HEADER: usize = 1 + 32 * 32;
// Each packed word stores char, temperature, ember glow and substrate mode.
const ROOM_BYTES: usize = STRIDE * STRIDE * 4;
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
            let at = base + 4 * ((v + i / SIDE) * STRIDE + u + i % SIDE);
            let (char, glow, rich) = patch
                .emission(i)
                .map_or((char.max(heat * 0.93), heat, 0), |s| (char, s.glow, 255));
            let byte = |v: f32| (v * 255.).round() as u8;
            self.staging[at..at + 4].copy_from_slice(&[byte(char), byte(heat), byte(glow), rich]);
        }
        Some(patch)
    }

    /// One aligned write per frame at most. When the page table stays
    /// put, send only the span of changed texels. A warp replaces the
    /// table and all referenced pages. Clearing only needs the live flag.
    pub fn update(&mut self) -> Option<(u64, &[u8])> {
        let old = &self.uploaded;
        let new = &self.staging;
        if new == old {
            return None;
        }
        let range = if !new.is_empty()
            && new.len() == old.len()
            && new[..HEADER * 4] == old[..HEADER * 4]
        {
            let mut changes = new
                .as_chunks::<4>()
                .0
                .iter()
                .zip(old.as_chunks::<4>().0)
                .enumerate()
                .skip(HEADER)
                .filter_map(|(i, (a, b))| (a != b).then_some(i));
            let first = changes.next()?;
            let last = changes.next_back().unwrap_or(first);
            first * 4..(last + 1) * 4
        } else {
            0..new.len()
        };
        std::mem::swap(&mut self.staging, &mut self.uploaded);
        if self.uploaded.is_empty() {
            Some((0, &[0; 4]))
        } else {
            Some((range.start as u64, &self.uploaded[range]))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed_game_world::{
        combustion::fireline::{Authority, Fuel, SAMPLES},
        ecology::woodland::{FirePatch, FireSample},
    };

    fn read(bytes: &[u8], x: usize, y: usize) -> [u8; 3] {
        let at = 4 * (1 + (y / STRIDE) * 32 + x / STRIDE);
        let first = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        assert!(first >= HEADER);
        let offset = first * 4 + 4 * ((y % STRIDE) * STRIDE + x % STRIDE);
        bytes[offset..offset + 3].try_into().unwrap()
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
                let (offset, bytes) = upload.unwrap();
                assert_eq!(offset, 0);
                assert_eq!(read(bytes, 1279, 0), [255, 0, 0]);
                assert_eq!(read(bytes, 0, 0), [0; 3]);
                assert_eq!(read(bytes, 1, 0), [102, 0, 0]);
                assert_eq!(read(bytes, 0, 1), [102, 0, 0]);
                assert_eq!(read(bytes, 4, 1), [0; 3]);
            } else {
                assert!(upload.is_none());
            }
        }
        atlas.begin(4, 0.05);
        assert_eq!(atlas.update(), Some((0, [0; 4].as_slice())));
        atlas.begin(4, 0.05);
        assert!(atlas.update().is_none());
    }

    #[test]
    fn a_span_includes_its_last_texel_and_a_page_reassignment_resends_the_map() {
        let mut atlas = Survey::default();
        atlas.staging.resize(HEADER * 4 + ROOM_BYTES, 0);
        atlas.staging[0] = 1;
        atlas.staging[4..8].copy_from_slice(&(HEADER as u32).to_le_bytes());
        let (_, initial) = atlas.update().unwrap();
        let mut device = initial.to_vec();
        atlas.staging.clone_from(&device);
        let first = HEADER * 4 + 12;
        atlas.staging[first + 3] = 32;
        atlas.staging[first + 40] = 85;
        let (at, bytes) = atlas.update().unwrap();
        assert_eq!((at, bytes.len()), (first as u64, 44));
        device[first..first + bytes.len()].copy_from_slice(bytes);
        assert_eq!(atlas.uploaded, device);
        atlas.staging.clone_from(&device);
        atlas.staging[4..12].rotate_left(4);
        let (at, bytes) = atlas.update().unwrap();
        assert_eq!((at, bytes.len()), (0, device.len()));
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
        let (offset, upload) = atlas.update().unwrap();
        assert_eq!(offset, 0);
        assert_eq!(upload.len(), BYTES);
        assert_eq!(BYTES, 164_100);
        assert_eq!(
            read(upload, STRIDE * MAX_ROOMS - 1, STRIDE - 1),
            [255, 0, 0]
        );
    }

    #[test]
    fn residual_temperature_and_quenching_do_not_repaint_vegetation_loss() {
        let mut atlas = Survey::default();
        let mut patch = FirePatch {
            reached: 1,
            ..FirePatch::default()
        };
        patch.sites[0] = FireSample {
            char: 0.25,
            heat: 0.82,
            glow: 0.38,
            age: 2.,
            ..FireSample::default()
        };
        let mut device = vec![0; BYTES];
        for tick in [2, 3] {
            atlas.begin(20, 0.05);
            patch.quenched = u16::from(tick == 3);
            atlas.fireline.observe_release(
                [0, 0],
                Authority {
                    tick,
                    elapsed: 0.,
                    patch: Some(&patch),
                    bed: [0.2; SAMPLES],
                    ground: u16::MAX,
                    char: 0.25,
                    wind: [0.; 2],
                },
            );
            atlas.record([0, 0]);
            let (offset, bytes) = atlas.update().unwrap();
            if tick == 3 {
                assert_eq!((offset, bytes.len()), ((HEADER * 4) as u64, 4));
            }
            device[offset as usize..][..bytes.len()].copy_from_slice(bytes);
            let value = read(&device, 0, 0);
            assert_eq!(value[0], 64);
            if tick == 2 {
                assert_eq!(value[1], 209);
                assert!(value[2] > 0);
            } else {
                assert_eq!(value[1..], [0, 0]);
            }
        }
    }
}
