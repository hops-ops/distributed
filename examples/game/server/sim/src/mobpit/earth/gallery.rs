//! A directional blast compacts the floor as it cuts. Stone left above
//! the cut spans a short gap if it has a load path into a solid bank.
//! All measurements are in the original post's tenth-metre layers.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

// Reserve extra space for the head and shoulders on descending ground.
// Old saves can still have the minimum clearance above.
const HEADROOM: u8 = 21;
const REACH: f32 = 7.5;
const RUN: f32 = 5.7;
// A steeper grade can become unwalkable after rounding both axes to
// tenth-metre layers on the half-metre grid.
const MAX_GRADE: f32 = 0.72;
const WIDTH: f32 = 1.65;
const SPAN: u8 = 5;

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Gallery(BTreeMap<u16, Rock>);

impl Gallery {
    pub(super) fn rock(&self, i: usize) -> Rock {
        self.0.get(&(i as u16)).copied().unwrap_or_default()
    }

    pub(super) fn set(&mut self, i: usize, rock: Rock) {
        if rock == Rock::default() {
            self.0.remove(&(i as u16));
        } else {
            self.0.insert(i as u16, rock);
        }
    }

    pub(super) fn has_roofs(&self) -> bool {
        self.0.values().any(|r| r.solid())
    }

    pub(super) fn lined(&self, i: usize) -> bool {
        self.rock(i).lined
    }

    // Erode the struck face of each intersected span. A surface charge
    // can break a thin arch but should leave metres of overburden intact.
    pub(super) fn blast(
        &mut self,
        base: &[f32],
        empty: &[u8],
        [x, y, z]: [f32; 3],
        radius: f32,
        depth: f32,
    ) -> bool {
        let mut changed = false;
        self.0.retain(|&k, rock| {
            let i = k as usize;
            let [u, v] = point(i);
            let span = 1. - ((u - x).powi(2) + (v - y).powi(2)) / radius.powi(2);
            if span <= 0. {
                return true;
            }
            let reach = span.sqrt() * depth;
            let prior = *rock;
            for mut cap in prior.caps() {
                let (bottom, top) = cap.interval(base[i]);
                if z + reach <= bottom || z - reach >= top {
                    continue;
                }
                rock.slabs &= !cap.mask();
                if z >= (bottom + top) * 0.5 {
                    cap.top = ((base[i] - z + reach) / LAYER).ceil() as u8;
                } else {
                    cap.bottom = ((base[i] - z - reach) / LAYER).floor() as u8;
                }
                if cap.bottom.saturating_sub(cap.top) >= 2 {
                    rock.slabs |= cap.mask();
                }
            }
            let floor = base[i] - f32::from(empty[i]) * LAYER;
            if (floor - z).abs() < reach {
                rock.lined = false;
            }
            changed |= prior != *rock;
            *rock != Rock::default()
        });
        changed
    }

    // Track each span's path into the bank independently. A supported
    // road overhead does not prop up a floating deck in the next storey.
    pub(super) fn settle(&mut self, base: &[f32], empty: &[u8]) {
        if !self.has_roofs() {
            return;
        }
        let floor = |i: usize| base[i] - f32::from(empty[i]) * LAYER;
        let mut stable = BTreeMap::<u16, u128>::new();
        let mut queue = VecDeque::new();
        for (&k, stone) in &self.0 {
            let i = k as usize;
            for cap in stone.caps() {
                let (bottom, _) = cap.interval(base[i]);
                // The last row is supported and edited by the other room.
                if border::outside(i) || neighbours(i).into_iter().any(|j| floor(j) > bottom + 0.04)
                {
                    *stable.entry(k).or_default() |= cap.mask();
                    queue.push_back((i, cap, 1));
                }
            }
        }
        while let Some((i, cap, distance)) = queue.pop_front() {
            if distance >= SPAN {
                continue;
            }
            let (a, b) = cap.interval(base[i]);
            for j in adjacent(i) {
                for next in self.rock(j).caps() {
                    let (c, d) = next.interval(base[j]);
                    if b.min(d) > a.max(c) + 0.04 {
                        let mask = stable.entry(j as u16).or_default();
                        if *mask & next.mask() == 0 {
                            *mask |= next.mask();
                            queue.push_back((j, next, distance + 1));
                        }
                    }
                }
            }
        }
        self.0.retain(|k, rock| {
            rock.slabs &= stable.get(k).copied().unwrap_or_default();
            *rock != Rock::default()
        });
    }
}

fn adjacent(i: usize) -> impl Iterator<Item = usize> {
    let x = i % SIDE;
    let y = i / SIDE;
    (y.saturating_sub(1)..=(y + 1).min(SIDE - 1)).flat_map(move |v| {
        (x.saturating_sub(1)..=(x + 1).min(SIDE - 1)).filter_map(move |u| {
            let j = v * SIDE + u;
            (j != i).then_some(j)
        })
    })
}

/// A piece of retained earth extending one cell from its lower XY corner.
/// The renderer and the collider builder use exactly the same intervals.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Roof {
    /// Lower left post in the full terrain survey, including the room overlap.
    pub post: usize,
    pub corner: [f32; 2],
    pub top: f32,
    pub base: f32,
    /// Soil missing from the exposed upper face.
    pub depth: f32,
}

impl Excavation {
    pub fn has_gallery(&self) -> bool {
        !self.gallery.0.is_empty()
    }

    /// Positions whose excavated geometry or drainage changed. A blast can
    /// open the roof or break a seal while leaving the floor at the same depth.
    /// Restoring intact ground also reports the former post, exactly once.
    pub fn changed_posts<'a>(&'a self, old: &'a Self) -> impl Iterator<Item = [f32; 2]> + 'a {
        let column = |cuts: &Self, i: usize| {
            cuts.empty
                .get(i)
                .filter(|&&d| d != 0)
                .map(|_| cuts.column(i))
        };
        (0..self.empty.len().max(old.empty.len()))
            .filter(move |&i| column(self, i) != column(old, i))
            .map(point)
    }

    /// A tunnel can leave the roadbed intact across the join to a bank.
    pub(super) fn intact_top(&self, i: usize) -> bool {
        self.surface_layers(i) == 0
    }

    pub(super) fn surface_layers(&self, i: usize) -> u8 {
        let bed = self.empty[i];
        if bed == 0 {
            return 0;
        }
        self.gallery
            .rock(i)
            .caps()
            .next()
            .map_or(bed, |cap| cap.top)
    }

    /// Roots at a post also depend on the four surrounding quads.
    pub fn keeps_surface(&self, i: usize) -> bool {
        if !self.has_gallery() || i >= POSTS || border::outside(i) {
            return false;
        }
        [i - SIDE, i, i + SIDE]
            .into_iter()
            .all(|k| (k - 1..=k + 1).all(|j| self.intact_top(j)))
    }

