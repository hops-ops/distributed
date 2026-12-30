//! A directional blast compacts the floor as it cuts. Stone left above
//! the cut spans a short gap if it has a load path into a solid bank.
//! All measurements are in the original post's tenth-metre layers.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

const LINED: u8 = 0x80;
// A gallery never crosses a room edge, so the inlet flag is available.
const ROOF: u8 = border::WET;
const CLEARANCE: u8 = 18;
const REACH: f32 = 7.5;
const WIDTH: f32 = 1.65;
const SPAN: u8 = 5;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Cap {
    top: u8,
    bottom: u8,
}

impl Cap {
    fn solid(self) -> bool {
        self.bottom > self.top
    }

    fn interval(self, h: f32) -> (f32, f32) {
        (
            h - f32::from(self.bottom) * LAYER,
            h - f32::from(self.top) * LAYER,
        )
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Gallery(BTreeMap<u16, Cap>);

impl Gallery {
    pub(super) fn has_roofs(&self) -> bool {
        self.0.values().any(|c| c.solid())
    }

    pub(super) fn lined(&self, i: usize) -> bool {
        self.0.contains_key(&(i as u16))
    }

    // Most disturbed posts still cost one byte. A roof has at least 18
    // empty layers below, leaving at most 14 above. The two ends of that
    // remaining span therefore fit in the nibbles of one additional byte.
    pub(super) fn pack(&self, bytes: &mut Vec<u8>, i: usize, sample: u8) {
        match self.0.get(&(i as u16)) {
            None => bytes.push(sample),
            Some(cap) if !cap.solid() => bytes.push(sample | LINED),
            Some(cap) => bytes.extend([sample | LINED | ROOF, cap.top << 4 | cap.bottom]),
        }
    }

    pub(super) fn read(&mut self, bytes: &mut &[u8], i: usize) -> Option<u8> {
        let sample = bytes.split_off_first().copied()?;
        if sample & LINED == 0 {
            return Some(sample);
        }
        if i >= POSTS || apron(i) {
            return None;
        }
        let depth = sample & !(LINED | ROOF);
        let mut cap = Cap::default();
        if sample & ROOF != 0 {
            let span = bytes.split_off_first().copied()?;
            cap = Cap {
                top: span >> 4,
                bottom: span & 15,
            };
            if cap.bottom < cap.top + 2 || depth < cap.bottom + CLEARANCE {
                return None;
            }
        }
        self.0.insert(i as u16, cap);
        Some(depth)
    }

    // An ordinary explosion can punch a skylight without changing the
    // floor, or break the floor seal and let a spring into the passage.
    pub(super) fn blast(&mut self, base: &[f32], empty: &[u8], [x, y, z]: [f32; 3]) -> bool {
        let mut changed = false;
        self.0.retain(|&k, cap| {
            let i = k as usize;
            let [u, v] = point(i);
            let span = 1. - ((u - x).powi(2) + (v - y).powi(2)) / RADIUS.powi(2);
            if span <= 0. {
                return true;
            }
            let reach = span.sqrt() * DEPTH;
            let (bottom, top) = cap.interval(base[i]);
            if cap.solid() && z + reach > bottom && z - reach < top {
                *cap = Cap::default();
                changed = true;
            }
            let floor = base[i] - f32::from(empty[i]) * LAYER;
            if (floor - z).abs() < reach {
                changed = true;
                return false;
            }
            true
        });
        changed
    }

    // Flooded cuts vent to the sky. Of the remaining caps, only spans
    // that can transfer load through overlapping rock to a bank survive.
    pub(super) fn settle(&mut self, base: &[f32], empty: &[u8], dry: &DryCuts) {
        if self.0.is_empty() {
            return;
        }
        let floor = |i: usize| base[i] - f32::from(empty[i]) * LAYER;
        let mut stable = BTreeSet::new();
        let mut queue = VecDeque::new();
        for (&k, cap) in &mut self.0 {
            if !cap.solid() {
                continue;
            }
            let i = k as usize;
            if floor(i) < DryCuts::HIGH && !dry.sealed(i) {
                *cap = Cap::default();
                continue;
            }
            let (bottom, _) = cap.interval(base[i]);
            if neighbours(i).into_iter().any(|j| floor(j) > bottom + 0.04) {
                stable.insert(k);
                queue.push_back((i, 1));
            }
        }
        while let Some((i, distance)) = queue.pop_front() {
            if distance >= SPAN {
                continue;
            }
            let (a, b) = self.0[&(i as u16)].interval(base[i]);
            for j in neighbours(i) {
                let k = j as u16;
                let Some(cap) = self.0.get(&k) else { continue };
                let (c, d) = cap.interval(base[j]);
                if b.min(d) > a.max(c) + 0.04 && stable.insert(k) {
                    queue.push_back((j, distance + 1));
                }
            }
        }
        for (k, cap) in &mut self.0 {
            if cap.solid() && !stable.contains(k) {
                *cap = Cap::default();
            }
        }
    }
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

    /// A tunnel can leave the roadbed intact across the join to a bank.
    pub(super) fn intact_top(&self, i: usize) -> bool {
        self.empty[i] == 0
            || self
                .gallery
                .0
                .get(&(i as u16))
                .is_some_and(|cap| cap.solid() && cap.top == 0)
    }

    /// Roots at a post also depend on the four surrounding quads.
    pub fn keeps_surface(&self, i: usize) -> bool {
        if !self.has_gallery() || i >= POSTS || apron(i) {
            return false;
        }
        [i - SIDE, i, i + SIDE]
            .into_iter()
            .all(|k| (k - 1..=k + 1).all(|j| self.intact_top(j)))
    }

    /// Fit slabs to the terrain quads, reaching all the way to the
    /// undisturbed shoulders. No overlap or half-cell gap at the wall.
    pub fn roofs(&self, bed: &[f32]) -> Vec<Roof> {
        if self.gallery.0.is_empty() || bed.len() != POSTS {
            return Vec::new();
        }
        let mut cells = BTreeSet::new();
        for (&key, cap) in &self.gallery.0 {
            if cap.solid() {
                let i = key as usize;
                cells.extend([i, i - 1, i - SIDE, i - SIDE - 1]);
            }
        }
        cells
            .into_iter()
            .filter_map(|i| self.roof(i, bed))
            .collect()
    }

    /// Infrequent point queries such as a camera sweep avoid rebuilding
    /// the roof mesh. Use the same quad as the heightfield underneath.
    pub fn roof_at(&self, bed: &[f32], [x, y]: [f32; 2]) -> Option<Roof> {
        if self.gallery.0.is_empty() || bed.len() != POSTS {
            return None;
        }
        let [u, v] = [x, y].map(|p| ((p + arena::HALF + PASSAGE) / TERRAIN_CELL).floor() as usize);
        if u >= SIDE - 1 || v >= SIDE - 1 {
            return None;
        }
        self.roof(u + v * SIDE, bed)
    }

    fn roof(&self, i: usize, bed: &[f32]) -> Option<Roof> {
        let mut base = f32::NEG_INFINITY;
        let mut top = 0.;
        let mut bank = f32::INFINITY;
        let mut depth = 0.;
        for j in [i, i + 1, i + SIDE, i + SIDE + 1] {
            if let Some(cap) = self.gallery.0.get(&(j as u16)).filter(|c| c.solid()) {
                let (lo, hi) = cap.interval(bed[j] + self.depth(j));
                base = base.max(lo);
                top += hi;
                depth += f32::from(cap.top) * LAYER;
            } else {
                bank = bank.min(bed[j]);
                top += bed[j];
                depth += self.depth(j);
            }
        }
        top *= 0.25;
        (base.is_finite() && top.min(bank) > base + 0.04).then(|| Roof {
            post: i,
            corner: point(i),
            top,
            base,
            depth: depth * 0.25,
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
    let [u, v] = [x, y].map(|a| ((a + arena::HALF + PASSAGE) / TERRAIN_CELL).round() as usize);
    (u < SIDE && v < SIDE).then(|| u + v * SIDE)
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
        if length < 0.02 || field.size() != (SIDE, SIDE) || apron(nearest([x, y])?) {
            return None;
        }
        let at = self
            .ground
            .ground_below([x, y], z + STONE_STEP, LAYER_FLOOR | LAYER_SOIL)?;
        if (at.height - z).abs() > 0.12 || (z < DryCuts::HIGH && !self.dry.contains([x, y])) {
            return None;
        }
        let (dx, dy) = (dir[0] / length, dir[1] / length);
        let depth = field.height_at([x, y])?.0 - z;
        let grade = if aimed {
            (dir[2] / length).clamp(-0.5, 0.5)
        } else {
            -((2.85 - depth) / 5.7).clamp(0., 0.5)
        };
        // An exit starts where there is still rock to cut. Starting its
        // grade inside an empty gallery would leave a step at the face.
        let mut rise_from = 0.;
        if grade > 0. {
            for step in 1..=(REACH * 4.) as usize {
                let q = step as f32 * 0.25;
                if bed.height_at([x + dx * q, y + dy * q])?.0 > z + LAYER {
                    break;
                }
                rise_from = q;
            }
        }
        let floor = |q: f32| z + grade * (q - rise_from).clamp(0., if aimed { REACH } else { 5.7 });
        let supported = border::protections(self.context, &self.layout, &self.sites);
        let pinned = |i: usize| apron(i) || base[i] == HOLE || supported(i);
        // Don't punch through a foundation to excavate the far side.
        let mut reach = REACH;
        for step in 1..=(REACH * 4.) as usize {
            let q = step as f32 * 0.25;
            let p = [x + dx * q, y + dy * q];
            if nearest(p).is_none_or(pinned)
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
            let limit = ((h - drainage::REEF_FLOOR) / LAYER) as u8;
            let next = (((h - target) / LAYER).round() as u8)
                .min(LAYERS)
                .min(limit)
                .max(old);
            let crown = target + (2.22 - 0.49 * edge + 0.36 * grain(25118)).max(1.82);
            let key = i as u16;
            let prior = cuts.gallery.0.get(&key).copied();
            // Never line an existing spring or seal off a flooded passage.
            let wet = before < DryCuts::HIGH && !self.dry.sealed(i);
            let top = prior.filter(|c| c.solid()).map_or(old, |c| c.top);
            let bottom = (((h - crown) / LAYER).floor() as u8).min(next.saturating_sub(CLEARANCE));
            let mut cap = if bottom >= top + 2 {
                Cap { top, bottom }
            } else {
                Cap::default()
            };
            if let Some(stone) = prior.filter(|c| c.solid()) {
                // An intersecting drive can only raise the underside.
                if cap.bottom > stone.bottom {
                    cap = stone;
                }
            }
            if next == old && prior.is_none_or(|c| c == cap) {
                continue;
            }
            cuts.empty[i] = next;
            if !wet {
                cuts.gallery.0.insert(key, cap);
            }
            let score = w * w + (q - 4.8).powi(2);
            if score < best {
                best = score;
                impact = Some([
                    u,
                    v,
                    prior
                        .filter(|c| c.solid())
                        .map_or(before, |c| c.interval(h).0),
                ]);
            }
        }
        let mut at = impact?;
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

    fn drill(room: &mut RoomMovement, [x, y]: [f32; 2], dir: [f32; 3], aimed: bool) {
        let z = ground(room.ground(), x, y).0;
        let bore = room
            .plan_bore([x, y, z], dir, aimed, &room.colliders())
            .unwrap_or_else(|| panic!("cut {x} {y} at {z}"));
        room.set_cuts(bore.cuts);
    }

    #[test]
    fn ramps_can_be_walked_both_ways_across_the_voxel_grid() {
        for grade in [0., 0.09, -0.09] {
            for turn in 0..32 {
                let (dy, dx) = (turn as f32 * std::f32::consts::TAU / 32.).sin_cos();
                // Deliberately start between posts. Keep obstacles out of
                // the fixture so only rock can catch the moving capsule.
                let field = Heightfield::new([-22.; 2], TERRAIN_CELL, SIDE, SIDE, |x, y| {
                    1. + grade * (dx * x + dy * y)
                })
                .triangulated();
                let mut room = RoomMovement::on_ground(ROAD, field.clone());
                room.sites = Default::default();
                room.layout.obstacles.clear();
                room.layout.ramps.clear();
                room.layout.platforms.clear();
                room.layout.portals.clear();
                room.round.clear();
                room.ground = room_bed(field, (ROAD.x, ROAD.y), &[], &[]);
                room.firm = room.ground.len();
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
                gallery.0.insert(i as u16, Cap { top: 0, bottom: 6 });
            }
        }
        let roof = |g: &Gallery, i: usize| g.0[&(i as u16)].solid();
        let dry = DryCuts(Some(vec![true; POSTS].into()));
        gallery.settle(&base, &empty, &dry);
        assert!(!roof(&gallery, middle));
        assert!(roof(&gallery, middle + 2));
        empty.fill(30);
        gallery.settle(&base, &empty, &dry);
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
        assert!(again.excavate([from[0], from[1], roof.height]));
        observe(ROAD, again.cuts().clone());
        assert_eq!(floor_patch(&patch)[0], floor);
        observe(ROAD, Excavation::default());
        assert!(again.cuts().disturbed(from[0], from[1]));
        assert!(again.ground().ground_at(from, LAYER_SOIL).is_none());
        assert_eq!(ground(again.ground(), from[0], from[1]).0, floor);
        assert!(again.dry.contains(from));
        assert!(again.ground().ground_at([-8., 4.5], LAYER_SOIL).is_some());
        assert!(again.excavate([from[0], from[1], floor]));
        assert!(!again.dry.contains(from));
        assert!(again.cuts().roofs(&again.terrain().heights).is_empty());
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
        assert!(room.cuts().roofs(&room.terrain().heights).is_empty());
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
        let arch = LINED | ROOF;
        for bytes in [
            vec![lo, hi, 1, arch | 28],
            vec![lo, hi, 1, arch | 28, 0x32],
            vec![lo, hi, 1, arch | 28, 0x01],
            vec![lo, hi, 1, arch | 28, 0x0b],
            vec![lo, hi, 1, arch | 28, 0xff],
            vec![a, b, 1, LINED | 21],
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
