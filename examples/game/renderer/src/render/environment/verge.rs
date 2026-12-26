//! Shared soil and root-clearance page layout for signed room addresses.
use game_sim::arena::HALF;

const ROAD_SIDE: i32 = 80;
const ROAD_PAD: i32 = 4;
const ROAD_STRIDE: usize = (ROAD_SIDE + 2 * ROAD_PAD) as usize;
pub(super) const ROAD_SLOTS: usize = 8;
pub(super) const ROAD_HEADER: usize = 16;
pub(super) const ROAD_PAGE: usize = ROAD_HEADER + ROAD_STRIDE * ROAD_STRIDE;
pub(super) const ROAD_BYTES: usize = ROAD_HEADER + ROAD_SLOTS * ROAD_SLOTS * ROAD_PAGE;
const _: () = assert!(ROAD_PAGE / 4 == 1940 && ROAD_STRIDE == 88);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct VergeAddress {
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) seed: u32,
    pub(super) authored: bool,
}

impl VergeAddress {
    pub(super) fn slot(self) -> usize {
        let [x, y] = [self.x, self.y].map(|n| n.rem_euclid(ROAD_SLOTS as i32) as usize);
        x + y * ROAD_SLOTS
    }

    pub(super) fn header(self, generation: u32) -> [u8; ROAD_HEADER] {
        let mut bytes = [0; ROAD_HEADER];
        let words = [self.x as u32, self.y as u32, self.seed, generation];
        for (word, dest) in words.into_iter().zip(bytes.as_chunks_mut::<4>().0) {
            *dest = word.to_le_bytes();
        }
        bytes
    }
}

/// Stamp distances from occupied squares in this room into its apron.
/// The neighboring room can blend that apron without changing its own
/// occupancy or waiting for a second upload when this room streams in.
pub(super) fn verge_page(
    address: VergeAddress,
    generation: u32,
    covers: impl Fn([f32; 2]) -> bool,
) -> [u8; ROAD_PAGE] {
    let mut page = [0; ROAD_PAGE];
    let mut occupied = false;
    const REACH: f32 = 1.32;
    let stamps: [[u8; 7]; 7] = std::array::from_fn(|j| {
        std::array::from_fn(|i| {
            let dx = (i.abs_diff(3) as f32 * 0.5 - 0.25).max(0.);
            let dy = (j.abs_diff(3) as f32 * 0.5 - 0.25).max(0.);
            (254. * (1. - dx.hypot(dy) / REACH).max(0.)).round() as u8
        })
    });
    let index =
        |x, y| ROAD_HEADER + (y + ROAD_PAD) as usize * ROAD_STRIDE + (x + ROAD_PAD) as usize;
    for y in 0..ROAD_SIDE {
        for x in 0..ROAD_SIDE {
            let point = [x, y].map(|n| (n as f32 + 0.5) * 0.5 - HALF);
            if !covers(point) {
                continue;
            }
            occupied = true;
            page[index(x, y)] = 255;
            for (j, row) in stamps.iter().enumerate() {
                for (i, value) in row.iter().enumerate() {
                    let cell = &mut page[index(x + i as i32 - 3, y + j as i32 - 3)];
                    *cell = (*cell).max(*value);
                }
            }
        }
    }
    if occupied {
        page[..ROAD_HEADER].copy_from_slice(&address.header(generation));
    }
    page
}

#[cfg(test)]
mod verge_tests {
    use super::*;

    #[test]
    fn apron_crosses_signed_edges_without_claiming_paving() {
        let address = VergeAddress {
            x: -1,
            y: -32,
            seed: 0,
            authored: false,
        };
        let page = verge_page(address, 7, |p| p == [19.75, -19.75]);
        let tile = |x, y| {
            let x = (x + ROAD_PAD) as usize;
            let y = (y + ROAD_PAD) as usize;
            page[ROAD_HEADER + y * ROAD_STRIDE + x]
        };
        assert_eq!(tile(79, 0), 255);
        assert!((1..255).contains(&tile(80, -1)));
        assert!(tile(82, 0) < tile(80, 0));
        assert_eq!(tile(83, 0), 0);
        assert_eq!(tile(79, -4), 0);
        assert_eq!(page[ROAD_HEADER..].iter().filter(|&&p| p == 255).count(), 1);
        assert_eq!(verge_page(address, 7, |_| false), [0; ROAD_PAGE]);
    }

    #[test]
    fn slot_aliases_have_distinct_full_headers() {
        let first = VergeAddress {
            x: -1,
            y: -32,
            seed: 0,
            authored: false,
        };
        let remote = VergeAddress {
            x: 31,
            y: 0,
            ..first
        };
        let other_seed = VergeAddress {
            seed: u32::MAX,
            ..first
        };
        assert_eq!(ROAD_BYTES, 496656);
        assert_eq!(first.slot(), remote.slot());
        assert_ne!(first.header(7), remote.header(7));
        assert_ne!(first.header(7), other_seed.header(7));
        assert_ne!(first.header(7), first.header(8));
    }
}