    /// Fit slabs to the terrain quads, reaching all the way to the
    /// undisturbed shoulders. No overlap or half-cell gap at the wall.
    pub fn roofs(&self, bed: &[f32]) -> Vec<Roof> {
        if !self.has_gallery() || bed.len() != POSTS {
            return Vec::new();
        }
        let mut cells = BTreeSet::new();
        for (&key, rock) in &self.gallery.0 {
            if rock.solid() {
                let i = key as usize;
                for u in (i % SIDE).saturating_sub(1)..=(i % SIDE).min(SIDE - 2) {
                    for v in (i / SIDE).saturating_sub(1)..=(i / SIDE).min(SIDE - 2) {
                        cells.insert(u + v * SIDE);
                    }
                }
            }
        }
        cells.into_iter().flat_map(|i| self.spans(i, bed)).collect()
    }

    /// Topmost exposed surface for foliage and snow.
    pub fn roof_at(&self, bed: &[f32], p: [f32; 2]) -> Option<Roof> {
        self.roofs_at(bed, p).next()
    }

    /// All spans from sky to bed, with the same quads as collision. Camera
    /// sweeps and contact queries do not need to allocate a mesh.
    pub fn roofs_at<'a>(
        &'a self,
        bed: &'a [f32],
        [x, y]: [f32; 2],
    ) -> impl Iterator<Item = Roof> + 'a {
        let cell = (self.has_gallery() && bed.len() == POSTS)
            .then(|| self.corners(x, y))
            .flatten();
        cell.into_iter().flat_map(move |[i, ..]| self.spans(i, bed))
    }

    // Intersect the four stacks from above. The highest remaining
    // underside is the only possible ceiling of the next common span.
    // A bare bank counts as solid all the way down from its surface.
    fn spans<'a>(&'a self, i: usize, bed: &'a [f32]) -> impl Iterator<Item = Roof> + 'a {
        let quad = [i, i + 1, i + SIDE, i + SIDE + 1];
        let mut stone = quad.map(|j| self.gallery.rock(j));
        let mut exposed = true;
        std::iter::from_fn(move || {
            loop {
                let mut base = f32::NEG_INFINITY;
                let mut bank = f32::INFINITY;
                let mut top = 0.;
                let mut depth = 0.;
                let mut floors = [f32::NEG_INFINITY; 4];
                for (k, &j) in quad.iter().enumerate() {
                    if let Some(cap) = stone[k].caps().next() {
                        let (lo, hi) = cap.interval(bed[j] + self.depth(j));
                        floors[k] = lo;
                        bank = bank.min(hi);
                        base = base.max(lo);
                        top += hi;
                        depth += f32::from(cap.top) * LAYER;
                    } else {
                        bank = bank.min(bed[j]);
                        top += bed[j];
                        depth += self.depth(j);
                    }
                }
                if !base.is_finite() {
                    return None;
                }
                for (k, lo) in floors.into_iter().enumerate() {
                    if lo == base {
                        let cap = stone[k].caps().next().unwrap();
                        stone[k].slabs &= !cap.mask();
                    }
                }
                top *= 0.25;
                if top.min(bank) > base + 0.04 {
                    // Keep the averaged exposed surface on slopes. A lower
                    // span must stay within the common solid interval, even
                    // if the adjoining bank has rock extending far above it.
                    if !exposed {
                        top = top.min(bank);
                    }
                    exposed = false;
                    return Some(Roof {
                        post: i,
                        corner: point(i),
                        top,
                        base,
                        depth: depth * 0.25,
                    });
                }
            }
        })
    }

    pub(in crate::mobpit) fn install_roofs(&self, ground: &mut Colliders) {
        if self.gallery.0.is_empty() {
            return;
        }
        let Some(bed) = ground.terrain() else { return };
        for Roof {
            corner, top, base, ..
        } in self.roofs(bed.samples())
        {
            let end = corner.map(|v| v + TERRAIN_CELL);
            ground.push_with_base(Collider::aabb(corner, end, top).on_layers(LAYER_SOIL), base);
        }
    }
}

/// Resolved on the host before damage so the original cover still counts.
pub struct Bore {
    pub at: [f32; 3],
    pub cuts: Excavation,
}

fn nearest([x, y]: [f32; 2]) -> Option<usize> {
    let [u, v] = [x, y].map(|a| ((a + arena::HALF + PASSAGE) / TERRAIN_CELL).round() as isize);
    let inside = |v| (0..SIDE as isize).contains(&v);
    (inside(u) && inside(v)).then(|| u as usize + v as usize * SIDE)
}

// A cut can only remove material. Where it crosses a lower floor, the
// new route has to meet that floor, including on the inside of a bend.
fn drive_profile(
    bed: &Heightfield,
    cuts: &Excavation,
    [x, y, z]: [f32; 3],
    [dx, dy]: [f32; 2],
    mut grade: f32,
    aimed: bool,
) -> impl Fn(f32) -> f32 {
    // Include the posts supporting both sides of the walking capsule,
    // not just the triangle under its centre.
    let margin = arena::PLAYER_RADIUS + TERRAIN_CELL * std::f32::consts::FRAC_1_SQRT_2;
    let mut anchors = cuts
        .posts()
        .filter_map(|(i, [u, v], _)| {
            let along = (u - x) * dx + (v - y) * dy;
            let across = ((v - y) * dx - (u - x) * dy).abs();
            ((0.0..REACH - TERRAIN_CELL).contains(&along) && across <= margin)
                .then(|| (along, bed.samples()[i]))
        })
        .collect::<Vec<_>>();
    // At full upward aim, try to reach daylight on a rising bank.
    // Account for the run already taken up by the previous drive.
    if grade >= 0.49 {
        let rim = bed
            .height_at([x + dx * REACH, y + dy * REACH])
            .map_or(z, |g| g.0);
        for &(q, level) in &anchors {
            grade = grade.max(((rim - level) / (REACH - q)).min(MAX_GRADE));
        }
    }
    let start = if grade > 0. {
        anchors
            .iter()
            .fold(z, |h, &(q, level)| h.min(level.max(z) - q * grade))
    } else {
        z
    };
    // Blend shallow dips on the way back up. A separate storey under
    // an intact roof must not pull a surface charge into the ground.
    anchors.retain(|&(_, level)| level < z - LAYER * 0.5 && level > z - TALL);
    move |q| {
        let target = start + grade * q.clamp(0., if aimed { REACH } else { RUN });
        let target = if grade > 0. { target.max(z) } else { target };
        anchors.iter().fold(target, |h, &(d, level)| {
            h.min(level + MAX_GRADE * (q - d).abs())
        })
    }
}

