//! Sparse burn survey for the ground material. The phase key is the
//! terrain's signed, wrapping 32-room UV domain. Each occupied cell keeps
//! the actual dry ignition point in its own four-metre square.
use crate::room_window::MAX_ROOMS;
use distributed_game_world::ecology::woodland::{Scar, CELLS, GRID};
use game_sim::mobpit::living;

const KEYS: usize = 32 * 32;
const HEADER: usize = 1 + KEYS;
pub(crate) const BYTES: usize = (HEADER + CELLS * MAX_ROOMS) * 4;

#[derive(Default)]
pub(crate) struct Survey {
    staging: Vec<u8>,
    uploaded: Vec<u8>,
}

impl Survey {
    pub fn begin(&mut self) {
        self.staging.clear();
    }

    pub fn record(
        &mut self,
        x: i32,
        y: i32,
        symbols: &str,
        site: impl Fn(usize) -> Option<[f32; 2]>,
    ) {
        let mut start = None;
        for (i, symbol) in symbols.bytes().take(CELLS).enumerate() {
            let Scar { heat, char } = Scar::decode(symbol);
            if heat == 0. && char == 0. {
                continue;
            }
            let Some(point) = site(i) else { continue };
            let base = *start.get_or_insert_with(|| {
                if self.staging.is_empty() {
                    self.staging.resize(4 * HEADER, 0);
                    self.staging[0] = 1;
                }
                let key = y.rem_euclid(32) as usize * 32 + x.rem_euclid(32) as usize;
                let at = (1 + key) * 4;
                let base = self.staging.len();
                self.staging[at..at + 4].copy_from_slice(&((base / 4) as u32).to_le_bytes());
                self.staging.resize(base + CELLS * 4, 0);
                debug_assert!(self.staging.len() <= BYTES);
                base
            });
            let [u, v] = living::uv(point).map(|q| q * GRID as f32);
            let packed = [u - (i % GRID) as f32, v - (i / GRID) as f32, char, heat]
                .map(|v| (v.clamp(0., 1.) * 255.).round() as u8);
            let at = base + i * 4;
            self.staging[at..at + 4].copy_from_slice(&packed);
        }
    }

    /// Idle rooms cost no upload. The first cleared frame only has to
    /// reset the active flag, so expired slots are unreachable on a warp.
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

    fn read(bytes: &[u8], key: usize, cell: usize) -> [u8; 4] {
        let at = 4 * (key + 1);
        let first = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        assert!(first >= HEADER);
        let offset = 4 * (first + cell);
        bytes[offset..offset + 4].try_into().unwrap()
    }

    #[test]
    fn phase_wrap_preserves_dry_ignition_anchors_and_independent_heat() {
        let mut atlas = Survey::default();
        for pass in 0..2 {
            atlas.begin();
            atlas.record(-1, -32, "0_0", |i| {
                assert_eq!(i, 1);
                Some([-13., -19.])
            });
            atlas.record(0, 0, "80", |_| Some([-18., -18.]));
            let update = atlas.update();
            if pass == 0 {
                let bytes = update.unwrap();
                assert_eq!(read(bytes, 31, 1), [191, 64, 255, 255]);
                assert_eq!(read(bytes, 0, 0), [128, 128, 36, 0]);
                assert_eq!(read(bytes, 0, 1), [0; 4]);
            } else {
                assert!(update.is_none());
            }
        }
        atlas.begin();
        atlas.record(0, 0, "_", |_| None);
        assert_eq!(atlas.update(), Some([0; 4].as_slice()));
        atlas.begin();
        assert!(atlas.update().is_none());
    }

    #[test]
    fn a_whole_window_burning_stays_in_one_bounded_upload() {
        let mut atlas = Survey::default();
        atlas.begin();
        let symbols = "_".repeat(CELLS);
        for room in 0..MAX_ROOMS {
            atlas.record(room as i32, 0, &symbols, |i| {
                Some(Scar::centre(i).map(|x| (x - 0.5) * game_sim::mobpit::ROOM_SIZE))
            });
        }
        let upload = atlas.update().unwrap();
        assert_eq!(upload.len(), BYTES);
        assert_eq!(BYTES, 14_100);
        assert_eq!(read(upload, MAX_ROOMS - 1, CELLS - 1)[2..], [255; 2]);
    }
}
