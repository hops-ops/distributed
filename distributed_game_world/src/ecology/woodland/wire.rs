//! The regular entity delta stream carries one row per changed 4 m patch.
//! The room stamp is a membership mask, so removals win even if an older
//! row is still in the client's interpolation buffer. No join-time replay.
use super::{Scar, ALPHABET, CELLS, SITES};

/// Quantized only at the network boundary. Heat means temperature, release
/// means luminous gas combustion. Char is the fraction of lost standing mass.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FireSample {
    pub release: f32,
    pub glow: f32,
    pub smoke: f32,
    pub heat: f32,
    pub char: f32,
    pub age: f32,
    pub wood: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FirePatch {
    pub index: u8,
    pub generation: u16,
    pub reached: u16,
    pub quenched: u16,
    pub sites: [FireSample; SITES],
    /// Authority time when this row last changed, including a stopped row.
    pub tick: u64,
    pub revision: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FireView {
    pub tick: u64,
    pub revision: u32,
    pub patches: Vec<FirePatch>,
    // A previously removed entity may still be in the interpolation
    // window when a new generation is created under the same key.
    retired: Vec<(u64, u32)>,
    membership: Option<u128>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FireRow {
    pub index: u8,
    pub data: String,
}

#[derive(Default)]
pub(super) struct Publication {
    pub stamp: String,
    pub rows: Vec<FireRow>,
    pub revision: u32,
    scratch: String,
}

const FORMAT: u8 = b'A';
const STAMP: usize = 13; // version, 36 bits of quarter-seconds, 32-bit revision
const MASK: usize = CELLS.div_ceil(6);

pub(super) fn put(out: &mut String, mut value: u64, n: usize) {
    for _ in 0..n {
        out.push(ALPHABET[value as usize & 63] as char);
        value >>= 6;
    }
}

fn digit(b: u8) -> Option<u8> {
    Some(match b {
        b'0'..=b'9' => b - b'0',
        b'A'..=b'Z' => b - b'A' + 10,
        b'a'..=b'z' => b - b'a' + 36,
        b'-' => 62,
        b'_' => 63,
        _ => return None,
    })
}

pub(super) struct Reader<'a>(pub &'a [u8]);

impl Reader<'_> {
    pub(super) fn take(&mut self, n: usize) -> Option<u64> {
        let (head, tail) = self.0.split_at_checked(n)?;
        self.0 = tail;
        let mut value = 0;
        for &c in head.iter().rev() {
            if value > u64::MAX >> 6 {
                return None;
            }
            value = value << 6 | u64::from(digit(c)?);
        }
        Some(value)
    }

    fn stamp(&mut self) -> Option<(u64, u32)> {
        let (&version, bytes) = self.0.split_first()?;
        self.0 = bytes;
        if version != FORMAT {
            return None;
        }
        Some((self.take(6)?, self.take(6)?.try_into().ok()?))
    }
}

fn stamp(out: &mut String, tick: u64, revision: u32) {
    out.clear();
    out.push(FORMAT as char);
    put(out, tick, 6);
    put(out, u64::from(revision), 6);
}

fn unit(x: f32, max: u64) -> u64 {
    (x.clamp(0., 1.) * max as f32).round() as u64
}

fn hot(s: &FireSample) -> bool {
    s.release > 0. || s.glow > 0. || s.smoke > 0. || s.heat > 0.01
}

impl FirePatch {
    /// Hazard and harvest prompts use gas and actual loss at the plant.
    /// Elevated temperature by itself is neither a flame nor a harvest loss.
    pub fn scar(&self, site: usize) -> Scar {
        self.sites.get(site).map_or_else(Scar::default, |s| Scar {
            heat: s.release,
            char: s.char,
        })
    }

    pub(super) fn within_reach(&self, [x, y]: [f32; 2], radius: f32) -> bool {
        self.sites.iter().enumerate().any(|(j, s)| {
            // Check the same quantized threshold on the host and client.
            if unit(s.release, 63) < 12 || self.quenched & (1 << j) != 0 {
                return false;
            }
            let [u, v] = super::bed::uv(self.index as usize, j);
            (u - x).hypot(v - y) <= radius
        })
    }