impl Excavation {
    // A switchback may cut across the entrance ramp. Work outwards
    // from that junction only along the existing lined floor, leaving
    // the banks, surface and untouched passages alone.
    fn blend_junction(
        &mut self,
        previous: &Gallery,
        base: &[f32],
        mut queue: VecDeque<usize>,
        mut pinned: impl FnMut(usize) -> bool,
    ) {
        while let Some(i) = queue.pop_front() {
            let limit = base[i] - self.depth(i) + MAX_GRADE * TERRAIN_CELL;
            for j in neighbours(i) {
                let above = base[j] - self.depth(j) - limit;
                if !previous.lined(j) || above <= 0.001 || above > TALL || pinned(j) {
                    continue;
                }
                let depth = (((base[j] - limit) / LAYER).ceil() as u8).min(LAYERS);
                if self.empty[j] < depth {
                    self.empty[j] = depth;
                    queue.push_back(j);
                }
            }
        }
    }
}

impl RoomMovement {
    /// Orbit digs an entrance ramp, then levels off. In first person the
    /// crosshair also controls grade, for side drives and uphill exits.
    pub fn plan_bore(
        &self,
        foot: [f32; 3],
        dir: [f32; 3],
        aimed: bool,
        solids: &Colliders,
    ) -> Option<Bore> {
        if !border::mutable(self.context)
            || self.layout.pattern == CAVERN
            || !foot.into_iter().chain(dir).all(f32::is_finite)
        {
            return None;
        }
        let [x, y, z] = foot;
        let length = dir[0].hypot(dir[1]);
        let bed = self.ground.terrain()?;
        let field = self.original.as_ref().unwrap_or(bed);
        let base = field.samples();
        if length < 0.02 || field.size() != (SIDE, SIDE) || border::outside(nearest([x, y])?) {
            return None;
        }
        let at = self
            .ground
            .ground_below([x, y], z + STONE_STEP, LAYER_FLOOR | LAYER_SOIL)?;
        if (at.height - z).abs() > 0.12
            || (z < DryCuts::HIGH && !self.dry.contains([x, y]) && !self.dry.below_pool([x, y], z))
        {
            return None;
        }
        let (dx, dy) = (dir[0] / length, dir[1] / length);
        let depth = field.height_at([x, y])?.0 - z;
        let grade = if aimed {
            (dir[2] / length).clamp(-0.5, 0.5)
        } else {
            -((0.5 * RUN - depth) / RUN).clamp(0., 0.5)
        };
        let profile = drive_profile(bed, &self.excavation, foot, [dx, dy], grade, aimed);
        // Keep the entrance steep enough to support the uphill shoulder.
        // Level out earlier in a rising bank so the return trip can still
        // reach daylight. First-person pitch controls the entire run.
        let bank = field
            .height_at([x + dx * RUN, y + dy * RUN])
            .map_or(depth, |(h, _)| h - z - STONE_STEP);
        let limit = z - (0.5 * RUN - bank).max(2.);
        let floor = |q| {
            if aimed {
                profile(q)
            } else {
                profile(q).max(limit)
            }
        };
        let mut borders = Borders::default();
        let layout = self.standing();
        let mut supported = border::pins(self.context, &layout, &self.sites, &mut borders);
        let mut pinned = |i: usize| base[i] == HOLE || supported(i);
        // Don't punch through a foundation to excavate the far side.
        let mut reach = REACH;
        for step in 1..=(REACH * 4.) as usize {
            let q = step as f32 * 0.25;
            let p = [x + dx * q, y + dy * q];
            if nearest(p).is_none_or(&mut pinned)
                || solids.overlaps(
                    p,
                    0.2,
                    [floor(q) + 0.1, floor(q) + TALL],
                    LASER_MASK & !(LAYER_FLOOR | LAYER_SOIL | LAYER_SOFT),
                )
            {
                reach = q - 0.25;
                break;
            }
        }
        if reach < 1. {
            return None;
        }
        let mut cuts = self.excavation.clone();
        cuts.empty.resize(POSTS, 0);
        let mut junction = VecDeque::new();
        let mut impact = None;
        let mut best = f32::INFINITY;
        let bounds = |a: f32, d: f32| {
            let start = (a + arena::HALF + PASSAGE) / TERRAIN_CELL;
            let end = start + reach * d / TERRAIN_CELL;
            let width = (WIDTH + 0.25) / TERRAIN_CELL;
            (start.min(end) - width).floor() as usize
                ..=((start.max(end) + width).ceil() as usize).min(SIDE - 1)
        };
        for i in bounds(y, dy).flat_map(|row| bounds(x, dx).map(move |col| row * SIDE + col)) {
            let [u, v] = point(i);
            let q = (u - x) * dx + (v - y) * dy;
            let w = ((v - y) * dx - (u - x) * dy).abs();
            if !(0.1..=reach).contains(&q) || w > WIDTH + 0.25 || pinned(i) {
                continue;
            }
            // Harder seams break in facets along the drive, while the
            // middle stays broad and even enough for a walking capsule.
            let ctx = self.context;
            let local = [u, v].map(|a| (a + arena::HALF) * (grid::CELL / ROOM_SIZE));
            let grain = |salt| grid::noise(ctx.seed, salt, (ctx.x, ctx.y), local.into(), 1) - 0.5;
            let width = WIDTH + 0.5 * grain(25116);
            let edge = (w / width).powi(2);
            if w > width || q > reach - 0.72 * (edge - 0.18).max(0.) {
                continue;
            }
            let h = base[i];
            let old = cuts.empty[i];
            let before = h - f32::from(old) * LAYER;
            let target = floor(q) + (0.18 + 0.17 * grain(25117)) * (w - 0.62).max(0.).powi(2);
            // The taper below limits how much floor a crossing can remove.
            // Transferring that rise to the ceiling would shear both
            // supports off an otherwise level extension of a tunnel.
            let crown = target + (2.22 - 0.49 * edge + 0.36 * grain(25118)).max(1.82);
            let prior = cuts.column(i);
            // Taper only a junction on this floor. A drive passing under a
            // different level leaves that level and its supports in place.
            let crossing = prior.rock.lined && (before - target).abs() < TALL;
            let target = if crossing {
                target + 0.78 * (w - TERRAIN_CELL * 0.5).max(0.)
            } else {
                target
            };
            let mut depth = (((h - target) / LAYER).round() as u8).min(LAYERS);
            if crossing {
                depth = depth.max(old);
            }
            let bottom = (((h - crown) / LAYER).floor() as u8).min(depth.saturating_sub(HEADROOM));
            let mut next = prior.join(Column::bore(bottom, depth));
            if before < DryCuts::HIGH && !self.dry.sealed(i) {
                next.rock.lined = false;
            }
            if next == prior {
                continue;
            }
            if crossing && next.depth > old {
                junction.push_back(i);
            }
            cuts.empty[i] = next.depth;
            cuts.gallery.set(i, next.rock);
            let score = w * w + (q - 4.8).powi(2);
            if score < best {
                best = score;
                impact = Some([
                    u,
                    v,
                    prior
                        .rock
                        .caps()
                        .find(|c| c.interval(h).1 > target)
                        .map_or(before, |c| c.interval(h).0),
                ]);
            }
        }
        let mut at = impact?;
        cuts.blend_junction(&self.excavation.gallery, base, junction, pinned);
        // Underground, dust and damage belong at the face being opened.
        // A mob on top of the roof is still behind pre-blast cover.
        if depth > 0.4 {
            let ray = Ray::new([x, y, z + 1.05], [dx, dy, grade], reach * grade.hypot(1.))
                .mask(LAYER_FLOOR | LAYER_SOIL);
            if let Some(hit) = solids.raycast(&ray) {
                at = hit.point;
            }
        }
        cuts.ruts.clear_under(
            [x + dx * reach * 0.5, y + dy * reach * 0.5],
            reach * 0.5 + WIDTH,
        );
        Some(Bore { at, cuts })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROAD: PitRoomContext = PitRoomContext {
        x: 4,
        y: 0,
        seed: DEFAULT_SEED,
    };

    #[test]
    fn column_changes_include_roof_and_inlet_without_duplicate_or_unchanged_posts() {
        let edge = SIDE * (SIDE / 2) + 1;
        let center = POSTS / 2;
        let mut before = Excavation::default();
        before.empty.resize(POSTS, 0);
        for i in [edge, center, center + 1] {
            before.empty[i] = 24;
        }
        // Leave the same upper roof and floor, and remove only the
        // lower slab in the middle of a stacked excavation.
        before.empty[center] = 76;
        let mut stack = Column::bore(5, 76).rock;
        stack.slabs |= 0b11111 << 32;
        before.gallery.set(center, stack);
        let mut after = before.clone();
        after.inlets.push(edge as u16);
        after.gallery.set(center, Column::bore(5, 76).rock);
        let found = |a: &Excavation, b: &Excavation| a.changed_posts(b).collect::<Vec<_>>();
        assert_eq!(found(&after, &before), [point(edge), point(center)]);
        assert_eq!(found(&before, &after), found(&after, &before));
        assert!(found(&after, &after).is_empty());
        assert_eq!(
            found(&Excavation::default(), &before),
            [point(edge), point(center), point(center + 1)],
        );
    }

    #[test]
    fn the_largest_mountain_roof_round_trips_through_the_prediction_buffer() {
        use distributed_game::protocol::wire::{Reader, Writer};
        use distributed_game::Wire;

        // Exercise even a dense save, before unsupported spans settle.
        let mut bed = terrain(&ROAD);
        bed.heights.fill(41.5);
        let mut cuts = Excavation::default();
        cuts.empty.resize(POSTS, 0);
        for i in (0..POSTS).filter(|&i| !apron(i)) {
            cuts.empty[i] = LAYERS;
            cuts.gallery.set(i, Column::bore(5, LAYERS).rock);
        }
        let known = Known {
            ctx: ROAD,
            cuts: Excavation::unpack(&cuts.pack()).unwrap(),
            original: bed.into(),
            ..Default::default()
        };
        let survey = known.survey(0);
        let next = known.survey(usize::from(survey.next));
        assert_eq!(
            survey.roofs.len() + next.roofs.len(),
            (border::LENGTH + 1).pow(2)
        );
        assert_eq!(next.next, 0);
        assert!(survey.roofs.iter().all(|r| r.base == 41. && r.top == 41.5));
        let mut writer = Writer::new();
        survey.encode(&mut writer);
        assert!(writer.len() <= distributed_game::prediction::SCRATCH_BYTES);
        let bytes = writer.into_bytes();
        assert_eq!(
            EarthSurvey::decode(&mut Reader::new(&bytes)).unwrap(),
            survey
        );
    }

    fn drill(room: &mut RoomMovement, [x, y]: [f32; 2], dir: [f32; 3], aimed: bool) {
        let z = ground(room.ground(), x, y).0;
        let bore = room
            .plan_bore([x, y, z], dir, aimed, &room.colliders())
            .unwrap_or_else(|| panic!("cut {x} {y} at {z}"));
        room.set_cuts(bore.cuts);
    }

    #[test]
    fn a_pond_above_the_attackers_roof_cannot_lift_or_hide_a_warning() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: -9,
            y: -16,
        };
        let p = [4.5, 4.5];
        let i = nearest(p).unwrap();
        let original = terrain(&ctx).heights[i];
        assert!(original < BASIN.level());
        let mut cuts = Excavation::default();
        cuts.empty.resize(POSTS, 0);
        for row in [i - SIDE, i, i + SIDE] {
            for post in row - 1..=row + 1 {
                cuts.empty[post] = 50;
                cuts.gallery.set(post, Column::bore(25, 50).rock);
            }
        }
        observe(ctx, cuts);
        let [lo, hi] = (i as u16).to_le_bytes();
        let [a, b] = ((BASIN.level() * 1000.).round() as i16).to_le_bytes();
        assert!(observe_pools(ctx, &[lo, hi, 1, a, b]));
        let patch = FloorPatch {
            seed: ctx.seed,
            room_x: ctx.x,
            room_y: ctx.y,
            x: p[0],
            y: p[1],
            radius: 0.,
            rings: 1,
            segments: 4,
        };
        let marker = |feet, mob_height| {
            marker_patch(&MarkerPatch {
                patch,
                feet,
                mob_height,
            })[0]
        };
        let floor = original - 5.;
        for height in [0., 1.5] {
            assert!((marker(floor, height) - floor).abs() < 0.001);
        }
        assert!((marker(original, 0.) - (BASIN.level() + 0.025)).abs() < 0.001);
        observe(ctx, Excavation::default());
        assert!(observe_pools(ctx, &[]));
    }

    #[test]
    fn fallback_warnings_stay_on_the_attackers_side_of_the_road() {
        let mut room = RoomMovement::new(ROAD);
        drill(&mut room, [4.5, 4.5], [-1., 0., 0.], false);
        observe(ROAD, room.cuts().clone());
        let patch = FloorPatch {
            seed: ROAD.seed,
            room_x: ROAD.x,
            room_y: ROAD.y,
            x: -1.5,
            y: 4.5,
            radius: 0.25,
            rings: 1,
            segments: 8,
        };
        let floor = room.terrain().surface(patch.x, patch.y).unwrap().0;
        assert!(floor < BASIN.level() - 1.);
        for mob_height in [0., 0.9, 2.8] {
            for feet in [floor, 0.] {
                let projected = marker_patch(&MarkerPatch {
                    patch,
                    feet,
                    mob_height,
                });
                assert_eq!(projected.len(), 9);
                assert!(
                    projected.iter().all(|h| (h - feet).abs() < 0.01),
                    "{projected:?}"
                );
            }
        }
        observe(ROAD, Excavation::default());
        assert_eq!(floor_patch(&patch)[0], 0.);
    }

    // Keep obstacles out of the fixture so only rock can catch the capsule.
    fn hillside(height: impl Fn(f32, f32) -> f32) -> RoomMovement {
        let field = Heightfield::new([-22.; 2], TERRAIN_CELL, SIDE, SIDE, height).triangulated();
        let mut room = RoomMovement::on_ground(ROAD, field.clone());
        room.sites = Default::default();
        room.layout.obstacles.clear();
        room.layout.ramps.clear();
        room.layout.platforms.clear();
        room.layout.portals.clear();
        room.round.clear();
        room.ground = room_bed(field, (ROAD.x, ROAD.y), &[]);
        room.firm = room.ground.len();
        room
    }

    fn walk(room: &RoomMovement, s: &mut PitState, dx: f32, dy: f32, distance: f32) {
        let walk = PitInput {
            mx: (dx * 127.).round() as i8,
            my: (dy * 127.).round() as i8,
            ..Default::default()
        };
        let start = *s;
        let progress = |p: &PitState| (p.x - start.x) * dx + (p.y - start.y) * dy;
        let bed = room.ground().terrain().unwrap().samples();
        for _ in 0..100 {
            *s = room.step(*s, walk);
            if let Some(cap) = room.cuts().roof_at(bed, [s.x, s.y]) {
                assert!(s.z + TALL <= cap.base + 0.01, "head in roof: {s:?} {cap:?}");
            }
            if progress(s) >= distance {
                break;
            }
        }
        assert!(
            progress(s) >= distance,
            "blocked going {dx},{dy} from {start:?} at {s:?}"
        );
        for _ in 0..10 {
            *s = room.step(*s, PitInput::default());
        }
    }

    #[test]
    fn successive_impacts_reach_deep_bedrock_with_walkable_banks() {
        let mut room = hillside(|_, _| 0.);
        let mut low = 0.;
        for _ in 0..16 {
            if !room.excavate([0., 0., low]) {
                break;
            }
            let bed = room.terrain();
            let now = bed.surface(0., 0.).unwrap().0;
            assert!(now <= low);
            low = now;
            for (i, _, _) in room.cuts().posts() {
                for j in neighbours(i) {
                    assert!(bed.heights[j] <= bed.heights[i] + RISE + 0.001);
                }
            }
        }
        assert!(low <= -8., "bottomed out at {low}");
    }

    #[test]
    fn a_thick_bank_cannot_raise_a_lower_deck_into_the_passage_above() {
        let mut cuts = Excavation::default();
        cuts.empty.resize(POSTS, 63);
        let i = SIDE * (SIDE / 2) + SIDE / 2;
        cuts.gallery
            .set(i, Column::bore(2, 22).join(Column::bore(24, 63)).rock);
        for j in [i + 1, i + SIDE, i + SIDE + 1] {
            cuts.gallery.set(j, Column::bore(40, 63).rock);
        }
        let bed = vec![-63. * LAYER; POSTS];
        let spans = cuts.spans(i, &bed).collect::<Vec<_>>();
        assert_eq!(spans.len(), 2, "{spans:?}");
        assert!((spans[0].top - 0.).abs() < 0.001);
        assert!((spans[1].top + 2.2).abs() < 0.001, "{spans:?}");
        assert!(spans[0].base - spans[1].top > TALL);
    }

    #[test]
    fn two_passages_cross_at_different_heights_without_losing_the_road() {
        for upper_first in [true, false] {
            let mut room = hillside(|_, _| 0.);
            let upper = |room: &mut RoomMovement| {
                drill(room, [0., -9.], [0., 1., 0.], false);
                drill(room, [0., -3.], [0., 1., 0.], false);
            };
            if upper_first {
                upper(&mut room);
            }
            for start in [-15., -9., -3.] {
                drill(&mut room, [start, 0.], [1., 0., -0.5], true);
            }
            if !upper_first {
                upper(&mut room);
            }
            let cuts = Excavation::unpack(&room.cuts().pack()).unwrap();
            assert_eq!(&cuts, room.cuts());
            let bed = room.terrain();
            let spans = cuts.roofs_at(&bed.heights, [0., 0.]).collect::<Vec<_>>();
            assert_eq!(spans.len(), 2, "order {upper_first} {spans:?}");
            assert!(spans[0].top.abs() < 0.02 && (spans[1].top + 2.9).abs() <= 0.12);
            assert!(spans[0].base - spans[1].top > TALL);
            assert!(spans[1].base - bed.surface(0., 0.).unwrap().0 > TALL);
            let mut restored = hillside(|_, _| 0.);
            restored.set_cuts(cuts);
            assert_eq!(room.ground(), restored.ground());
            for (x, y, z, mx, my) in [
                (-2., 0., -6.5, 127, 0),
                (0., -2., -2.9, 0, 127),
                (-2., 0., 0., 127, 0),
            ] {
                let mut s = PitState {
                    x,
                    y,
                    z,
                    ..Default::default()
                };
                for tick in 0..60 {
                    s = restored.step(
                        s,
                        PitInput {
                            mx,
                            my,
                            buttons: if tick == 10 { PitInput::JUMP } else { 0 },
                            ..Default::default()
                        },
                    );
                    assert!(admissible_with_open(&s, restored.open()));
                    for cap in restored.cuts().roofs_at(&bed.heights, [s.x, s.y]) {
                        assert!(
                            s.z + 0.02 >= cap.top || s.z + TALL <= cap.base + 0.02,
                            "hit {cap:?} {s:?}"
                        );
                    }
                    if s.x.max(s.y) > 2. {
                        break;
                    }
                }
                assert!(s.x.max(s.y) > 2., "blocked at {s:?} from {z}");
                assert!((s.z - z).abs() < 2.7, "wrong deck {s:?} from {z}");
            }
            assert!(restored.excavate([0., 0., 0.]));
            let after = restored.terrain();
            let left = restored
                .cuts()
                .roofs_at(&after.heights, [0., 0.])
                .collect::<Vec<_>>();
            assert_eq!(
                left,
                vec![spans[1]],
                "surface blast damaged a lower passage"
            );
        }
    }

    #[test]
    fn a_covered_route_can_continue_after_a_doorway_handoff() {
        let mut a = RoomMovement::new(ROAD);
        let mut b = RoomMovement::new(PitRoomContext { x: 5, ..ROAD });
        drill(&mut a, [9., 0.], [1., 0., 0.], false);
        drill(&mut a, [15., 0.], [1., 0., 0.], false);
        let strip = a.cuts().passage((1, 0)).unwrap();
        assert!(b.join_passage((-1, 0), &strip));
        assert!(!b.join_passage((-1, 0), &strip));
        let mut s = PitState {
            x: 16.,
            z: ground(a.ground(), 16., 0.).0,
            ..Default::default()
        };
        let walk = PitInput {
            mx: 127,
            ..Default::default()
        };
        for _ in 0..80 {
            s = a.step(s, walk);
            if a.onward(s).is_some() {
                break;
            }
        }
        let (_, incoming) = a.onward(s).unwrap_or_else(|| panic!("blocked {s:?}"));
        assert!(admissible_with_open(&incoming, b.open()));
        let at = [incoming.x, incoming.y];
        let roof = b.ground().ground_at(at, LAYER_SOIL).expect("shared roof");
        assert!(roof.height > incoming.z + TALL);
        let bore = b
            .plan_bore(
                [incoming.x, incoming.y, incoming.z],
                [1., 0., 0.],
                false,
                &b.colliders(),
            )
            .expect("extend across boundary");
        b.set_cuts(bore.cuts);
        let newer = b.cuts().passage((-1, 0)).unwrap();
        assert!(a.join_passage((1, 0), &newer));
        assert!(!b.join_passage((-1, 0), &strip));
        let mut body = incoming;
        for _ in 0..105 {
            body = b.step(body, walk);
            if body.x > -14.8 {
                break;
            }
        }
        assert!(
            body.x > -15. && body.z < -2. && body.grounded(),
            "could not walk into the next room {body:?}"
        );
    }

    #[test]
    fn dig_around_a_bend_and_walk_out_both_ends_on_uneven_ground() {
        use std::f32::consts::TAU;
        // Include switchbacks that cut into the entrance and uphill
        // stretches that hit the limit of the excavatable soil.
        for grade in [-0.12, 0., 0.18, 0.21] {
            for heading in [0., 2., 19., 21., 32., 45.] {
                let angle = (heading + 0.16) * TAU / 64.;
                let (v, u) = angle.sin_cos();
                for bend in [-6., -4., 0., 2., 6.] {
                    let (dy, dx) = (angle + bend * TAU / 16.).sin_cos();
                    let mut room = hillside(|x, y| {
                        4. + grade * (u * x + v * y)
                            + 0.07 * (0.82 * x + 0.47 * y).sin()
                            + 0.12 * (0.92 * y - 0.51 * x).cos()
                    });
                    let (x, y) = (0.44 - 6. * u, 0.11 - 6. * v);
                    let mut s = PitState {
                        x,
                        y,
                        z: ground(room.ground(), x, y).0,
                        ..Default::default()
                    };
                    let mut path = Vec::new();
                    for (hx, hy, aimed, pitch, distance) in [
                        (u, v, false, 0., 6.05),
                        (dx, dy, true, 0., 6.05),
                        (dx, dy, true, 0.5, 7.8),
                    ] {
                        path.push((s, hx, hy));
                        let plan = room
                            .plan_bore([s.x, s.y, s.z], [hx, hy, pitch], aimed, &room.colliders())
                            .expect("drill from the last stopping point");
                        room.set_cuts(plan.cuts);
                        if pitch > 0. {
                            // There is no longer shallow bedrock to push a
                            // level drive up the side of a hill. Continue
                            // the climb if its first segment ends in rock.
                            let end = [s.x + hx * 7., s.y + hy * 7.];
                            if room.cuts().vertex_depth(end[0], end[1]) > 0.1 {
                                walk(&room, &mut s, hx, hy, 5.95);
                                if let Some(next) = room.plan_bore(
                                    [s.x, s.y, s.z],
                                    [hx, hy, pitch],
                                    true,
                                    &room.colliders(),
                                ) {
                                    room.set_cuts(next.cuts);
                                }
                                walk(&room, &mut s, hx, hy, 7.15);
                                continue;
                            }
                        }
                        walk(&room, &mut s, hx, hy, distance);
                    }
                    let surface = |s: PitState| {
                        let level = room
                            .original
                            .as_ref()
                            .unwrap()
                            .height_at([s.x, s.y])
                            .unwrap()
                            .0;
                        assert!(
                            s.grounded() && (s.z - level).abs() < 0.1,
                            "still underground: {s:?}, grade {grade} heading {heading} bend {bend} target {level}"
                        );
                    };
                    surface(s);
                    for (i, (start, hx, hy)) in path.into_iter().enumerate().rev() {
                        let distance = (s.x - start.x) * hx + (s.y - start.y) * hy;
                        // Coast to the turning point. At the entrance walk
                        // a little beyond the lip onto undisturbed soil.
                        let stop = if i == 0 {
                            distance + 0.24
                        } else {
                            distance - 0.265
                        };
                        walk(&room, &mut s, -hx, -hy, stop);
                    }
                    surface(s);
                }
            }
        }
    }

    #[test]
    fn ramps_can_be_walked_both_ways_across_the_voxel_grid() {
        for grade in [0., 0.09, -0.09] {
            for turn in 0..32 {
                let (dy, dx) = (turn as f32 * std::f32::consts::TAU / 32.).sin_cos();
                let mut room = hillside(|x, y| 1. + grade * (dx * x + dy * y));
                let (x, y) = (0.17, -0.32);
                let z = ground(room.ground(), x, y).0;
                drill(&mut room, [x, y], [dx, dy, 0.], false);
                let mut s = PitState {
                    x,
                    y,
                    z,
                    ..Default::default()
                };
                let distance = |s: PitState| (s.x - x) * dx + (s.y - y) * dy;
                for (sign, end) in [(1., 6.15), (-1., 0.05)] {
                    let input = PitInput {
                        mx: (127. * sign * dx).round() as i8,
                        my: (127. * sign * dy).round() as i8,
                        ..Default::default()
                    };
                    for _ in 0..80 {
                        s = room.step(s, input);
                        if sign * (distance(s) - end) >= 0. {
                            break;
                        }
                    }
                    assert!(
                        sign * (distance(s) - end) >= 0.,
                        "blocked on grade {grade}, heading {turn}, direction {sign}: {s:?}"
                    );
                    if sign > 0. {
                        assert!(s.z < z - 2.45, "missed the ramp: {s:?}");
                    } else {
                        assert!(s.z > z - 0.2, "still underground: {s:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_wide_cut_loses_its_middle_then_collapses_when_the_banks_are_destroyed() {
        let mut gallery = Gallery::default();
        let mut empty = vec![0; POSTS];
        let base = vec![0.; POSTS];
        let middle = POSTS / 2;
        for row in 38..=50 {
            for col in 38..=50 {
                let i = row * SIDE + col;
                empty[i] = 30;
                gallery.set(i, Column::bore(6, 30).rock);
            }
        }
        let roof = |g: &Gallery, i: usize| g.0[&(i as u16)].solid();
        gallery.settle(&base, &empty);
        assert!(!roof(&gallery, middle));
        assert!(roof(&gallery, middle + 2));
        empty.fill(30);
        gallery.settle(&base, &empty);
        assert!(!gallery.has_roofs());
        assert!(gallery.lined(middle));
    }

    #[test]
    fn a_player_can_follow_the_ramp_jump_under_the_arch_and_walk_back_on_top() {
        let mut room = RoomMovement::new(ROAD);
        let mut state = PitState {
            x: 4.5,
            y: 4.5,
            z: ground(room.ground(), 4.5, 4.5).0,
            ..Default::default()
        };
        drill(&mut room, [4.5, 4.5], [-1., 0., 0.], false);
        assert!(room.cuts().pack().len() < 256);
        assert!(room.dry.contains([-1., 4.5]));
        for _ in 0..75 {
            state = room.step(
                state,
                PitInput {
                    mx: -127,
                    ..Default::default()
                },
            );
            if state.x < -1.7 {
                break;
            }
        }
        assert!(state.x < -1.7 && state.z < -2.5, "{state:?}");
        for _ in 0..25 {
            state = room.step(state, PitInput::default());
        }
        assert!(
            state.grounded() && state.travel & living::MODE == living::FOOT,
            "{state:?}"
        );
        let floor = state.z;
        let pos = [state.x, state.y];
        let roof = room.ground().ground_at(pos, LAYER_SOIL).unwrap();
        let cast = |z, dir| {
            room.ground()
                .raycast(&Ray::new([pos[0], pos[1], z], [0., 0., dir], 8.).mask(LASER_MASK))
                .unwrap()
        };
        let underside = cast(floor + 0.5, 1.);
        assert!(underside.normal[2] < -0.9 && underside.point[2] > floor + TALL);
        assert!((cast(4., -1.).point[2] - roof.height).abs() < 0.001);
        let mut apex = floor;
        for tick in 0..45 {
            state = room.step(
                state,
                PitInput {
                    buttons: if tick == 0 { PitInput::JUMP } else { 0 },
                    ..Default::default()
                },
            );
            apex = apex.max(state.z);
            assert!(
                state.z + TALL <= underside.point[2] + 0.002,
                "{tick} {state:?}"
            );
        }
        assert!(apex > floor + 0.1 && state.grounded());
        for _ in 0..100 {
            state = room.step(
                state,
                PitInput {
                    mx: 127,
                    ..Default::default()
                },
            );
            if state.x >= 4.5 {
                break;
            }
        }
        assert!(state.x >= 4.5 && state.z >= -0.12, "{state:?}");
        let mut across = PitState {
            x: -2.,
            y: 1.5,
            z: ground(room.ground(), -2., 1.5).0,
            ..Default::default()
        };
        for _ in 0..70 {
            across = room.step(
                across,
                PitInput {
                    my: 127,
                    ..Default::default()
                },
            );
            assert!(across.z > -0.2, "{across:?}");
            if across.y > 7. {
                break;
            }
        }
        assert!(across.y > 7., "{across:?}");
    }

    #[test]
    fn demolition_reaches_the_diagonals_and_opens_a_roof_with_the_same_front() {
        let impact = [0.; 3];
        let wide = RADIUS + 2.4;
        let mut room = hillside(|_, _| 0.);
        assert!(!room.excavate_radius(impact, f32::NAN));
        assert!(room.excavate_radius(impact, wide));
        assert!(room.cuts().vertex_depth(0., 0.) > 1.6);
        for x in [-3.5, 3.5] {
            for y in [-3., 3.] {
                let depth = room.cuts().vertex_depth(x, y);
                assert!(depth > 0.3, "unbroken ridge at {x}, {y}: {depth}");
            }
        }

        // A span 4.2 m diagonally from the detonation stays up under
        // an ordinary charge. Only the wider blast can break through.
        let mut bank = hillside(|_, _| 0.);
        drill(&mut bank, [3., 3.], [-1., 0., 0.], false);
        let roof = |m: &RoomMovement| m.ground().ground_at([-3., 3.], LAYER_SOIL);
        assert!(roof(&bank).is_some());
        assert!(bank.excavate(impact));
        assert!(roof(&bank).is_some());
        assert!(bank.excavate_radius(impact, wide));
        assert!(roof(&bank).is_none());
    }

    #[test]
    fn the_same_drive_has_two_levels_after_restore_and_a_blast_can_open_a_skylight() {
        let mut room = RoomMovement::new(ROAD);
        drill(&mut room, [4.5, 4.5], [-1., 0., 0.], false);
        drill(&mut room, [-2., 4.5], [-1., 0., 0.], false);
        let packed = room.cuts().pack();
        let saved = Excavation::unpack(&packed).unwrap();
        assert_eq!(saved, *room.cuts());
        let mut again = RoomMovement::new(ROAD);
        again.set_cuts(saved);
        again.tell(&ruin::PiecesReport::default());
        again.restore_parking(&[]);
        assert_eq!(room.ground(), again.ground());
        let from = [-4., 4.5];
        let floor = ground(again.ground(), from[0], from[1]).0;
        let roof = again.ground().ground_at(from, LAYER_SOIL).unwrap();
        assert!(floor < -2.5 && roof.height > -0.01);
        let patch = FloorPatch {
            seed: ROAD.seed,
            room_x: ROAD.x,
            room_y: ROAD.y,
            x: from[0],
            y: from[1],
            radius: 1.,
            rings: 1,
            segments: 8,
        };
        observe(ROAD, again.cuts().clone());
        assert_eq!(floor_patch_from(&patch, floor)[0], floor);
        assert_eq!(floor_patch_from(&patch, roof.height)[0], roof.height);
        assert_eq!(floor_patch(&patch)[0], roof.height);
        assert!(!again.cuts().disturbed(from[0], from[1]));
        assert_eq!(again.cuts().around(from[0], from[1]), [0; 4]);
        assert!(again.excavate([from[0], from[1], roof.height]));
        observe(ROAD, again.cuts().clone());
        assert_eq!(floor_patch(&patch)[0], floor);
        observe(ROAD, Excavation::default());
        assert!(again.cuts().disturbed(from[0], from[1]));
        assert!(again
            .cuts()
            .around(from[0], from[1])
            .into_iter()
            .all(|n| n > 20));
        assert!(again.ground().ground_at(from, LAYER_SOIL).is_none());
        assert_eq!(ground(again.ground(), from[0], from[1]).0, floor);
        assert!(again.dry.contains(from));
        assert!(again.ground().ground_at([-8., 4.5], LAYER_SOIL).is_some());
        assert!(again.excavate([from[0], from[1], floor]));
        assert!(!again.cuts().gallery.lined(nearest(from).unwrap()));
        assert!(again.ground().ground_at([-8., 4.5], LAYER_SOIL).is_some());
        again.set_cuts(Excavation::default());
        assert_eq!(again.ground(), RoomMovement::new(ROAD).ground());
    }

    #[test]
    fn extend_under_the_road_then_turn_uphill_and_walk_out_in_daylight() {
        let mut room = RoomMovement::new(ROAD);
        drill(&mut room, [4.5, 4.5], [-1., 0., 0.], false);
        drill(&mut room, [-2., 4.5], [-1., 0., 0.5], true);
        let mut state = PitState {
            x: 4.5,
            y: 4.5,
            ..Default::default()
        };
        let mut covered = 0;
        for tick in 0..200 {
            state = room.step(
                state,
                PitInput {
                    mx: -127,
                    ..Default::default()
                },
            );
            let pos = [state.x, state.y];
            if let Some(roof) = room
                .cuts()
                .roof_at(room.ground().terrain().unwrap().samples(), pos)
            {
                covered += 1;
                assert!(state.z + TALL < roof.base, "{tick} {state:?}");
            }
            if state.x < -9.7 {
                break;
            }
        }
        assert!(
            covered > 10 && state.x < -9.7 && state.z > -0.18,
            "covered {covered} {state:?}"
        );
    }

    #[test]
    fn a_walker_on_top_stays_supported_when_the_tunnel_is_extended() {
        // The drive overlaps the old arch at the shoulders. A second
        // player stays on top both there and over the centre line.
        for stop in [-1.37, -1.55, -1.86, -2.13] {
            let mut room = RoomMovement::new(ROAD);
            drill(&mut room, [4.5, 4.5], [-1., 0., 0.], false);
            let mut walkers = [3.65, 4.54, 5.35].map(|y| PitState {
                x: -2.04,
                y,
                ..Default::default()
            });
            for extending in [false, true] {
                if extending {
                    drill(&mut room, [stop, 4.5], [-1., 0., 0.], true);
                }
                for walker in &mut walkers {
                    for _ in 0..30 {
                        *walker = room.step(*walker, PitInput::default());
                        assert!(walker.z.abs() < 0.01, "stop {stop}: {walker:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn only_mobs_short_enough_for_the_arch_can_follow_a_player_underground() {
        let mut room = RoomMovement::new(ROAD);
        drill(&mut room, [4.5, 4.5], [-1., 0., 0.], false);
        for (height, fits) in [(1.5, true), (2.8, false)] {
            let mut x = 3.;
            for _ in 0..45 {
                let feet = ground(room.ground(), x, 4.5).0;
                x = room.tread_at([x, 4.5], [x - 0.1, 4.5], 0.5, feet, height)[0];
            }
            assert_eq!(x < -1., fits, "height {height} reached {x}");
        }
    }

    #[test]
    fn the_road_supports_a_parked_car_until_the_roof_is_broken() {
        let mut room = RoomMovement::new(ROAD);
        let car = street::Vehicle {
            x: -2.,
            y: 4.5,
            z: 0.,
            drive: street::Drive::new(1, 0., 0.),
            taxi: None,
            locals: 0,
            dents: 0,
        };
        room.parking.0.push(car);
        room.install_loose();
        drill(&mut room, [4.5, 4.5], [-1., 0., 0.], false);
        let at = [-2., 4.5];
        assert!(room.ground().ground_at(at, LAYER_SOIL).is_some());
        assert_eq!(room.parking().0[0].z, 0.);
        assert!(!room.ground().overlaps(at, 0.2, [-2.8, -1.0], LAYER_PARKED));
        assert!(room.excavate([-2., 4.5, 0.]));
        assert!(room.parking().0[0].z < -2.5);
        assert!(room.ground().overlaps(at, 0.2, [-2.8, -1.0], LAYER_PARKED));
    }

    #[test]
    fn a_river_breach_reaches_the_entire_passage_and_leaves_a_swimmable_exit() {
        let mut room = RoomMovement::new(ROAD);
        drill(&mut room, [4.5, 4.5], [-1., 0., 0.], false);
        drill(&mut room, [-2., 4.5], [-1., 0., 0.], false);
        assert!(room.dry.contains([-2., 4.5]));
        drill(&mut room, [-8.5, 4.5], [-1., 0., 0.5], true);
        assert!(room.ground().ground_at([-2., 4.5], LAYER_SOIL).is_some());
        let mut runoff = Runoff::default();
        runoff.recut(&mut room, |_| -0.23);
        assert!(room.dry.contains([-2., 4.5]));
        for _ in 0..1200 {
            runoff.advance(&mut room, |_| -0.23);
        }
        assert!(!room.dry.contains([-2., 4.5]));
        let mut state = PitState {
            x: -2.,
            y: 4.5,
            z: ground(room.ground(), -2., 4.5).0,
            ambient: living::WaterContact {
                level: -0.23,
                velocity: [0., 0.],
                solid: false,
            }
            .encode(),
            ..Default::default()
        };
        let mut swam = false;
        for _ in 0..210 {
            state = room.step(
                state,
                PitInput {
                    mx: -127,
                    ..Default::default()
                },
            );
            swam |= state.travel & living::MODE == living::SWIM;
            if state.x < -14. {
                break;
            }
        }
        assert!(swam && state.x < -14., "{state:?}");
    }

    #[test]
    fn reserved_flags_cannot_put_a_roof_below_the_bed_or_in_a_passage() {
        let i = nearest([0., 0.]).unwrap() as u16;
        let j = nearest([19., 0.]).unwrap() as u16;
        let [lo, hi] = i.to_le_bytes();
        let [a, b] = j.to_le_bytes();
        let lined = 0x80;
        let arch = lined | 0x40;
        for bytes in [
            vec![lo, hi, 1, arch | 28],
            vec![lo, hi, 1, arch | 28, 0x32],
            vec![lo, hi, 1, arch | 28, 0x01],
            vec![lo, hi, 1, arch | 28, 0x0b],
            vec![lo, hi, 1, arch | 28, 0xff],
            vec![a, b, 1, lined | 21],
            vec![a, b, 1, arch | 28, 0x05],
        ] {
            assert!(Excavation::unpack(&bytes).is_none(), "{bytes:?}");
        }
        let old = vec![lo, hi, 3, 5, 1, 32];
        assert_eq!(Excavation::unpack(&old).unwrap().pack(), old);
    }

    #[test]
    fn a_bore_cannot_cross_a_pillar_or_a_protected_room() {
        let ctx = PitRoomContext {
            x: 0,
            y: -6,
            ..ROAD
        };
        let room = RoomMovement::new(ctx);
        let z = ground(room.ground(), -5., 0.).0;
        let bore = room
            .plan_bore([-5., 0., z], [1., 0., 0.], false, &room.colliders())
            .unwrap();
        assert!(bore.cuts.posts().all(|(_, [x, _], _)| x < -1.5));
        for p in [[-5., 0., z + 1.], [f32::NAN, 0., z], [22., 0., z]] {
            assert!(room
                .plan_bore(p, [1., 0., 0.], false, &room.colliders())
                .is_none());
        }
        let (x, y) = yard::ROOM;
        let room = RoomMovement::new(PitRoomContext { x, y, ..ROAD });
        assert!(room
            .plan_bore([4., 0., 0.], [1., 0., 0.], false, &room.colliders())
            .is_none());
    }
}
