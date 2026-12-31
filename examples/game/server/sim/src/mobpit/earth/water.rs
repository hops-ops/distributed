//! A water column represents a quarter square metre of the bed.
//! Volumes are integral millimetres of water on that footprint. A transfer
//! subtracts and adds exactly the same amount, including at a dry front.
//! The server steps only connected patches touched by excavation.
use super::*;
use std::sync::Arc;
mod edge;
pub use edge::Share;

/// Groundwater seeps up to this head, never all the way to the coast.
pub const WATER_TABLE: f32 = -7.5;
const DRY: i16 = i16::MIN;
const NATURAL: i16 = i16::MAX;
const MILLIMETRES: f32 = 1000.;

fn valid_head(h: i16) -> bool {
    h == DRY || (mm(BEDROCK)..=0).contains(&h)
}

fn mm(h: f32) -> i16 {
    (h * MILLIMETRES).round() as i16
}

fn metres(h: i16) -> f32 {
    f32::from(h) / MILLIMETRES
}

fn wet_head(h: i16) -> Option<f32> {
    (h != NATURAL && h != DRY).then(|| metres(h))
}

fn bed_probe(bed: i16) -> f32 {
    metres(bed) + 0.001
}

/// Absolute water elevations on the triangle lattice. Dry activated
/// columns and untouched posts have distinct sentinels. Late arrivals
/// need one observation, irrespective of the number of simulation steps.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pools(Option<Arc<[i16]>>);

impl Pools {
    fn get(&self, i: usize) -> i16 {
        self.0.as_ref().map_or(NATURAL, |a| a[i])
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    /// Fast identity check for a renderer retaining the previous upload.
    pub fn same_observation(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }

    /// A wet post and the same post after drainage need the same mesh.
    /// Only the transition to or from a natural post changes the footprint.
    pub fn same_footprint(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => {
                Arc::ptr_eq(a, b)
                    || a.iter()
                        .zip(b.iter())
                        .all(|(&x, &y)| (x == NATURAL) == (y == NATURAL))
            }
            (None, None) => true,
            _ => false,
        }
    }

    pub fn unpack(mut bytes: &[u8]) -> Option<Self> {
        if bytes.is_empty() {
            return Some(Self::default());
        }
        let mut levels = vec![NATURAL; POSTS];
        let mut end = 0;
        while !bytes.is_empty() {
            let [lo, hi, n, rest @ ..] = bytes else {
                return None;
            };
            let start = usize::from(u16::from_le_bytes([*lo, *hi]));
            if start < end || *n == 0 {
                return None;
            }
            end = start + usize::from(*n);
            bytes = rest;
            for v in levels.get_mut(start..end)? {
                let [a, b, tail @ ..] = bytes else {
                    return None;
                };
                let level = i16::from_le_bytes([*a, *b]);
                if !valid_head(level) {
                    return None;
                }
                *v = level;
                bytes = tail;
            }
        }
        Some(Self(Some(levels.into())))
    }

    /// Water is published separately from the solid geometry. The format
    /// is runs of start (u16 LE), count (u8) and signed millimetres (i16 LE).
    fn pack(&self) -> Vec<u8> {
        let Some(levels) = &self.0 else {
            return Vec::new();
        };
        let mut bytes = Vec::new();
        let mut i = 0;
        while i < levels.len() {
            if levels[i] == NATURAL {
                i += 1;
                continue;
            }
            let start = i;
            bytes.extend((i as u16).to_le_bytes());
            let length = bytes.len();
            bytes.push(0);
            while i < levels.len() && levels[i] != NATURAL && i - start < 255 {
                bytes.extend(levels[i].to_le_bytes());
                i += 1;
            }
            bytes[length] = (i - start) as u8;
        }
        bytes
    }

    /// An empty controlled post has no visible sheet. Its bed is still
    /// present in the surface mesh so water can get there without a recut.
    pub fn posts(&self) -> impl Iterator<Item = (usize, Option<f32>)> + '_ {
        self.0
            .iter()
            .flat_map(|levels| levels.iter().enumerate())
            .filter_map(|(i, &h)| (h != NATURAL).then_some((i, (h != DRY).then(|| metres(h)))))
    }
}

#[derive(Default, Clone, Debug)]
pub struct DryCuts {
    // Newly exposed bed elevations let a wet front meet the actual
    // sloping face. A wet corner must not fill an entire dry triangle.
    cut: Option<Arc<[i16]>>,
    // Undersides of slabs supporting surface water. A swimmer above
    // one and a traveller below it occupy different spaces.
    shelf: Option<Arc<[i16]>>,
    // A column can have several floors. Retain the sparse rock geometry
    // so a pool report can identify the actual occupied void by its head.
    rock: Arc<[RoofColumn]>,
    pools: Pools,
}

#[derive(Debug, Clone, Copy)]
struct RoofColumn {
    i: usize,
    original: f32,
    depth: f32,
    rock: Rock,
}

impl DryCuts {
    pub(super) const HIGH: f32 = -BASIN.bank + distributed_game_world::ecology::MAX_RISE;

    /// Start all fresh cuts sealed until the room publishes actual liquid.
    /// This also keeps a just-arrived floor from flashing full for one frame.
    pub fn survey(cuts: &Excavation, original: &[f32]) -> Self {
        if cuts.is_empty() || original.len() != POSTS {
            return Self::default();
        }
        let mut cut = vec![NATURAL; POSTS];
        let mut shelf = None;
        let mut rock = Vec::new();
        for (i, _, depth) in cuts.posts() {
            if original[i] >= drainage::REEF_FLOOR && original[i] - depth < Self::HIGH {
                let space = flow_space(cuts, original, i);
                cut[i] = mm(space.bed);
                if let Some(bottom) = space.support {
                    shelf.get_or_insert_with(|| vec![NATURAL; POSTS])[i] = mm(bottom);
                }
                let column = cuts.gallery.rock(i);
                if column.solid() {
                    rock.push(RoofColumn {
                        i,
                        original: original[i],
                        depth,
                        rock: column,
                    });
                }
            }
        }
        Self {
            cut: cut.iter().any(|&b| b != NATURAL).then(|| cut.into()),
            shelf: shelf.map(Into::into),
            rock: rock.into(),
            pools: Pools::default(),
        }
    }