    /// 16 chars for the settled scar, plus 5 per emitting or hot site.
    /// Header + metadata + even a fully active patch fits one short_str.
    fn write_body(&self, out: &mut String) {
        put(out, self.index.into(), 2);
        put(out, self.generation.into(), 3);
        put(out, self.reached.into(), 3);
        put(out, self.quenched.into(), 3);
        let mut emitting = 0u16;
        for (i, s) in self.sites.iter().enumerate() {
            emitting |= u16::from(hot(s)) << i;
        }
        put(out, emitting.into(), 3);
        for (i, s) in self.sites.iter().enumerate() {
            put(out, unit(s.char, 63), 1);
            if emitting & (1 << i) != 0 {
                // Preserve small glowing pockets and the dim end of the gas tail.
                let word = unit(s.release, 63)
                    | (unit(s.glow.sqrt(), 31) << 6)
                    | (unit(s.smoke, 15) << 11)
                    | (unit(s.heat, 15) << 15)
                    | (u64::from(s.wood) << 19)
                    | (((s.age * 16.).round().clamp(0., 1023.) as u64) << 20);
                put(out, word, 5);
            }
        }
    }

    pub fn decode(data: &str) -> Option<Self> {
        let mut r = Reader(data.as_bytes());
        let (tick, revision) = r.stamp()?;
        let index = r.take(2)?;
        if index >= CELLS as u64 {
            return None;
        }
        let mut result = Self {
            tick,
            revision,
            index: index as u8,
            generation: r.take(3)?.try_into().ok()?,
            reached: r.take(3)?.try_into().ok()?,
            quenched: r.take(3)?.try_into().ok()?,
            ..Self::default()
        };
        let emitting = u16::try_from(r.take(3)?).ok()?;
        if result.reached == 0 || (emitting | result.quenched) & !result.reached != 0 {
            return None;
        }
        for (i, site) in result.sites.iter_mut().enumerate() {
            site.char = r.take(1)? as f32 / 63.;
            if site.char != 0. && result.reached & (1 << i) == 0 {
                return None;
            }
            if emitting & (1 << i) != 0 {
                let word = r.take(5)?;
                if result.quenched & (1 << i) == 0 {
                    site.release = (word & 63) as f32 / 63.;
                    site.glow = (((word >> 6) & 31) as f32 / 31.).powi(2);
                    site.smoke = ((word >> 11) & 15) as f32 / 15.;
                    site.heat = ((word >> 15) & 15) as f32 / 15.;
                }
                site.wood = (word & (1 << 19)) != 0;
                site.age = (word >> 20) as f32 / 16.;
            }
        }
        r.0.is_empty().then_some(result)
    }
}

impl Publication {
    /// Iterate in cell order, keeping each unchanged entity byte-identical
    /// so the native delta encoder skips it even while its neighbors burn.
    pub fn update(&mut self, tick: u64, patches: impl Iterator<Item = FirePatch>) {
        let revision = self.revision.wrapping_add(1);
        let mut mask = [0u8; MASK];
        let mut changed = self.stamp.is_empty();
        let mut count = 0;
        for patch in patches {
            let index = patch.index as usize;
            mask[index / 6] |= 1 << (index % 6);
            self.scratch.clear();
            patch.write_body(&mut self.scratch);
            while self.rows.get(count).is_some_and(|r| r.index < patch.index) {
                self.rows.remove(count);
                changed = true;
            }
            if self.rows.get(count).is_none_or(|r| r.index != patch.index) {
                self.rows.insert(
                    count,
                    FireRow {
                        index: patch.index,
                        data: String::with_capacity(123),
                    },
                );
            }
            let row = &mut self.rows[count].data;
            if row.get(STAMP..) != Some(self.scratch.as_str()) {
                stamp(row, tick, revision);
                row.push_str(&self.scratch);
                debug_assert!(row.len() <= 123);
                changed = true;
            }
            count += 1;
        }
        if changed || self.rows.len() != count {
            self.rows.truncate(count);
            self.revision = revision;
            stamp(&mut self.stamp, tick, revision);
            for b in mask {
                put(&mut self.stamp, b.into(), 1);
            }
        }
    }
}

