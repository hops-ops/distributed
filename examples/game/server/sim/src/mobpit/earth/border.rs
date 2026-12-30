//! The two authorities on either side of a doorway have nine columns
//! of terrain in common. Order them by increasing world coordinates on
//! both sides, without ever converting distant room positions to floats.
//! Both soil removal and water connections only grow. Their union is
//! independent of notification order, including simultaneous blasts.
use super::*;

const WIDTH: usize = (2. * PASSAGE / TERRAIN_CELL) as usize + 1;
pub(super) const LENGTH: usize = SIDE - 2 * WIDTH;
const COUNT: usize = LENGTH * WIDTH;
pub(super) const WET: u8 = 0x40;

fn side(step: (i32, i32)) -> Option<usize> {
    DOORWAYS.iter().position(|&(_, d)| d == step)
}

// The four corner squares are load bearing. No third room can change the
// side of a crossing, or see a different corner through its diagonal halo.
pub(super) fn corner(i: usize) -> bool {
    [i % SIDE, i / SIDE]
        .into_iter()
        .all(|x| !(WIDTH..SIDE - WIDTH).contains(&x))
}

pub(super) fn outside(i: usize) -> bool {
    [i % SIDE, i / SIDE]
        .into_iter()
        .any(|x| x == 0 || x == SIDE - 1)
}

fn strip(i: usize) -> Option<(usize, usize)> {
    let (x, y) = (i % SIDE, i / SIDE);
    let across = |v: usize, along: usize, axis| {
        if !(WIDTH..SIDE - WIDTH).contains(&along) {
            return None;
        }
        let offset = (along - WIDTH) * WIDTH;
        if v < WIDTH {
            Some((axis + 1, offset + v))
        } else if v >= SIDE - WIDTH {
            Some((axis, offset + v - (SIDE - WIDTH)))
        } else {
            None
        }
    };
    across(x, y, 0).or_else(|| across(y, x, 2))
}

fn vertex(side: usize, slot: usize) -> usize {
    let v = slot % WIDTH + if side & 1 == 0 { SIDE - WIDTH } else { 0 };
    let along = slot / WIDTH + WIDTH;
    if side < 2 {
        v + SIDE * along
    } else {
        along + SIDE * v
    }
}

pub(super) fn mutable(ctx: PitRoomContext) -> bool {
    let at = (ctx.x, ctx.y);
    ctx.x.unsigned_abs().max(ctx.y.unsigned_abs()) <= MAX_ROOM as u32
        && !portal::temple(at)
        && !yard::practice(at)
        && at != airfield::ROOM
}

/// Build the opposite owner's foundation mask only after the first
/// impact close enough to affect that side. No live neighbour is needed.
#[derive(Default)]
pub(in crate::mobpit) struct Borders([Option<Box<[bool]>>; 4]);

impl Borders {
    fn fixed(&mut self, ctx: PitRoomContext, layout: &PitRoomLayout, i: usize) -> bool {
        let Some((edge, slot)) = strip(i) else {
            return corner(i);
        };
        let (bit, (dx, dy)) = DOORWAYS[edge];
        if layout.open & bit == 0 && point(i)[usize::from(dx != 0)].abs() >= DOOR_HALF {
            return true;
        }
        let mask = self.0[edge].get_or_insert_with(|| {
            let other = PitRoomContext {
                x: ctx.x + dx,
                y: ctx.y + dy,
                ..ctx
            };
            let mut pins = vec![true; COUNT];
            if mutable(other) {
                let room = RoomMovement::permanent(other);
                if room.layout.pattern != CAVERN {
                    let supports = protections(other, &room.layout, &room.sites);
                    for (k, pinned) in pins.iter_mut().enumerate() {
                        let j = vertex(edge ^ 1, k);
                        *pinned =
                            supports(j) || room.ground.terrain().unwrap().samples()[j] == HOLE;
                    }
                }
            }
            pins.into_boxed_slice()
        });
        mask[slot]
    }
}

pub(super) fn protections<'a>(
    ctx: PitRoomContext,
    layout: &'a PitRoomLayout,
    sites: &'a living::Sites,
) -> impl Fn(usize) -> bool + 'a {
    let at = (ctx.x, ctx.y);
    let ridge = upland::upland(ctx.seed, at);
    let buildings = city::buildings(ctx.seed, at);
    move |i| {
        let [a, b] = point(i);
        fixed(layout, sites, a, b)
            || (!ridge.level() && ridge.crag(a, b) > 0.2)
            || buildings.iter().any(|building| {
                let [u, v] = building.local(a, b);
                u.abs() <= building.width + TERRAIN_CELL && v.abs() <= building.depth + TERRAIN_CELL
            })
    }
}

pub(super) fn pins<'a>(
    ctx: PitRoomContext,
    layout: &'a PitRoomLayout,
    sites: &'a living::Sites,
    borders: &'a mut Borders,
) -> impl FnMut(usize) -> bool + 'a {
    let supported = protections(ctx, layout, sites);
    move |i| outside(i) || supported(i) || borders.fixed(ctx, layout, i)
}

/// Only occupied, submerged cuts can carry water. Zero is an intact post.
pub fn valid_strip(bytes: &[u8]) -> bool {
    bytes.len() == COUNT
        && bytes.iter().any(|&b| b != 0)
        && bytes
            .iter()
            .all(|&b| b == 0 || (1..=LAYERS).contains(&(b & !WET)))
}

/// Merge two valid observations, retaining the deeper floor and either
/// route to water. An old ticket can never put soil back.
pub fn merge_strip(into: &mut [u8], from: &[u8]) -> bool {
    let mut changed = false;
    for (a, &b) in into.iter_mut().zip(from) {
        let next = (*a & !WET).max(b & !WET) | ((*a | b) & WET);
        changed |= next != *a;
        *a = next;
    }
    changed
}