    /// Return whether a different floor or roof now supports the liquid.
    pub fn set_pools(&mut self, pools: Pools) -> bool {
        let mut changed = false;
        if let Some(cut) = &mut self.cut {
            for &RoofColumn {
                i,
                original,
                depth,
                rock,
            } in self.rock.iter()
            {
                let h = pools.get(i);
                let space = select_space(original, depth, rock, wet_head(h));
                let bed = mm(space.bed);
                if cut[i] != bed {
                    Arc::make_mut(cut)[i] = bed;
                    changed = true;
                }
                let support = space.support.map_or(NATURAL, mm);
                let previous = self.shelf.as_ref().map_or(NATURAL, |shelf| shelf[i]);
                if support != previous {
                    let shelf = self
                        .shelf
                        .get_or_insert_with(|| vec![NATURAL; POSTS].into());
                    Arc::make_mut(shelf)[i] = support;
                    changed = true;
                }
            }
        }
        self.pools = pools;
        changed
    }

    /// Babylon clips its water mesh against the seeded grid. The roof
    /// colliders alone describe quads, not the water bed at each corner.
    pub(super) fn shelf_layers(&self, floor: &[f32]) -> Vec<u8> {
        let (Some(tops), Some(bases)) = (&self.cut, &self.shelf) else {
            return Vec::new();
        };
        let mut layers = vec![0; 2 * POSTS];
        for (i, &base) in bases.iter().enumerate() {
            if base != NATURAL {
                let offset = |h| ((metres(h) - floor[i]) / LAYER).round() as u8;
                layers[2 * i] = offset(base);
                layers[2 * i + 1] = offset(tops[i]);
            }
        }
        layers
    }

    pub fn pools(&self) -> &Pools {
        &self.pools
    }

    pub fn sealed(&self, i: usize) -> bool {
        if i >= POSTS {
            return false;
        }
        match self.pools.get(i) {
            NATURAL => self.cut.as_ref().is_some_and(|cut| cut[i] != NATURAL),
            DRY => true,
            _ => false,
        }
    }

    /// Interpolate only the free surface across a partly wet triangle.
    /// A high, dry bank does not pull the pool back up to the sea datum.
    pub fn local_level(&self, [x, y]: [f32; 2]) -> Option<f32> {
        if self.cut.is_none() && self.pools.is_empty() {
            return None;
        }
        let [u, v] = [x, y].map(|p| (p + arena::HALF + PASSAGE) / TERRAIN_CELL);
        if !(0.0..(SIDE - 1) as f32).contains(&u) || !(0.0..(SIDE - 1) as f32).contains(&v) {
            return None;
        }
        let i = u as usize + v as usize * SIDE;
        let (a, b) = (u.fract(), v.fract());
        let mut sum = 0.;
        let mut weight = 0.;
        let mut dry = false;
        let corners = [
            (i, 1. - a.max(b)),
            (i + SIDE + 1, a.min(b)),
            (i + if a > b { 1 } else { SIDE }, (a - b).abs()),
        ];
        for (j, w) in corners {
            if w <= 0. {
                continue;
            }
            match self.pools.get(j) {
                NATURAL => dry |= self.cut.as_ref().is_some_and(|cut| cut[j] != NATURAL),
                DRY => dry = true,
                head => {
                    sum += w * metres(head);
                    weight += w;
                }
            }
        }
        if weight == 0. {
            return dry.then_some(BEDROCK - 1.);
        }
        let surface = sum / weight;
        let mut h = surface;
        if dry {
            if let Some(cut) = &self.cut {
                for (j, w) in corners {
                    if cut[j] != NATURAL && self.pools.get(j) == DRY {
                        h += w * (metres(cut[j]) - 0.012 - surface).min(0.);
                    }
                }
            }
        }
        Some(h)
    }

    pub fn contains(&self, p: [f32; 2]) -> bool {
        self.local_level(p).is_some_and(|h| h < BEDROCK)
    }

    /// The free surface can be above an intact tunnel roof. Sample the
    /// same half-metre post as the excavation when choosing a floor.
    pub fn below_pool(&self, p: [f32; 2], feet: f32) -> bool {
        let Some(shelf) = &self.shelf else {
            return false;
        };
        let [x, y] = p.map(|q| ((q + arena::HALF + PASSAGE) / TERRAIN_CELL).round() as isize);
        if x < 0 || y < 0 || x >= SIDE as isize || y >= SIDE as isize {
            return false;
        }
        let bottom = shelf[y as usize * SIDE + x as usize];
        bottom != NATURAL && feet < metres(bottom)
    }

    pub fn level_at_feet(&self, p: [f32; 2], feet: f32, stage: f32) -> f32 {
        if self.below_pool(p, feet) {
            BEDROCK - 1.
        } else {
            self.level(p, stage)
        }
    }

    pub fn level(&self, p: [f32; 2], stage: f32) -> f32 {
        self.local_level(p).unwrap_or(stage)
    }