impl FireView {
    /// Position and radius are expressed in room UV, as for the coarse scar.
    pub fn can_douse(&self, uv: [f32; 2], radius: f32) -> bool {
        self.patches.iter().any(|p| p.within_reach(uv, radius))
    }

    pub fn site_scar(&self, symbols: &str, uv: [f32; 2]) -> Scar {
        let Some(patch) = self.patch(Scar::index(uv)) else {
            return Scar::at(symbols, uv);
        };
        patch.scar(Scar::site(uv))
    }

    pub fn patch(&self, index: usize) -> Option<&FirePatch> {
        let k = self
            .patches
            .binary_search_by_key(&index, |p| p.index as usize)
            .ok()?;
        self.patches.get(k)
    }

    /// The observer has lost contact. Cool the last visible footprint
    /// without simulating a new ignition, consuming fuel, or changing
    /// authority ordering. A full row on re-entry corrects this estimate.
    pub fn age_absent(&mut self, seconds: f32) {
        if seconds <= 0. || !seconds.is_finite() {
            return;
        }
        for patch in &mut self.patches {
            for sample in &mut patch.sites {
                sample.release = 0.;
                sample.heat = 0.;
                sample.smoke = 0.;
                sample.glow = 0.;
                sample.char = (sample.char - seconds * 0.004).max(0.);
            }
        }
    }

