//! A column stores the deepest footfall plus the rock left above it.
//! Only gallery posts pay for a bitset. A cut is a set of removed
//! voxels, so two owners can reconcile overpasses without a shot log.
use super::*;

const CLEARANCE: u8 = 18;
const STONE: u8 = 2;
const EXTRA: u8 = 0x80;
const WET: u8 = 0x40;
const TAG: u8 = 0x3f;
pub(super) const VERSION: [u8; 2] = [254, 255];
pub(super) const OLD_DEPTH: u8 = 32;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Cap {
    pub top: u8,
    pub bottom: u8,
}

impl Cap {
    pub fn interval(self, h: f32) -> (f32, f32) {
        (
            h - f32::from(self.bottom) * LAYER,
            h - f32::from(self.top) * LAYER,
        )
    }

    pub fn mask(self) -> u128 {
        above(self.bottom) ^ above(self.top)
    }
}

/// Layers from the original surface down to (but excluding) depth.
fn above(depth: u8) -> u128 {
    (1u128 << depth) - 1
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Rock {
    pub slabs: u128,
    pub lined: bool,
}

impl Rock {
    pub fn caps(self) -> impl Iterator<Item = Cap> {
        let mut bits = self.slabs;
        std::iter::from_fn(move || {
            if bits == 0 {
                return None;
            }
            let top = bits.trailing_zeros() as u8;
            let bottom = top + (bits >> top).trailing_ones() as u8;
            bits &= !above(bottom);
            Some(Cap { top, bottom })
        })
    }

    pub fn solid(self) -> bool {
        self.slabs != 0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Column {
    pub depth: u8,
    pub rock: Rock,
    pub wet: bool,
}

impl Column {
    pub fn bore(bottom: u8, depth: u8) -> Self {
        Self {
            depth,
            rock: Rock {
                slabs: if bottom >= STONE { above(bottom) } else { 0 },
                lined: true,
            },
            wet: false,
        }
    }

    /// Intersect the original solid voxels. A lone voxel cannot bridge a
    /// gap. Removing it here is monotone even if an older ticket arrives.
    pub fn join(self, other: Self) -> Self {
        let depth = self.depth.max(other.depth);
        let solid = |c: Self| c.rock.slabs | !above(c.depth);
        let slabs = solid(self) & solid(other) & above(depth);
        let slabs = slabs & ((slabs << 1) | (slabs >> 1));
        let lined =
            (self.depth < depth || self.rock.lined) && (other.depth < depth || other.rock.lined);
        Self {
            depth,
            rock: Rock { slabs, lined },
            wet: self.wet || other.wet,
        }
    }

    pub fn simple(self) -> bool {
        self.depth <= OLD_DEPTH && self.rock == Rock::default()
    }

    pub fn legacy(self, shared: bool) -> bool {
        self.simple() || (!shared && self.depth <= OLD_DEPTH && self.rock.lined)
    }

    pub fn write_legacy(self, out: &mut Vec<u8>) {
        if !self.rock.lined {
            out.push(self.old_byte());
        } else if let Some(cap) = self.rock.caps().next() {
            // A 32-layer column can fit only one span above 18 layers
            // of clearance, with both ends fitting into four bits.
            out.extend([self.depth | EXTRA | WET, cap.top << 4 | cap.bottom]);
        } else {
            out.push(self.depth | EXTRA);
        }
    }

    pub fn old_byte(self) -> u8 {
        debug_assert!(self.simple());
        self.depth | if self.wet { WET } else { 0 }
    }

    /// Plain craters remain one byte per post. For roofs, work down
    /// from the original surface, storing only space beyond the minimum headroom and
    /// stone thickness. The leading one of the tag terminates the width
    /// bitmap. Most arches need just two nibbles.
    pub fn write(self, out: &mut Vec<u8>) {
        if !self.wet && self.rock == Rock::default() {
            out.push(self.depth);
            return;
        }
        let header = out.len() + 1;
        out.extend([self.depth | EXTRA, 0]);
        let mut tag = 1;
        let mut top = 0;
        for cap in self.rock.caps() {
            let gap = if top == 0 {
                cap.top
            } else {
                cap.top - top - CLEARANCE
            };
            let stone = cap.bottom - cap.top - STONE;
            top = cap.bottom;
            tag <<= 1;
            if gap.max(stone) < 16 {
                out.push(gap << 4 | stone);
            } else {
                tag |= 1;
                out.extend([gap, stone]);
            }
        }
        out[header] =
            tag | if self.rock.lined { EXTRA } else { 0 } | if self.wet { WET } else { 0 };
    }

    pub fn read(bytes: &mut &[u8], extended: bool, shared: bool) -> Option<Self> {
        let value = *bytes.split_off_first()?;
        if value == 0 {
            return Some(Self::default());
        }
        let mut c = Self::default();
        if !extended {
            // The legacy format reused the inlet bit for a single small
            // arch. It forbade any kind of gallery on the shared strip.
            c.depth = value & TAG;
            if !(1..=OLD_DEPTH).contains(&c.depth) {
                return None;
            }
            if value & EXTRA != 0 {
                if shared {
                    return None;
                }
                c.rock.lined = true;
                if value & WET != 0 {
                    let pair = *bytes.split_off_first()?;
                    let cap = Cap {
                        top: pair >> 4,
                        bottom: pair & 15,
                    };
                    if cap.bottom < cap.top + STONE || cap.bottom + CLEARANCE > c.depth {
                        return None;
                    }
                    c.rock.slabs = cap.mask();
                }
            } else {
                c.wet = value & WET != 0;
            }
        } else {
            c.depth = value & !EXTRA;
            if !(1..=LAYERS).contains(&c.depth) {
                return None;
            }
            if value & EXTRA != 0 {
                let header = *bytes.split_off_first()?;
                c.wet = header & WET != 0;
                c.rock.lined = header & EXTRA != 0;
                let tag = header & TAG;
                let count = tag.checked_ilog2()?;
                if tag == 1 && !c.wet && !c.rock.lined {
                    return None;
                }
                let mut next = 0u8;
                for bit in (0..count).rev() {
                    let pair = *bytes.split_off_first()?;
                    let (gap, stone) = if tag & (1 << bit) == 0 {
                        (pair >> 4, pair & 15)
                    } else {
                        let stone = *bytes.split_off_first()?;
                        if pair.max(stone) < 16 {
                            return None;
                        }
                        (pair, stone)
                    };
                    let top = next.checked_add(gap)?;
                    let bottom = top.checked_add(STONE)?.checked_add(stone)?;
                    next = bottom.checked_add(CLEARANCE)?;
                    if next > c.depth {
                        return None;
                    }
                    c.rock.slabs |= Cap { top, bottom }.mask();
                }
            }
        }
        (shared || !c.wet).then_some(c)
    }
}

// At most five spans. Four spans leave at most 30 spare layers (one
// wide pair), five leave ten. Three or fewer occupy at most six bytes.
// Bound even an artificial fully excavated room, including tracks, run
// headers, and the prediction call's room key and wire framing.
const _: () = {
    assert!(LAYERS == 110 && CLEARANCE + STONE == 20);
    let editable = POSTS - 4 * 9 * 9;
    assert!(
        editable * 8 + 3 * POSTS.div_ceil(255) + 579 + 128
            < distributed_game::prediction::SCRATCH_BYTES
    );
};

impl Excavation {
    pub(super) fn column(&self, i: usize) -> Column {
        Column {
            depth: self.empty.get(i).copied().unwrap_or_default(),
            rock: self.gallery.rock(i),
            wet: self.inlets.binary_search(&(i as u16)).is_ok(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deep_stacks_round_trip_and_reordered_blast_reports_only_remove_rock() {
        let mut c = Column::default();
        for floor in [22, 44, 66, 88, 110] {
            c = c.join(Column::bore(floor - 19, floor));
            let mut bytes = Vec::new();
            c.write(&mut bytes);
            assert!(bytes.len() <= 8);
            for end in 1..bytes.len() {
                assert!(Column::read(&mut &bytes[..end], true, true).is_none());
            }
            let mut rest = &bytes[..];
            assert_eq!(Column::read(&mut rest, true, true), Some(c));
            assert!(rest.is_empty());
        }
        assert_eq!(c.rock.caps().count(), 5);
        let breach = Column {
            depth: 40,
            wet: true,
            ..Default::default()
        };
        let blast = Column {
            depth: 66,
            ..Default::default()
        };
        let merged = c.join(breach).join(blast);
        assert_eq!(merged, blast.join(breach.join(c)));
        assert_eq!(merged, merged.join(c));
        assert_eq!(merged.rock.caps().count(), 2);
        assert!(merged.wet);
        for v in [
            merged,
            Column::bore(89, 110),
            Column::bore(27, 51).join(Column::bore(89, 110)),
        ] {
            let mut bytes = Vec::new();
            v.write(&mut bytes);
            assert_eq!(Column::read(&mut &*bytes, true, true), Some(v));
        }
    }

    #[test]
    fn extended_columns_reject_bad_counts_overflows_and_tiny_air_gaps() {
        for bytes in [
            &[127][..],
            &[EXTRA | 30, 0],
            &[EXTRA | 30, 2, 15],
            &[EXTRA | 30, 3, 255, 255],
            &[EXTRA | 70, 7, 25, 1, 254, 1],
            &[EXTRA | 100, 16, 0, 0, 0],
            &[EXTRA | 19, 2, 0],
        ] {
            assert!(
                Column::read(&mut &*bytes, true, false).is_none(),
                "{bytes:?}"
            );
        }
    }
}