    /// Cache the full footprint of an active patch. An isolated, dry
    /// gallery never generates a water sheet, even at the highest tide.
    pub fn water_bed<'a>(&self, terrain: &'a RoomTerrain) -> std::borrow::Cow<'a, RoomTerrain> {
        let Some(cut) = &self.cut else {
            return std::borrow::Cow::Borrowed(terrain);
        };
        let mut bed = terrain.clone();
        for (i, h) in bed.heights.iter_mut().enumerate() {
            if cut[i] != NATURAL {
                // An isolated intermediate deck can sit below sea level.
                // Until a pool reaches it, clip the entire column away.
                if self.pools.get(i) == NATURAL {
                    *h = 0.;
                } else if self.shelf.as_ref().is_some_and(|s| s[i] != NATURAL) {
                    *h = metres(cut[i]);
                }
            }
        }
        std::borrow::Cow::Owned(bed)
    }
}

// The diagonal is the same one used for walking and clipping water.
pub(super) fn edges(i: usize) -> impl Iterator<Item = usize> {
    [(0, -1), (-1, 0), (1, 0), (0, 1), (-1, -1), (1, 1)]
        .into_iter()
        .filter_map(move |(dx, dy)| {
            let u = (i % SIDE).checked_add_signed(dx)?;
            let v = (i / SIDE).checked_add_signed(dy)?;
            (u < SIDE && v < SIDE).then_some(u + v * SIDE)
        })
}

pub(super) fn through_flow(ctx: PitRoomContext, i: usize) -> bool {
    let (owner, [x, y]) = living::water_owner(&ctx, point(i));
    let sample = drainage::survey(owner.seed, (owner.x, owner.y), x, y);
    sample.flow >= 0.25 || sample.sea >= 0.18
}

/// Each simulated surface rests on the first wettable floor, which
/// may be the roof of a lower drive. High dry bridges can still carry
/// a stream underneath. Two posts must share a vertical opening.
#[derive(Clone, Copy)]
struct FlowSpace {
    bed: f32,
    ceiling: f32,
    support: Option<f32>,
}

impl FlowSpace {
    fn contains(self, height: f32) -> bool {
        self.bed <= height && height < self.ceiling
    }

    fn connected(self, other: Self) -> bool {
        self.bed.max(other.bed) < self.ceiling.min(other.ceiling) - 0.001
    }

    fn limit(self) -> i16 {
        if self.ceiling.is_finite() {
            (mm(self.ceiling) - 1).min(0)
        } else {
            0
        }
    }
}

fn flow_space(cuts: &Excavation, original: &[f32], i: usize) -> FlowSpace {
    select_space(original[i], cuts.depth(i), cuts.gallery.rock(i), None)
}

/// Select the highest wettable floor unless an existing water measurement
/// identifies an occupied void beneath it. A recut can expose a new floor
/// without opening the slab over the old reservoir.
fn select_space(original: f32, depth: f32, rock: Rock, occupied: Option<f32>) -> FlowSpace {
    select_space_where(original, depth, rock, |space| {
        occupied.is_none_or(|h| space.contains(h))
    })
}

fn select_space_where(
    original: f32,
    depth: f32,
    rock: Rock,
    select: impl Fn(FlowSpace) -> bool,
) -> FlowSpace {
    let mut ceiling = f32::INFINITY;
    let mut first = None;
    if depth > 0. {
        for cap in rock.caps() {
            let (bottom, top) = cap.interval(original);
            if top < DryCuts::HIGH {
                let space = FlowSpace {
                    bed: top,
                    ceiling,
                    support: Some(bottom),
                };
                if select(space) {
                    return space;
                }
                first.get_or_insert(space);
            }
            ceiling = bottom;
        }
    }
    let deepest = FlowSpace {
        bed: original - depth,
        ceiling,
        support: None,
    };
    if select(deepest) {
        deepest
    } else {
        first.unwrap_or(deepest)
    }
}

#[cfg(test)]
fn connected(cuts: &Excavation, original: &[f32], i: usize, j: usize) -> bool {
    flow_space(cuts, original, i).connected(flow_space(cuts, original, j))
}

#[derive(Debug)]
struct Cell {
    post: usize,
    bed: i16,
    depth: i16,
    /// Highest visible head for the selected void. Water received while
    /// a remote payment was in flight can temporarily exceed this capacity.
    limit: i16,
    spring: bool,
    // An exposed connection to a large river or the sea. A natural
    // closed pond has no such source, even below the regional datum.
    // A bank above the tide is a barrier until the water overtops it.
    sill: i16,
}

impl Cell {
    fn head(&self) -> i16 {
        self.bed + self.depth
    }
    fn level(&self) -> i16 {
        if self.depth > 0 {
            self.head().min(self.limit)
        } else {
            DRY
        }
    }

    fn room(&self) -> i16 {
        (self.limit - self.head()).max(0)
    }

    fn pressure(&self) -> i16 {
        (self.head() - self.limit).max(0)
    }
}

#[derive(Default)]
pub struct Runoff {
    cells: Vec<Cell>,
    links: Vec<(usize, usize)>,
    moving: bool,
    tidal: bool,
    reverse: bool,
    packet: Vec<u8>,
    available: Vec<i16>,
    exchange: edge::Exchange,
}

impl Runoff {
    pub fn packet(&self) -> &[u8] {
        &self.packet
    }