impl Excavation {
    pub(super) fn encoded(&self, i: usize) -> u8 {
        self.empty[i]
            | if self.inlets.binary_search(&(i as u16)).is_ok() {
                WET
            } else {
                0
            }
    }

    /// Carry flood connectivity across the seam, including when the
    /// actual river breach is well outside the other room's survey.
    pub(super) fn remember_inlets(&mut self, dry: &DryCuts, original: &[f32]) {
        self.inlets.clear();
        for (i, &depth) in self.empty.iter().enumerate() {
            if depth > 0
                && apron(i)
                && original[i] - self.depth(i) < DryCuts::HIGH
                && !dry.sealed(i)
            {
                self.inlets.push(i as u16);
            }
        }
    }

    /// The shared soil in a neighbouring room's direction. Unchanged
    /// boundaries put no extra bytes on a doorway ticket.
    pub fn passage(&self, step: (i32, i32)) -> Option<Vec<u8>> {
        if self.empty.is_empty() {
            return None;
        }
        let edge = side(step)?;
        let at = |k| vertex(edge, k);
        if !(0..COUNT).any(|k| self.empty[at(k)] != 0) {
            return None;
        }
        Some((0..COUNT).map(|k| self.encoded(at(k))).collect())
    }
}

impl RoomMovement {
    /// Apply a trusted, absolute observation from the adjacent owner.
    /// Both resident heightfields are bounded against the same supports,
    /// so their pointwise minimum preserves the walking grade.
    pub fn join_passage(&mut self, step: (i32, i32), bytes: &[u8]) -> bool {
        let Some(edge) = side(step) else { return false };
        if !valid_strip(bytes) || !mutable(self.context) || self.layout.pattern == CAVERN {
            return false;
        }
        let mut next = self.excavation.clone();
        next.empty.resize(POSTS, 0);
        let mut changed = false;
        for (k, &sample) in bytes.iter().enumerate().filter(|(_, b)| **b != 0) {
            let i = vertex(edge, k);
            let depth = sample & !WET;
            if depth > next.empty[i] {
                next.empty[i] = depth;
                changed = true;
            }
            if sample & WET != 0 {
                if let Err(pos) = next.inlets.binary_search(&(i as u16)) {
                    next.inlets.insert(pos, i as u16);
                    changed = true;
                }
            }
        }
        if changed {
            self.set_cuts(next);
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_cuts_on_all_four_sides_converge_even_after_restore() {
        let origin = PitRoomContext {
            x: 0,
            y: 0,
            seed: DEFAULT_SEED,
        };
        let mut wet = 0;
        for (edge, (_, (dx, dy))) in DOORWAYS.into_iter().enumerate() {
            let mut a = RoomMovement::new(origin);
            let dest = PitRoomContext {
                x: dx,
                y: dy,
                ..origin
            };
            let mut b = RoomMovement::new(dest);
            let cut = |room: &mut RoomMovement, offset: f32| {
                let x = dx as f32 * offset;
                let y = dy as f32 * offset;
                let z = room.terrain().surface(x, y).unwrap().0;
                assert!(room.excavate([x, y, z]), "{edge} {x} {y}");
            };
            cut(&mut a, 18.75);
            cut(&mut b, -19.);
            let left = a.cuts().passage((dx, dy)).unwrap();
            let right = b.cuts().passage((-dx, -dy)).unwrap();
            assert_ne!(left, right);
            assert!(a.join_passage((dx, dy), &right));
            assert!(b.join_passage((-dx, -dy), &left));
            // A connected pool may bring back knowledge of a remote inlet.
            b.join_passage((-dx, -dy), &a.cuts().passage((dx, dy)).unwrap());
            a.join_passage((dx, dy), &b.cuts().passage((-dx, -dy)).unwrap());
            cut(&mut a, 19.5);
            // A narrow doorway can reach its maximum grade before the
            // crater behind it stops deepening.
            let latest = a.cuts().passage((dx, dy)).unwrap();
            let dirty = b.cuts().passage((-dx, -dy)).as_ref() != Some(&latest);
            assert_eq!(b.join_passage((-dx, -dy), &latest), dirty);
            let mut restored = RoomMovement::new(dest);
            restored.set_cuts(Excavation::unpack(&b.cuts().pack()).unwrap());
            assert!(!restored.join_passage((-dx, -dy), &left));
            assert!(!restored.join_passage((dx, dy), &[]));
            assert!(!restored.join_passage((dx, dy), &[255; COUNT]));
            let original = a.terrain();
            let other = restored.terrain();
            for slot in 0..COUNT {
                let (i, j) = (vertex(edge, slot), vertex(edge ^ 1, slot));
                assert_eq!(strip(i), Some((edge, slot)));
                assert_eq!(strip(j), Some((edge ^ 1, slot)));
                assert_eq!(
                    original.heights[i], other.heights[j],
                    "edge {edge} slot {slot}"
                );
                assert_eq!(a.dry.sealed(i), restored.dry.sealed(j));
            }
            let depth = a
                .cuts()
                .vertex_depth(dx as f32 * arena::HALF, dy as f32 * arena::HALF);
            // Even the shallowest crossing (the steep north bank) loses
            // five layers at the boundary and a metre within the overlap.
            assert!(depth >= 0.5, "edge {edge}, only {depth} m");
            assert!(latest.iter().any(|b| b & !WET >= 10));
            wet += usize::from(latest.iter().any(|b| b & WET != 0));
        }
        assert!((1..4).contains(&wet), "exercise both springs and dry cuts");
    }
}
