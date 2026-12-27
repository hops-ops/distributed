//! Stable private save byte. Three low bits hold the current species (zero
//! recalls it). The upper five bits store three independent base-three digits
//! for the dog's, cat's and goat's coats. All pre-existing values 0..=5
//! still select the same companion with all three original coats.

const COATS: u8 = 3;
const MASK: u8 = 7;
const WEIGHT: [u8; 6] = [0, 0, 0, 1, COATS, COATS * COATS];

pub fn valid(roster: u8) -> bool {
    usize::from(kind(roster)) < WEIGHT.len() && roster >> 3 < COATS.pow(3)
}

pub fn kind(roster: u8) -> u8 {
    roster & MASK
}

pub fn select(roster: u8, species: u8) -> u8 {
    (roster & !MASK) | (species & MASK)
}

/// Replicate just the active species and its own coat. A recalled pet always
/// sends zero and a bird always sends its original species number.
pub fn visible(roster: u8) -> u8 {
    let species = kind(roster);
    let weight = WEIGHT.get(usize::from(species)).copied().unwrap_or(0);
    let coat = (roster >> 3).checked_div(weight).unwrap_or(0) % COATS;
    species | (coat << 3)
}

/// Only accept a coat for the animal currently out. Duplicate selections,
/// stale requests for a previous pet and out-of-range indices have no effect.
pub fn recolor(roster: u8, requested: u8) -> Option<u8> {
    let species = kind(roster);
    let weight = *WEIGHT.get(usize::from(species))?;
    let coat = requested >> 3;
    if weight == 0 || coat >= COATS || kind(requested) != species || !valid(roster) {
        return None;
    }
    let current = visible(roster) >> 3;
    let group = roster >> 3;
    let new = group - current * weight + coat * weight;
    (current != coat).then_some(species | (new << 3))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_roster_restores_each_coat_independently_including_after_recall() {
        let mut seen = std::collections::BTreeSet::new();
        for dog in 0..3 {
            for cat in 0..3 {
                for goat in 0..3 {
                    let mut saved = 0;
                    let looks = [0, 0, 0, dog, cat, goat];
                    for (kind, &coat) in (0..=5).zip(&looks) {
                        let called = select(saved, kind);
                        saved = recolor(called, kind | coat << 3).unwrap_or(called);
                    }
                    for (kind, &coat) in (0..=5).zip(&looks) {
                        let called = select(saved, kind);
                        assert!(valid(called));
                        assert!(seen.insert(called));
                        assert_eq!(visible(called), kind | coat << 3);
                        assert_eq!(recolor(called, visible(called)), None);
                    }
                }
            }
        }
        for code in 0..=u8::MAX {
            assert_eq!(valid(code), seen.contains(&code));
        }
    }
}