    /// Posts where a moving front just crossed a depth threshold. The
    /// room owns ice, so report only the interior and never the halo.
    pub fn newly_wet<'a>(
        &'a self,
        previous: &'a Pools,
        depth: f32,
    ) -> impl Iterator<Item = ([f32; 2], f32)> + 'a {
        let threshold = mm(depth);
        self.cells.iter().filter_map(move |c| {
            if c.depth <= threshold {
                return None;
            }
            let old = previous.get(c.post);
            (old <= c.bed + threshold).then(|| (point(c.post), metres(c.head())))
        })
    }

    /// Initialise a bed after a blast, preserving the volume that was
    /// present just before it. Only fresh natural pond cells start with
    /// the old depth, even when a second charge lands during drawdown.
    pub fn recut(&mut self, room: &mut RoomMovement, level: impl Fn([f32; 2]) -> f32) {
        self.recut_at(room, level, 0);
    }

    /// Keep the time of the local water survey for a sleeping continuation
    /// of this pond. Synthetic surveys without a world clock use recut.
    pub fn recut_at(&mut self, room: &mut RoomMovement, level: impl Fn([f32; 2]) -> f32, ms: u64) {
        let Some(original) = &room.original else {
            return;
        };
        let ctx = room.context;
        self.rebuild(
            &room.excavation,
            original.samples(),
            &Pools::default(),
            level,
            |i| through_flow(ctx, i),
            (ctx, ms),
        );
        self.publish(&mut room.dry);
    }

    fn rebuild(
        &mut self,
        cuts: &Excavation,
        original: &[f32],
        saved: &Pools,
        level: impl Fn([f32; 2]) -> f32,
        river: impl Fn(usize) -> bool,
        (ctx, now): (PitRoomContext, u64),
    ) {
        if cuts.is_empty() && !self.exchange.has_ledger() {
            *self = Self::default();
            return;
        }
        let mut prior = vec![None; POSTS];
        for c in self.cells.drain(..) {
            prior[c.post] = Some((c.bed, c.depth));
        }
        let previous = Pools::unpack(&self.packet).unwrap_or_default();
        let mut hints = vec![None; POSTS];
        self.exchange.space_hints(&mut hints);
        let spaces = (0..POSTS)
            .map(|i| {
                let occupied = wet_head(saved.get(i))
                    .or_else(|| {
                        prior[i]
                            .filter(|&(_, depth)| depth > 0)
                            .map(|(bed, _)| bed_probe(bed))
                    })
                    .or_else(|| hints[i].map(bed_probe))
                    .or_else(|| prior[i].map(|(bed, _)| bed_probe(bed)))
                    .or_else(|| wet_head(previous.get(i)));
                select_space(original[i], cuts.depth(i), cuts.gallery.rock(i), occupied)
            })
            .collect::<Vec<_>>();
        self.links.clear();
        self.tidal = false;
        let mut visited = vec![false; POSTS];
        let mut queue = VecDeque::new();
        let mut slot = vec![usize::MAX; POSTS];
        let mut opened = vec![0; POSTS];
        let mut source = vec![None; POSTS];
        let mut is_source = |i: usize| {
            original[i] < DryCuts::HIGH
                && original[i] >= drainage::REEF_FLOOR
                && *source[i].get_or_insert_with(|| river(i))
        };
        // Open the known boundary lanes first so that a wholly dry
        // destination can receive liquid from a neighbouring room.
        let seeds = self
            .exchange
            .seeds(|i, j| edge::eligible(cuts, original, &spaces, i, j, &river))
            .map(|(i, ms)| (i, true, ms))
            // A natural continuation can keep its pool even when every
            // connection to the original excavation is interrupted.
            .chain(
                (0..POSTS)
                    .filter(|&i| prior[i].is_some() || saved.get(i) != NATURAL)
                    .map(|i| (i, true, now)),
            )
            .chain(cuts.posts().map(|(i, _, _)| (i, false, now)));
        for (seed, invited, ms) in seeds {
            if !edge::owned(seed) || visited[seed] || spaces[seed].bed >= DryCuts::HIGH {
                continue;
            }
            let start = self.cells.len();
            let mut active = invited;
            let mut tidal = false;
            // Resample the original field once for the whole invited patch.
            // Existing cells and restored depths always take precedence.
            let historical =
                (ms != 0 && ms < now).then(|| living::water_field(&ctx, ms as f64 * 0.001));
            visited[seed] = true;
            queue.push_back(seed);
            while let Some(i) = queue.pop_front() {
                if original[i] < drainage::REEF_FLOOR {
                    continue;
                }
                let before = mm(original[i]);
                let space = spaces[i];
                let bed = mm(space.bed);
                let depth = match saved.get(i) {
                    NATURAL => prior[i].map(|(_, depth)| depth).unwrap_or_else(|| {
                        let p = point(i);
                        let initial = historical
                            .as_ref()
                            .map_or_else(|| level(p), |f| f.at(living::uv(p)));
                        (mm(initial) - before).max(0)
                    }),
                    DRY => 0,
                    h => (h - bed).max(0),
                };
                let spring =
                    bed < mm(WATER_TABLE) && space.support.is_none() && !cuts.gallery.lined(i);
                let mut sill = if is_source(i) && space.ceiling > original[i] {
                    before
                } else {
                    NATURAL
                };
                for j in edges(i) {
                    if original[j] < drainage::REEF_FLOOR
                        || spaces[j].bed >= DryCuts::HIGH
                        || !space.connected(spaces[j])
                    {
                        continue;
                    }
                    if cuts.depth(j) == 0. && is_source(j) {
                        sill = sill.min(mm(original[j]));
                    } else if edge::owned(j) && !visited[j] {
                        visited[j] = true;
                        queue.push_back(j);
                    }
                }
                // An open cut on a room boundary can receive water later
                // without another geometry change. Keep its dry footprint.
                active |= sill != NATURAL
                    || spring
                    || depth > 0
                    || saved.get(i) != NATURAL
                    || edge::at_boundary(i) && cuts.depth(i) > 0.;
                tidal |= sill != NATURAL;
                slot[i] = self.cells.len();
                self.cells.push(Cell {
                    post: i,
                    bed,
                    depth,
                    limit: space.limit(),
                    spring,
                    sill,
                });
            }
            self.tidal |= tidal;
            if active && !tidal {
                for c in &self.cells[start..] {
                    opened[c.post] = ms;
                }
            }
            if !active {
                for cell in self.cells.drain(start..) {
                    slot[cell.post] = usize::MAX;
                }
            }
        }
        for (id, c) in self.cells.iter().enumerate() {
            for j in edges(c.post).filter(|&j| slot[j] < id && spaces[c.post].connected(spaces[j]))
            {
                self.links.push((id, slot[j]));
            }
        }
        self.exchange
            .bind(&slot, (cuts, original, &spaces), saved, river, |i| {
                opened[i]
            });
        self.moving = !self.cells.is_empty();
    }

    /// Resume the last sampled free surfaces, including dry cells of a
    /// pond that has drained elsewhere. Old snapshots start at natural depth.
    pub fn restore(
        &mut self,
        room: &mut RoomMovement,
        bytes: &[u8],
        counters: &[[u64; 4]],
        level: impl Fn([f32; 2]) -> f32,
    ) {
        self.restore_with_pressure(room, bytes, counters, &[], level);
    }

    /// A ceiling can temporarily hold more water than its visible free
    /// surface describes when an edge payment arrives after it has filled.
    /// Store that excess separately without changing the client packet.
    pub fn pressure(&self) -> Vec<[u16; 2]> {
        self.cells
            .iter()
            .filter_map(|c| {
                let pressure = c.pressure();
                (pressure > 0).then_some([c.post as u16, pressure as u16])
            })
            .collect()
    }

    pub fn restore_with_pressure(
        &mut self,
        room: &mut RoomMovement,
        bytes: &[u8],
        counters: &[[u64; 4]],
        pressure: &[[u16; 2]],
        level: impl Fn([f32; 2]) -> f32,
    ) {
        self.load_counters(counters);
        let Some(original) = room.original.as_ref().or_else(|| room.ground.terrain()) else {
            return;
        };
        let pools = Pools::unpack(bytes).unwrap_or_default();
        let ctx = room.context;
        // Restore before discarding inactive basins. At low tide the same
        // natural pond could be entirely dry if initialised from scratch.
        self.rebuild(
            &room.excavation,
            original.samples(),
            &pools,
            level,
            |i| through_flow(ctx, i),
            (ctx, 0),
        );
        if !pressure.is_empty() {
            let mut excess = vec![0; POSTS];
            for &[post, depth] in pressure {
                if let Some(v) = excess.get_mut(usize::from(post)) {
                    if depth <= edge::MAX_PRESSURE as u16 {
                        *v = depth as i16;
                    }
                }
            }
            for c in &mut self.cells {
                if c.room() == 0 {
                    c.depth = c.depth.checked_add(excess[c.post]).unwrap_or(c.depth);
                }
            }
        }
        self.publish(&mut room.dry);
    }

    fn publish(&mut self, dry: &mut DryCuts) {
        let pools = if self.cells.is_empty() {
            Pools::default()
        } else {
            let mut levels = vec![NATURAL; POSTS];
            for c in &self.cells {
                levels[c.post] = c.level();
            }
            self.exchange.mirror(&mut levels);
            Pools(Some(levels.into()))
        };
        self.packet = pools.pack();
        dry.set_pools(pools);
    }

    /// One 100 ms step. Limit discharge on every edge and inject water
    /// only at an actual source. A dry edge cannot relay a wave it has
    /// only just received. Reverse the sweep to cancel grid-order bias.
    pub fn advance(&mut self, room: &mut RoomMovement, level: impl Fn([f32; 2]) -> f32) -> bool {
        if !self.advance_cells(level) {
            return false;
        }
        self.publish(&mut room.dry);
        true
    }

    fn advance_cells(&mut self, level: impl Fn([f32; 2]) -> f32) -> bool {
        if !self.moving && !self.tidal {
            return false;
        }
        let mut moving = false;
        for c in &mut self.cells {
            if c.sill != NATURAL {
                let stage = mm(level(point(c.post)));
                let sill = c.sill.max(c.bed);
                let delta = (stage.max(sill) - c.head().max(sill))
                    .clamp(-38, 38)
                    .min(c.room());
                c.depth += delta;
                moving |= delta != 0;
            }
            if c.spring {
                let inflow = (mm(WATER_TABLE) - c.head()).clamp(0, 6).min(c.room());
                c.depth += inflow;
                moving |= inflow > 0;
            }
        }
        if !moving && !self.moving {
            return false;
        }
        let available = &mut self.available;
        available.clear();
        available.extend(self.cells.iter().map(|c| c.depth));
        for k in 0..self.links.len() {
            let (a, b) = self.links[if self.reverse {
                self.links.len() - 1 - k
            } else {
                k
            }];
            let diff = self.cells[a].head() - self.cells[b].head();
            if diff.abs() <= 1 {
                continue;
            }
            let (from, to) = if diff > 0 { (a, b) } else { (b, a) };
            let flux = (diff.abs() / 3)
                .clamp(1, 52)
                .min(available[from])
                .min(self.cells[to].room());
            if flux == 0 {
                continue;
            }
            available[from] -= flux;
            self.cells[from].depth -= flux;
            self.cells[to].depth += flux;
            moving = true;
        }
        moving |= self.exchange.drain(&mut self.cells, available);
        self.reverse = !self.reverse;
        self.moving = moving;
        moving
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const C: usize = POSTS / 2;
    const SYNTHETIC: (PitRoomContext, u64) = (
        PitRoomContext {
            seed: DEFAULT_SEED,
            x: 0,
            y: 0,
        },
        0,
    );
    fn flat() -> Excavation {
        Excavation {
            empty: vec![0; POSTS],
            ..Default::default()
        }
    }

    fn amount(w: &Runoff) -> i32 {
        w.cells.iter().map(|c| i32::from(c.depth)).sum()
    }

    fn stage(_: [f32; 2]) -> f32 {
        -0.48
    }

    #[test]
    fn a_seeded_pond_drains_into_an_impact_and_retains_its_water_through_sleep() {
        let ctx = PitRoomContext {
            x: 0,
            y: 0,
            seed: DEFAULT_SEED,
        };
        let mut room = RoomMovement::new(ctx);
        let at = [11.5, -18.];
        let ground = room.terrain().surface(at[0], at[1]).unwrap().0;
        assert!(ground < BASIN.level());
        assert!(room.excavate([at[0], at[1], ground]));
        let mut water = Runoff::default();
        water.recut(&mut room, stage);
        assert!(!water.tidal);
        let initial = amount(&water);
        assert!(initial > 20_000);
        // The far shore sits on a protected wall footing. The crater
        // opens on the near side, where there is room to cut it.
        let floor = water.cells.iter().min_by_key(|c| c.bed).unwrap();
        let low = point(floor.post);
        let fresh = room.dry.level(low, BASIN.level());
        assert!(fresh < BASIN.level() - 1.);
        assert!(floor.depth <= 200);
        assert!((room.dry.level(at, BASIN.level()) - BASIN.level()).abs() < 0.001);
        for _ in 0..5 {
            assert!(water.advance(&mut room, stage));
        }
        let mut next = RoomMovement::new(ctx);
        next.set_cuts(Excavation::unpack(&room.cuts().pack()).unwrap());
        let mut resumed = Runoff::default();
        resumed.restore(&mut next, water.packet(), &water.counters(), |_| -0.85);
        assert_eq!(resumed.packet(), water.packet());
        for _ in 0..600 {
            if !resumed.advance_cells(|_| -0.25) {
                break;
            }
            assert_eq!(amount(&resumed), initial);
        }
        assert!(!resumed.moving);
        resumed.publish(&mut next.dry);
        assert!(
            next.dry.contains(at),
            "the former shoreline should be exposed"
        );
        let settled = next.dry.level(low, BASIN.level());
        assert!(
            settled > fresh + 0.1 && settled < BASIN.level() - 0.25,
            "{fresh} {settled}"
        );
    }

    #[test]
    fn a_pond_stays_on_its_roof_until_the_slab_breaks() {
        let mut original = vec![0.; POSTS];
        original[C] = -1.28;
        let mut cuts = flat();
        // A low passage continues underneath an undisturbed pond.
        for (i, cap, depth) in [(C, 25, 50), (C + 1, 32, 62)] {
            cuts.empty[i] = depth;
            cuts.gallery.set(i, Column::bore(cap, depth).rock);
        }
        let mut water = Runoff::default();
        water.rebuild(
            &cuts,
            &original,
            &Pools::default(),
            stage,
            |_| false,
            SYNTHETIC,
        );
        let mut dry = DryCuts::survey(&cuts, &original);
        water.publish(&mut dry);
        assert_eq!(amount(&water), 800);
        assert_eq!(water.cells.len(), 1);
        assert!(!water.advance_cells(stage));
        assert_eq!(mm(dry.level_at_feet(point(C), -1.28, -0.9)), -480);
        let floor = original[C] - cuts.depth(C);
        assert!(dry.level_at_feet(point(C), floor, -0.9) < BEDROCK);
        assert!(!connected(&cuts, &original, C, C + 1));
        let mut terrain = RoomTerrain {
            min_x: -22.,
            min_y: -22.,
            cell: TERRAIN_CELL,
            nx: SIDE as u16,
            ny: SIDE as u16,
            heights: original.clone(),
        };
        terrain.heights[C] -= cuts.depth(C);
        let sealed = DryCuts::survey(&cuts, &original);
        assert!(sealed.sealed(C));
        assert_eq!(sealed.water_bed(&terrain).heights[C], 0.);
        assert_eq!(mm(dry.water_bed(&terrain).heights[C]), -1280);
        let shelves = dry.shelf_layers(&terrain.heights);
        assert_eq!(&shelves[2 * C..2 * C + 2], &[25, 50]);

        let packet = Pools::unpack(water.packet()).unwrap();
        let mut resumed = Runoff::default();
        resumed.rebuild(&cuts, &original, &packet, |_| -0.9, |_| false, SYNTHETIC);
        assert_eq!(amount(&resumed), 800);
        cuts.gallery.set(C, Rock::default());
        resumed.rebuild(
            &cuts,
            &original,
            &Pools::default(),
            |_| -0.9,
            |_| false,
            SYNTHETIC,
        );
        assert!(connected(&cuts, &original, C, C + 1));
        assert!(resumed.advance_cells(stage));
        assert!(resumed.cells.iter().any(|c| c.post == C + 1 && c.depth > 0));
        assert_eq!(amount(&resumed), 800);
    }

    #[test]
    fn eroding_an_intact_cap_keeps_an_occupied_lower_pool_and_its_pressure() {
        let original = vec![0.; POSTS];
        let mut cuts = flat();
        cuts.empty[C] = 50;
        let cap = |top| Rock {
            slabs: (1u128 << 20) - (1u128 << top),
            lined: true,
        };
        cuts.gallery.set(C, cap(2));
        let mut levels = vec![NATURAL; POSTS];
        levels[C] = -2100;
        let saved = Pools(Some(levels.into()));
        let mut water = Runoff::default();
        water.rebuild(&cuts, &original, &saved, stage, |_| false, SYNTHETIC);
        assert_eq!(amount(&water), 2900);
        assert_eq!(water.cells[0].bed, -5000);

        // Erode the top below HIGH, but leave the bottom of the slab and
        // the existing lower pool in place.
        cuts.gallery.set(C, cap(17));
        assert_eq!(mm(flow_space(&cuts, &original, C).bed), -1700);
        water.rebuild(
            &cuts,
            &original,
            &Pools::default(),
            stage,
            |_| false,
            SYNTHETIC,
        );
        assert_eq!(amount(&water), 2900);
        assert_eq!(water.cells[0].bed, -5000);
        let mut dry = DryCuts::survey(&cuts, &original);
        water.publish(&mut dry);
        assert_eq!(dry.level_at_feet(point(C), -5., -0.48), -2.1);
        assert!(!dry.below_pool(point(C), -5.));
        assert_eq!(Pools::unpack(water.packet()).unwrap(), *dry.pools());

        // Fill the lower cell to its ceiling from an open adjacent cut.
        cuts.empty[C + 1] = 40;
        let mut levels = vec![NATURAL; POSTS];
        levels[C] = -2100;
        levels[C + 1] = -500;
        water.rebuild(
            &cuts,
            &original,
            &Pools(Some(levels.into())),
            stage,
            |_| false,
            SYNTHETIC,
        );
        let total = amount(&water);
        for _ in 0..120 {
            water.advance_cells(stage);
            assert_eq!(amount(&water), total);
        }
        let lower = water.cells.iter_mut().find(|c| c.post == C).unwrap();
        assert_eq!(lower.level(), -2001);
        assert_eq!(lower.pressure(), 0);

        // A payment already debited by a peer must still be accounted
        // for if it arrives after the recipient has become full.
        lower.depth += 52;
        water.publish(&mut dry);
        assert_eq!(water.pressure(), vec![[C as u16, 52]]);
        let mut room = RoomMovement::new(SYNTHETIC.0);
        room.original = Some(Heightfield::from_samples(
            [-22., -22.],
            TERRAIN_CELL,
            SIDE,
            SIDE,
            original.clone(),
        ));
        room.excavation = cuts.clone();
        room.dry = DryCuts::survey(&room.excavation, &original);
        let mut resumed = Runoff::default();
        resumed.restore_with_pressure(
            &mut room,
            water.packet(),
            &water.counters(),
            &water.pressure(),
            stage,
        );
        assert_eq!(resumed.pressure(), water.pressure());
        assert_eq!(amount(&resumed), total + 52);
        assert_eq!(resumed.packet(), water.packet());

        // Removing the slab opens the space, allowing the excess to
        // become ordinary water without a change in total volume.
        room.excavation.gallery.set(C, Rock::default());
        resumed.recut(&mut room, stage);
        assert!(resumed.pressure().is_empty());
        assert_eq!(amount(&resumed), total + 52);
    }

    fn split_pond() -> (RoomMovement, RoomMovement, usize, usize) {
        let mut west = RoomMovement::new(PitRoomContext {
            x: 3,
            y: 0,
            seed: DEFAULT_SEED,
        });
        let mut east = RoomMovement::new(PitRoomContext {
            x: 4,
            ..west.context
        });
        let start = (PASSAGE / TERRAIN_CELL) as usize;
        let mut banks = vec![0.; POSTS];
        // Find a lane clear of the procedural river. The artificial bed
        // spans the exact half-open boundary used by both authorities.
        let i = (10..SIDE - 10)
            .map(|y| SIDE * y + start)
            .find(|&i| (i - 5..=i + 4).all(|k| !through_flow(east.context, k)))
            .unwrap();
        let j = i + (ROOM_SIZE / TERRAIN_CELL) as usize - 1;
        banks[j - 3..=j + 1].fill(-1.28);
        let field =
            |samples| Heightfield::from_samples([-22., -22.], TERRAIN_CELL, SIDE, SIDE, samples);
        west.original = Some(field(banks));
        let mut bed = vec![0.; POSTS];
        bed[i - 1..=i].fill(-1.28);
        east.original = Some(field(bed));
        east.excavation = flat();
        east.excavation.empty[i] = 9;
        east.excavation.empty[i + 1..=i + 4].fill(16);
        (west, east, i, j)
    }

    #[test]
    fn a_sleeping_continuation_of_a_pond_uses_the_original_water_survey() {
        let (mut west, mut east, _, j) = split_pond();
        let (mut a, mut b) = (Runoff::default(), Runoff::default());
        let opened = 1_798_012_618_000;
        let east_level = living::water_field(&east.context, opened as f64 * 0.001);
        let west_level = living::water_field(&west.context, opened as f64 * 0.001);
        b.recut_at(&mut east, |p| east_level.at(living::uv(p)), opened);
        let sent = opened + 600_000;
        let offers = b.offers(sent).pop().unwrap().1;
        assert_eq!(offers[0].opened_ms, opened);
        assert!(a.receive(&mut west, (1, 0), sent, &offers, |_| -1.28));
        let initial: i32 = (j - 3..=j)
            .map(|k| i32::from(mm(west_level.at(living::uv(point(k)))) + 1280))
            .sum();
        assert!(initial > 0);
        assert_eq!(amount(&a), initial);
        assert_eq!(a.counters()[0][3], opened);
    }

    #[test]
    fn a_split_pond_counts_each_post_once_through_loss_reordering_and_sleep() {
        let (mut west, mut east, i, j) = split_pond();
        let (mut a, mut b) = (Runoff::default(), Runoff::default());
        b.recut(&mut east, stage);
        assert!(!b.tidal);
        let first = b.offers(1).pop().unwrap().1;
        assert!(a.receive(&mut west, (1, 0), 1, &first, stage));
        assert!(!a.tidal);
        assert_eq!((a.cells.len(), b.cells.len()), (4, 5));
        assert_eq!(amount(&a) + amount(&b), 4000);
        let mut lost = None;
        for k in 1..=220 {
            let now = k * 100;
            a.advance(&mut west, stage);
            b.advance(&mut east, stage);
            for (_, msg) in a.offers(now) {
                if lost.is_none() && msg[0].sent > 0 {
                    lost = Some(msg);
                    // The first transfer is in flight when the room sleeps.
                    let mut resumed = Runoff::default();
                    resumed.restore(&mut west, a.packet(), &a.counters(), stage);
                    a = resumed;
                } else {
                    b.receive(&mut east, (-1, 0), now, &msg, stage);
                    assert!(!b.receive(&mut east, (-1, 0), now, &msg, stage));
                }
            }
            for (_, msg) in b.offers(now) {
                a.receive(&mut west, (1, 0), now, &msg, stage);
            }
            if k == 35 {
                assert!(!b.receive(&mut east, (-1, 0), 2, lost.as_ref().unwrap(), stage));
            }
            let [_, aw, ae, _] = a.counters()[0];
            let [_, be, bw, _] = b.counters()[0];
            let transit = (aw - bw) + (be - ae);
            assert_eq!(i64::from(amount(&a) + amount(&b)) + transit as i64, 4000);
        }
        assert!(lost.is_some());
        assert!(a.cells.iter().all(|c| c.head() < -980));
        assert!(amount(&b) > 2800);
        assert_eq!(amount(&a) + amount(&b), 4000);
        assert_eq!(west.dry.pools.get(j + 1), east.dry.pools.get(i));
        assert_eq!(east.dry.pools.get(i - 1), west.dry.pools.get(j));
    }

    #[test]
    fn widening_a_closed_pond_lowers_its_surface_and_conserves_every_litre() {
        let mut cuts = flat();
        let mut original = vec![0.; POSTS];
        original[C..C + 5].fill(-1.28);
        let mut w = Runoff::default();
        cuts.empty[C] = 4;
        w.rebuild(
            &cuts,
            &original,
            &Pools::default(),
            stage,
            |_| false,
            SYNTHETIC,
        );
        // Five quarter-square-metre columns of 80 cm, one cubic metre.
        assert_eq!(amount(&w), 4000);
        for k in 0..180 {
            if k == 4 {
                cuts.empty[C + 5..C + 10].fill(12);
                w.rebuild(
                    &cuts,
                    &original,
                    &Pools::default(),
                    stage,
                    |_| false,
                    SYNTHETIC,
                );
            }
            if k == 11 {
                cuts.empty[C + 7] = 16;
                // The regional tide rises while the pond is settling.
                w.rebuild(
                    &cuts,
                    &original,
                    &Pools::default(),
                    |_| -0.25,
                    |_| false,
                    SYNTHETIC,
                );
            }
            w.advance_cells(|_| -0.25);
            assert_eq!(amount(&w), 4000);
        }
        assert_eq!(w.cells.len(), 10);
        assert!(!w.moving);
        for c in &w.cells {
            assert!((c.head() + 920).abs() <= 6, "{c:?}");
        }
    }

    #[test]
    fn a_breach_advances_one_edge_at_a_time_and_the_sea_eventually_replenishes_it() {
        let mut cuts = flat();
        cuts.empty[C..C + 9].fill(16);
        let mut original = vec![0.; POSTS];
        original[C - 1] = -1.;
        let mut w = Runoff::default();
        w.rebuild(
            &cuts,
            &original,
            &Pools::default(),
            stage,
            |i| i == C - 1,
            SYNTHETIC,
        );
        assert_eq!(amount(&w), 0);
        let mut dry = DryCuts::survey(&cuts, &original);
        for n in 0..500 {
            w.advance_cells(stage);
            if n < 6 {
                assert_eq!(w.cells.last().unwrap().depth, 0);
                assert!(amount(&w) <= 38 * (n + 1));
            }
        }
        w.publish(&mut dry);
        for c in &w.cells {
            assert!((c.head() + 480).abs() < 10, "{c:?}");
            assert!((dry.level(point(c.post), -0.3) + 0.48).abs() < 0.01);
        }
        assert_eq!(&Pools::unpack(w.packet()).unwrap(), dry.pools());
    }

    #[test]
    fn an_exposed_sill_stops_inflow_until_the_river_rises_over_it() {
        let mut cuts = flat();
        cuts.empty[C] = 18;
        let mut original = vec![0.; POSTS];
        original[C - 1] = -0.36;
        let mut w = Runoff::default();
        w.rebuild(
            &cuts,
            &original,
            &Pools::default(),
            stage,
            |i| i == C - 1,
            SYNTHETIC,
        );
        for _ in 0..30 {
            w.advance_cells(stage);
        }
        assert_eq!(amount(&w), 0);
        assert!(w.advance_cells(|_| -0.32));
        assert_eq!(amount(&w), 38);
        w.advance_cells(stage);
        assert_eq!(
            amount(&w),
            38,
            "water below the sill cannot drain backwards"
        );
    }

    #[test]
    fn groundwater_seepage_stops_at_its_own_head_and_does_not_flood_the_whole_cut() {
        let mut cuts = flat();
        cuts.empty[C..C + 3].copy_from_slice(&[82, 77, 65]);
        cuts.empty[C + 10] = 91;
        cuts.gallery.set(C + 10, Column::bore(65, 91).rock);
        let original = vec![0.; POSTS];
        let mut w = Runoff::default();
        w.rebuild(
            &cuts,
            &original,
            &Pools::default(),
            stage,
            |_| false,
            SYNTHETIC,
        );
        assert_eq!(amount(&w), 0);
        for _ in 0..10 {
            w.advance_cells(stage);
        }
        assert!((50..=120).contains(&amount(&w)));
        for _ in 0..150 {
            w.advance_cells(stage);
        }
        let mut dry = DryCuts::survey(&cuts, &original);
        w.publish(&mut dry);
        for i in [C, C + 1] {
            assert!((dry.level(point(i), -0.3) - WATER_TABLE).abs() < 0.002);
        }
        for i in [C + 2, C + 10] {
            assert!(dry.contains(point(i)));
        }
        assert_eq!(amount(&w), 900);
    }

    #[test]
    fn water_reports_are_bounded_and_cannot_duplicate_posts() {
        for b in [
            vec![1],
            vec![0, 0, 0],
            vec![0, 0, 1, 1, 0],
            vec![0, 0, 2, 255, 255],
            vec![255, 255, 1, 255, 255],
            vec![0, 0, 1, 255, 255, 0, 0, 1, 255, 255],
        ] {
            assert!(Pools::unpack(&b).is_none());
        }
    }
}