    /// Replication may defer an individual entity under its byte budget.
    /// Keep its previous state until the correct row arrives. Membership
    /// removals are immediate and old row timestamps cannot restart a fire.
    pub fn observe(&mut self, header: &str, rows: &[String]) -> bool {
        let mut r = Reader(header.as_bytes());
        let Some((tick, revision)) = r.stamp() else {
            return false;
        };
        if (tick, revision) < (self.tick, self.revision) || r.0.len() != MASK {
            return false;
        }
        let mut mask = 0u128;
        for (i, &b) in r.0.iter().enumerate() {
            let Some(bits) = digit(b) else { return false };
            mask |= u128::from(bits) << (6 * i);
        }
        if mask >> CELLS != 0 {
            return false;
        }
        if let Some(previous) = self.membership {
            if (tick, revision) == (self.tick, self.revision) && mask != previous {
                return false;
            }
            // A removal can arrive before the first row. Require a re-added
            // entity to postdate the last known absence, even in that case.
            let mut added = mask & !previous;
            while added != 0 {
                let i = added.trailing_zeros() as usize;
                added &= added - 1;
                self.retired.resize(CELLS, (0, 0));
                self.retired[i] = (self.tick, self.revision);
            }
        }
        self.membership = Some(mask);
        let present = |i: u8| mask & (1 << i) != 0;
        self.patches.retain(|p| present(p.index));
        for row in rows.iter().take(CELLS) {
            let Some(p) = FirePatch::decode(row) else {
                continue;
            };
            if !present(p.index)
                || (p.tick, p.revision) > (tick, revision)
                || self
                    .retired
                    .get(p.index as usize)
                    .is_some_and(|&cut| cut >= (p.tick, p.revision))
            {
                continue;
            }
            match self.patches.binary_search_by_key(&p.index, |p| p.index) {
                Ok(k) => {
                    let old = &self.patches[k];
                    // The same authority row can correct an offline estimate.
                    if (p.tick, p.revision) >= (old.tick, old.revision) {
                        self.patches[k] = p;
                    }
                }
                Err(k) => self.patches.insert(k, p),
            }
        }
        self.tick = tick;
        self.revision = revision;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn burning(index: u8, generation: u16) -> FirePatch {
        FirePatch {
            index,
            generation,
            reached: u16::MAX,
            sites: [FireSample {
                heat: 1.,
                release: 0.63,
                char: 0.37,
                age: 4.3,
                glow: 0.06,
                smoke: 0.41,
                wood: true,
            }; SITES],
            ..Default::default()
        }
    }

    #[test]
    fn full_patch_fits_a_short_string_and_damaged_rows_have_no_effect() {
        let mut stream = Publication::default();
        let mut view = FireView::default();
        stream.update(7_124_332_111, [burning(99, u16::MAX)].into_iter());
        let full = &stream.rows[0].data;
        assert_eq!((stream.stamp.len(), full.len()), (30, 123));
        for end in 0..full.len() {
            assert!(FirePatch::decode(&full[..end]).is_none());
        }
        assert!(FirePatch::decode(&(full.to_owned() + "_")).is_none());
        let mut damaged = full.clone();
        damaged.replace_range(32..33, "?");
        assert!(view.observe(&stream.stamp, &[damaged]));
        assert!(view.patches.is_empty());
        assert!(view.observe(&stream.stamp, std::slice::from_ref(full)));
        let heat = view.patch(99).unwrap().sites[8];
        assert!(heat.wood && (heat.release - 0.63).abs() < 0.01 && heat.heat == 1.);
        assert!(heat.glow > 0. && heat.smoke > 0. && (heat.age - 4.3).abs() < 0.04);
        let saved = view.clone();
        let mut bad = stream.stamp.clone();
        bad.replace_range(29.., "_"); // mask bits outside the room
        assert!(!view.observe(&bad, &[]));
        assert_eq!(view, saved);
        assert!(Reader(b"___________").take(11).is_none());
    }

    #[test]
    fn retirement_fences_deferred_rows_and_reordered_dousing_even_within_one_tick() {
        let mut stream = Publication::default();
        let mut view = FireView::default();
        let fire = burning(7, 1);
        let next = burning(7, 2);
        stream.update(10, [fire].into_iter());
        let old = stream.rows[0].data.clone();
        assert!(view.observe(&stream.stamp, &[])); // membership only
        stream.update(10, std::iter::empty());
        assert!(view.observe(&stream.stamp, &[]));
        let absent = stream.stamp.clone();
        stream.update(10, [next].into_iter());
        let lit = stream.rows[0].data.clone();
        let lit_stamp = stream.stamp.clone();
        assert!(view.observe(&lit_stamp, std::slice::from_ref(&old)));
        assert!(view.patches.is_empty());
        assert!(view.observe(&lit_stamp, std::slice::from_ref(&lit)));
        assert_eq!(view.patch(7).unwrap().generation, 2);

        let mut doused = next;
        doused.quenched = u16::MAX;
        stream.update(10, [doused].into_iter());
        let wet = stream.rows[0].data.clone();
        assert!(view.observe(&lit_stamp, std::slice::from_ref(&wet)));
        assert!(view.patch(7).unwrap().sites[0].release > 0.);
        assert!(view.observe(&stream.stamp, &[wet, old, lit.clone()]));
        assert!(!view.observe(&lit_stamp, &[lit]));
        assert!(!view.observe(&absent, &[]));
        let scar = view.patch(7).unwrap().scar(0);
        assert!(scar.heat == 0. && scar.char > 0.);
    }

    #[test]
    fn late_join_accepts_unchanged_rows_and_reentry_corrects_missing_room_estimates() {
        let mut stream = Publication::default();
        let cold = burning(6, 2);
        stream.update(12, [cold].into_iter());
        let old = stream.rows[0].data.clone();
        stream.update(14, [cold, burning(53, 1)].into_iter());
        assert_eq!(stream.rows[0].data, old);
        let mut view = FireView::default();
        let rows: Vec<_> = stream.rows.iter().rev().map(|r| r.data.clone()).collect();
        assert!(view.observe(&stream.stamp, &rows));
        let baseline = view.clone();
        assert_eq!(view.patches.len(), 2);
        view.age_absent(10.);
        let site = view.patch(53).unwrap().sites[0];
        assert_eq!(site.release + site.glow + site.smoke + site.heat, 0.);
        assert!(site.char < 0.37 && site.char > 0.);
        assert!(view.observe(&stream.stamp, &rows));
        assert_eq!(view, baseline);
    }
}
