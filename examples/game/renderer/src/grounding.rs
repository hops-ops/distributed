//! Cached interior floor contact occlusion, packed in the unused high bytes
//! of the wall-opening samples. All coordinates here are room-local, z up.
use distributed_game_world::masonry::{daylight, Frame, Hall, Material, Piece, Plan, Seat, V3};
use game_sim::mobpit::city::{self, Building, CitySolid, Damage, Part};
use std::borrow::Cow;

pub(crate) const WIDTH: usize = 72;
pub(crate) const DEPTH: usize = 64;
const PIXELS: usize = WIDTH * DEPTH;
pub(crate) const WALL_ROWS: usize = daylight::WALLS[0] * daylight::WALLS[1];
pub(crate) const WALL_OFFSET: usize = 2 * daylight::ALL + daylight::GLOW * daylight::GLOW / 4;
// Climate's main room, roof, storey break and front room, followed by
// light probes, wall/floor samples, partitions and reflected sunlight.
pub(crate) const HOUSE_HEADER: usize = 4;
pub(crate) const LIGHT_ROWS: usize = WALL_OFFSET + WALL_ROWS + daylight::ALL / 2 + daylight::ALL;
const _: () = assert!(WALL_OFFSET == 1144 && WALL_ROWS * 8 == PIXELS);

/// Vertical bounds for film scattering, as in storey() in climate.wgsl.
/// A flat city ceiling is encoded as a negative pitch.
pub(crate) fn storey(
    [eaves, _, floor, pitch]: [f32; 4],
    [lower, upper, ..]: [f32; 4],
    y: f32,
) -> [f32; 2] {
    let ceiling = if pitch < 0. { -pitch } else { eaves };
    if lower == upper {
        [floor, ceiling]
    } else if y < 0.5 * (lower + upper) {
        [floor, lower]
    } else {
        [upper, ceiling]
    }
}

/// City daylight and floor reflection use the surviving decks in the
/// rendered building. This is separate from the broad shelter test used
/// for camera collision and gameplay presentation.
pub(crate) fn city_light_volume(
    buildings: &[Building],
    damage: &Damage,
    at: V3,
) -> Option<[[f32; 4]; 2]> {
    buildings.iter().find_map(|&b| {
        let [x, y] = b.local(at[0], at[1]);
        if x.abs() >= b.width || y.abs() >= b.depth {
            return None;
        }
        let covered = |&level: &u8| b.standing(damage, level) && b.covered(damage, level);
        if !b.standing(damage, 0) {
            return None;
        }
        // A destroyed deck is not a reflecting plane. In an open double
        // height space use the next solid floor below the subject instead.
        let level = (0..=b.floors)
            .rev()
            .find(|&level| level == 0 || (b.floor(level) < at[2] - 0.6 && covered(&(level - 1))))?;
        let ceiling = (level..=b.floors).find(covered)?;
        let top = (level..=b.floors).rev().find(covered)?;
        // The roof itself may still stand when the subject is outdoors on
        // top of it. No room medium or bounce should remain in that case.
        if at[2] > b.floor(ceiling + 1) + 0.05 {
            return None;
        }
        let [x0, y0] = b.point(-b.width, -b.depth);
        let [x1, y1] = b.point(b.width, b.depth);
        Some([
            [x0.min(x1), -y0.max(y1), x0.max(x1), -y0.min(y1)],
            [b.floor(top + 1), 1., b.floor(level), -b.floor(ceiling + 1)],
        ])
    })
}

/// The settlement preview hides a seat when its centre is inside the lot.
/// Use the same set for the mesh and every room-light/grounding survey.
pub(crate) fn seat_in_area(plan: &Plan, seat: &Seat, [lo, hi]: &[[f32; 2]; 2]) -> bool {
    let [a, b] = plan.box_of(seat);
    (0..2).all(|k| (lo[k]..hi[k]).contains(&(0.5 * (a[k] + b[k]))))
}

pub(crate) fn visible_pieces<'a>(
    plan: &Plan,
    standing: &'a [Piece],
    lot: Option<&[[f32; 2]; 2]>,
) -> Cow<'a, [Piece]> {
    match lot {
        None => Cow::Borrowed(standing),
        Some(lot) => Cow::Owned(
            standing
                .iter()
                .copied()
                .filter(|p| !seat_in_area(plan, p.seat(plan), lot))
                .collect(),
        ),
    }
}

pub(crate) struct Floor {
    ends: [V3; 2],
    pixels: Box<[f32]>,
    cell: [f32; 2],
}

impl Floor {
    fn new([a, b]: [V3; 2]) -> Self {
        let lo = std::array::from_fn(|k| a[k].min(b[k]));
        let hi = std::array::from_fn(|k| a[k].max(b[k]));
        Self {
            ends: [lo, hi],
            pixels: vec![1.; PIXELS].into_boxed_slice(),
            cell: [
                (hi[0] - lo[0]) / WIDTH as f32,
                (hi[1] - lo[1]) / DEPTH as f32,
            ],
        }
    }

    /// Store an axis-aligned support or object.
    fn block(&mut self, [lo, hi]: [V3; 2]) {
        let center = std::array::from_fn(|k| (lo[k] + hi[k]) * 0.5);
        let half = std::array::from_fn(|k| (hi[k] - lo[k]) * 0.5);
        self.stamp(center, half, [1., 0.]);
    }

    /// Turn an upright piece's footprint with the furniture. A tilted stone
    /// uses its conservative world bounds, since its projected shape can
    /// include part of its own vertical axis.
    fn on_frame(&mut self, frame: &Frame, [lo, hi]: [V3; 2]) {
        let center = frame.place(std::array::from_fn(|k| (lo[k] + hi[k]) * 0.5));
        let half: V3 = std::array::from_fn(|k| (hi[k] - lo[k]) * 0.5);
        if frame.turn[0].abs() + frame.turn[1].abs() < 1e-4 {
            let x = frame.place([1., 0., 0.]);
            let axis = [x[0] - frame.at[0], x[1] - frame.at[1]];
            self.stamp(center, half, axis);
        } else {
            let mut extent: V3 = [0.; 3];
            for axis in 0..3 {
                let mut side = [0.; 3];
                side[axis] = half[axis];
                let side = frame.place(side);
                for k in 0..3 {
                    extent[k] += (side[k] - frame.at[k]).abs();
                }
            }
            self.stamp(center, extent, [1., 0.]);
        }
    }

    fn stamp(&mut self, center: V3, half: V3, axis: [f32; 2]) {
        let floor = self.ends[0][2];
        let base = center[2] - half[2] - floor;
        let top = center[2] + half[2] - floor;
        // The receiving boards, rugs and other thin pieces lying on the
        // floor cast no blanket shadow. Roofs and high shelves are too far.
        if top < 0.10 || base > 1.26 || half[0] <= 0. || half[1] <= 0. {
            return;
        }
        let rise = base.max(0.);
        let blur = (0.12 + 0.30 * rise).max(0.82 * self.cell[0].hypot(self.cell[1]));
        let opacity = 0.69 / (1. + 3.4 * rise * rise);
        let across = [-axis[1], axis[0]];
        let extent: [f32; 2] =
            std::array::from_fn(|k| axis[k].abs() * half[0] + across[k].abs() * half[1] + blur);
        let first = self.ends[0];
        let index = |k: usize, at: f32, limit: usize| {
            ((at - first[k]) / self.cell[k]).clamp(0., limit as f32)
        };
        let [x0, y0] = std::array::from_fn(|k| {
            index(k, center[k] - extent[k], [WIDTH, DEPTH][k]).floor() as usize
        });
        let [x1, y1] = std::array::from_fn(|k| {
            index(k, center[k] + extent[k], [WIDTH, DEPTH][k]).ceil() as usize
        });
        for y in y0..y1 {
            for x in x0..x1 {
                let dx = first[0] + (x as f32 + 0.5) * self.cell[0] - center[0];
                let dy = first[1] + (y as f32 + 0.5) * self.cell[1] - center[1];
                let u = ((dx * axis[0] + dy * axis[1]).abs() - half[0]).max(0.);
                let v = ((dx * across[0] + dy * across[1]).abs() - half[1]).max(0.);
                let edge = (1. - u.hypot(v) / blur).clamp(0., 1.);
                let cover = edge * edge * (3. - 2. * edge);
                // Adjacent wall blocks and overlapping braces do not stack
                // extra darkness just because they were built in pieces.
                let cell = &mut self.pixels[y * WIDTH + x];
                *cell = cell.min(1. - opacity * cover);
            }
        }
    }

    fn city_box(&mut self, building: Building, p: CitySolid) {
        let p = building.world(p);
        self.block([[p.x0, p.y0, p.base], [p.x1, p.y1, p.top]]);
    }

    /// City cabinet bases and the actual leg/table geometry follow the
    /// destructible structural member in city::Building::parts.
    pub(crate) fn city(ends: [V3; 2], buildings: &[Building], damage: &Damage) -> Self {
        let mut floor = Self::new(ends);
        let height = floor.ends[0][2];
        let [lo, hi] = floor.ends;
        for &building in buildings {
            let [x, y] = building.center;
            if !(lo[0]..hi[0]).contains(&x) || !(lo[1]..hi[1]).contains(&y) {
                continue;
            }
            building.parts(|part, p| {
                let level = city::level(p.member);
                if damage.grade(p.member) == 3 || !building.standing(damage, level) {
                    return;
                }
                let mut put = |center: [f32; 2], size: [f32; 2], base, top| {
                    floor.city_box(
                        building,
                        CitySolid {
                            x0: center[0] - size[0] * 0.5,
                            y0: center[1] - size[1] * 0.5,
                            x1: center[0] + size[0] * 0.5,
                            y1: center[1] + size[1] * 0.5,
                            base,
                            top,
                            ..p
                        },
                    );
                };
                let center = [(p.x0 + p.x1) * 0.5, (p.y0 + p.y1) * 0.5];
                let size = [p.x1 - p.x0, p.y1 - p.y0];
                match part {
                    Part::Wall { door: false, .. } | Part::Partition | Part::Stair => {
                        floor.city_box(building, p);
                    }
                    Part::Shelves => {
                        // Boards reach the floor and the tall cabinet back
                        // lies immediately behind them.
                        put(center, size, p.base, p.top);
                    }
                    Part::Counter if (p.base - height).abs() < 0.09 => {
                        for x in [p.x0 + 0.067, p.x1 - 0.067] {
                            for y in [p.y0 + 0.073, p.y1 - 0.073] {
                                put([x, y], [0.096; 2], p.base, p.top - 0.088);
                            }
                        }
                        if level == 0 {
                            // Solid reception and shop desks have a closed
                            // body between their four legs.
                            put(
                                center,
                                [size[0] - 0.12, size[1] - 0.135],
                                p.base + 0.054,
                                p.base + 0.924,
                            );
                        }
                        let bed = level > 0
                            && (building.trade == city::Trade::Inn
                                || (level % 2 == 1 && building.trade != city::Trade::Hall));
                        let (base, top) = if bed {
                            (p.base + 0.28, p.base + 0.52)
                        } else {
                            (p.top - 0.11, p.top)
                        };
                        put(center, size, base, top);
                    }
                    Part::Settle if (p.base - height).abs() < 0.09 => {
                        for x in [p.x0 + 0.062, p.x1 - 0.062] {
                            for y in [p.y0 + 0.06, p.y1 - 0.08] {
                                put([x, y], [0.104, 0.112], p.base, p.base + 0.686);
                            }
                        }
                        put(center, size, p.base + 0.29, p.base + 0.408);
                    }
                    _ => {}
                }
            });
        }
        floor
    }

    /// The cottage's actual surviving joined voxels, including the yaw of
    /// its individually placed furniture lattices. Whole floor/roof panels
    /// and transparent or loose soft materials contribute no darkening.
    pub(crate) fn cottage(plan: &Plan, standing: &[Piece], hall: &Hall) -> Self {
        // Both rooms use one rectangular chart, just like the daylight
        // probes. The receiver clips the empty corners to the actual walls.
        let bounds = plan
            .ends(hall)
            .reduce(|[lo, hi], [a, b]| {
                [
                    std::array::from_fn(|k| lo[k].min(a[k])),
                    std::array::from_fn(|k| hi[k].max(b[k])),
                ]
            })
            .expect("a hall always includes its main room");
        Self::cottage_floor(plan, standing, bounds)
    }

    fn cottage_floor(plan: &Plan, standing: &[Piece], ends: [V3; 2]) -> Self {
        let mut floor = Self::new(ends);
        let [lo, hi] = floor.ends;
        for piece in standing {
            let seat = piece.seat(plan);
            if matches!(
                seat.material,
                Material::Glass
                    | Material::Glasswool
                    | Material::Leaf
                    | Material::Paper
                    | Material::Food
            ) {
                continue;
            }
            // A first pass on each whole seat culls the rest of the room
            // before dividing any damaged piece into its surviving blocks.
            let [a, b] = plan.box_of(seat);
            if b[2] < lo[2] + 0.10
                || a[2] > lo[2] + 1.26
                || (0..2).any(|k| b[k] < lo[k] - 0.6 || a[k] > hi[k] + 0.6)
            {
                continue;
            }
            let frame = plan.frame(piece);
            for block in piece.blocks(plan) {
                floor.on_frame(frame, block);
            }
        }
        floor
    }

    /// Split houses use the same XY chart on both storeys, but the upper
    /// bake begins at the deck surface in room metres (`Plan::between`).
    /// One byte then carries four bits of visibility for each storey.
    pub(crate) fn pack_cottage(
        plan: &Plan,
        standing: &[Piece],
        hall: &Hall,
        walls: &mut [[f32; 4]],
    ) {
        let lower = Self::cottage(plan, standing, hall);
        if let Some([_, upper_floor]) = plan.between(hall) {
            let mut ends = lower.ends;
            ends[0][2] = upper_floor;
            let upper = Self::cottage_floor(plan, standing, ends);
            lower.pack_split(walls, &upper);
        } else {
            lower.pack(walls);
        }
    }

    pub(crate) fn pack(&self, walls: &mut [[f32; 4]]) {
        let walls = walls.as_flattened_mut();
        assert_eq!(walls.len() * 2, self.pixels.len());
        let byte = |x: f32| (x.clamp(0., 1.) * 255.).round() as u32;
        for (wall, pair) in walls.iter_mut().zip(self.pixels.as_chunks::<2>().0) {
            *wall = (byte(*wall) | byte(pair[0]) << 8 | byte(pair[1]) << 16) as f32;
        }
    }

    fn pack_split(&self, walls: &mut [[f32; 4]], upper: &Self) {
        let walls = walls.as_flattened_mut();
        assert_eq!(walls.len() * 2, self.pixels.len());
        let byte = |x: f32| (x.clamp(0., 1.) * 255.).round() as u32;
        let nibble = |x: f32| (x.clamp(0., 1.) * 15.).round() as u32;
        let pixel = |i: usize| nibble(self.pixels[i]) | nibble(upper.pixels[i]) << 4;
        for (i, wall) in walls.iter_mut().enumerate() {
            *wall = (byte(*wall) | pixel(2 * i) << 8 | pixel(2 * i + 1) << 16) as f32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed_game_world::masonry::Seat;

    fn at(floor: &Floor, [x, y]: [f32; 2]) -> f32 {
        let x = ((x - floor.ends[0][0]) / floor.cell[0]) as usize;
        let y = ((y - floor.ends[0][1]) / floor.cell[1]) as usize;
        floor.pixels[x + y * WIDTH]
    }

    #[test]
    fn scattering_stops_at_the_intermediate_floor() {
        let house = [8., 1., 0.5, 0.7];
        let deck = [3., 3.25, 0., 0.];
        assert_eq!(storey(house, deck, 1.75), [0.5, 3.]);
        assert_eq!(storey(house, deck, 4.5), [3.25, 8.]);
        assert_eq!(storey(house, [0.; 4], 1.), [0.5, 8.]);
        assert_eq!(storey([9., 1., 3., -6.], [0.; 4], 4.), [3., 6.]);
    }

    #[test]
    fn lighting_volume_follows_surviving_decks_and_releases_an_outdoor_roof() {
        let building = Building {
            center: [5., -3.],
            turn: 1,
            width: 5.,
            depth: 4.,
            floors: 2,
            trade: city::Trade::Books,
            key: 237,
            lot: 0,
        };
        let at = [5., -3., building.floor(1) + 1.2];
        let intact = city_light_volume(&[building], &Damage::default(), at).unwrap();
        assert_eq!(intact[0], [1., -2., 9., 8.]);
        assert_eq!(
            intact[1],
            [building.roof(), 1., building.floor(1), -building.floor(2)]
        );
        let mut member = None;
        building.parts(|part, piece| {
            if part == Part::Deck && city::level(piece.member) == 0 {
                member = Some(piece.member);
            }
        });
        let member = usize::from(member.unwrap());
        let mut bytes = vec![0; member / 4 + 1];
        bytes[member / 4] = 3 << (2 * (member % 4));
        // A deck can disappear in a damage transition. Treat the entire
        // open height as one space until a surviving floor divides it.
        let damaged = Damage::read(&bytes);
        let open = city_light_volume(&[building], &damaged, at).unwrap();
        assert_eq!(open[1], [building.roof(), 1., 0., -building.floor(2)]);
        assert!(city_light_volume(
            &[building],
            &Damage::default(),
            [5., -3., building.roof() + 1.2]
        )
        .is_none());
        assert!(city_light_volume(&[building], &Damage::default(), [10., -3., at[2]]).is_none());
    }

    #[test]
    fn a_front_room_shares_the_daylight_chart_with_the_main_floor() {
        let mut plan = Plan::new(Frame::level([9., -4., 0.25]));
        let hall = Hall {
            frame: 0,
            from: [0; 3],
            to: [4000, 4000, 3000],
            pitch: 0.,
            between: None,
            ahead: Some([[1000, -2000], [3000, 0]]),
        };
        for y in [900, -1100] {
            plan.seats
                .push(Seat::new([1900, y, 0], [200, 200, 700], Material::Oak));
        }
        let standing = [plan.whole(0), plan.whole(1)];
        let floor = Floor::cottage(&plan, &standing, &hall);
        assert_eq!(floor.ends[0], [9., -6., 0.25]);
        assert_eq!(floor.ends[1][..2], [13., 0.]);
        assert!(at(&floor, [11., -3.]) < 0.4);
        assert!(at(&floor, [11., -5.]) < 0.4);
        assert_eq!(at(&floor, [9.5, -5.]), 1.);
        let damaged = Floor::cottage(&plan, &standing[..1], &hall);
        assert_eq!(at(&damaged, [11., -5.]), 1.);
    }

    #[test]
    fn preview_hidden_seats_are_also_absent_from_the_floor_shadow_map() {
        let mut plan = Plan::new(Frame::level([9., -4., 0.]));
        let hall = Hall {
            frame: 0,
            from: [0; 3],
            to: [4000, 4000, 3000],
            pitch: 0.,
            between: None,
            ahead: None,
        };
        plan.seats
            .push(Seat::new([900, 900, 0], [200, 200, 700], Material::Oak));
        plan.seats
            .push(Seat::new([2500, 900, 0], [200, 200, 700], Material::Oak));
        let standing: Vec<_> = (0..2).map(|i| plan.whole(i)).collect();
        let whole = Floor::cottage(&plan, &visible_pieces(&plan, &standing, None), &hall);
        assert!(at(&whole, [10., -3.]) < 0.4 && at(&whole, [11.6, -3.]) < 0.4);
        let lot = [[9.5, -3.5], [10.5, -2.5]];
        let shown = visible_pieces(&plan, &standing, Some(&lot));
        assert_eq!(shown.len(), 1);
        let preview = Floor::cottage(&plan, &shown, &hall);
        assert_eq!(at(&preview, [10., -3.]), 1.);
        assert!(at(&preview, [11.6, -3.]) < 0.4);
        let restored = Floor::cottage(&plan, &visible_pieces(&plan, &standing, None), &hall);
        assert!(at(&restored, [10., -3.]) < 0.4);
    }

    #[test]
    fn each_wall_opening_and_two_pixels_fit_exactly_into_one_float() {
        let mut floor = Floor::new([[0., 0., 0.], [6., 5., 3.]]);
        for i in 0..PIXELS {
            floor.pixels[i] = (i % 256) as f32 / 255.;
        }
        let mut walls = vec![[0.; 4]; WALL_ROWS];
        for (i, v) in walls.as_flattened_mut().iter_mut().enumerate() {
            *v = ((3 * i) % 256) as f32 / 255.;
        }
        floor.pack(&mut walls);
        for (i, v) in walls.as_flattened().iter().enumerate() {
            let packed = *v as u32;
            assert_eq!(packed as f32, *v);
            assert_eq!(packed & 255, (3 * i % 256) as u32);
            assert_eq!((packed >> 8) & 255, (2 * i % 256) as u32);
            assert_eq!((packed >> 16) & 255, ((2 * i + 1) % 256) as u32);
        }
    }

    #[test]
    fn split_visibility_preserves_openings_and_both_normalized_nibbles() {
        let mut lower = Floor::new([[0., 0., 0.], [6., 5., 2.5]]);
        let mut upper = Floor::new([[0., 0., 2.8], [6., 5., 5.3]]);
        for i in 0..PIXELS {
            lower.pixels[i] = (i % 16) as f32 / 15.;
            upper.pixels[i] = (15 - i % 16) as f32 / 15.;
        }
        let mut walls = vec![[0.; 4]; WALL_ROWS];
        for (i, v) in walls.as_flattened_mut().iter_mut().enumerate() {
            *v = ((3 * i) % 256) as f32 / 255.;
        }
        lower.pack_split(&mut walls, &upper);
        for (i, &v) in walls.as_flattened().iter().enumerate() {
            let packed = v as u32;
            assert_eq!(packed as f32, v);
            assert_eq!(packed & 255, (3 * i % 256) as u32);
            for j in 0..2 {
                let pixel = (packed >> (8 + 8 * j)) & 255;
                let ground = (2 * i + j) % 16;
                assert_eq!(pixel & 15, ground as u32);
                assert_eq!(pixel >> 4, (15 - ground) as u32);
            }
        }
    }

    #[test]
    fn split_house_contacts_use_the_world_height_of_each_storey() {
        // The translated hall exercises Plan::between in world metres,
        // not the local millimetres stored in the hall or furniture seats.
        let mut plan = Plan::new(Frame::level([9., -4., 4.]));
        let mut hall = Hall {
            frame: 0,
            from: [0; 3],
            to: [4000, 4000, 5600],
            pitch: 0.,
            between: Some([2600, 2800]),
            ahead: None,
        };
        plan.seats
            .push(Seat::new([900, 900, 0], [200, 200, 700], Material::Oak));
        plan.seats
            .push(Seat::new([2500, 900, 2800], [200, 200, 700], Material::Oak));
        plan.seats
            .push(Seat::new([0, 0, 2600], [4000, 4000, 200], Material::Pine));
        let mut standing: Vec<_> = (0..3).map(|i| plan.whole(i)).collect();
        let floor = Floor::cottage(&plan, &standing, &hall);
        assert!(plan
            .between(&hall)
            .unwrap()
            .iter()
            .zip([6.6, 6.8])
            .all(|(a, b)| (a - b).abs() < 1e-5));
        let pixel = |walls: &[[f32; 4]], at: [f32; 2]| {
            let x = ((at[0] - floor.ends[0][0]) / floor.cell[0]) as usize;
            let y = ((at[1] - floor.ends[0][1]) / floor.cell[1]) as usize;
            let i = y * WIDTH + x;
            let packed = walls.as_flattened()[i / 2] as u32;
            (packed >> (8 + 8 * (i % 2))) & 255
        };
        let mut walls = vec![[0.; 4]; WALL_ROWS];
        Floor::pack_cottage(&plan, &standing, &hall, &mut walls);
        let downstairs = pixel(&walls, [10., -3.]);
        let upstairs = pixel(&walls, [11.6, -3.]);
        assert!(downstairs & 15 < 6);
        assert_eq!(downstairs >> 4, 15);
        assert_eq!(upstairs & 15, 15);
        assert!(upstairs >> 4 < 6);
        assert_eq!(
            pixel(&walls, [12., -1.]),
            255,
            "the deck is not a furniture shadow"
        );
        standing.remove(1);
        walls.fill([0.; 4]);
        Floor::pack_cottage(&plan, &standing, &hall, &mut walls);
        assert_eq!(pixel(&walls, [10., -3.]), downstairs);
        assert_eq!(
            pixel(&walls, [11.6, -3.]),
            255,
            "removed upstairs support has no occlusion"
        );
        // A one-storey hall uses the original full byte for each pixel.
        hall.between = None;
        walls.fill([0.; 4]);
        let mut single = walls.clone();
        Floor::pack_cottage(&plan, &standing, &hall, &mut walls);
        floor.pack(&mut single);
        assert_eq!(walls, single);
    }

    #[test]
    fn supports_are_tighter_and_darker_than_a_raised_tabletop() {
        let mut floor = Floor::new([[0., 0., 0.], [4., 4., 3.]]);
        floor.block([[0.9, 0.9, 0.], [1.1, 1.1, 0.7]]);
        floor.block([[2.6, 0.6, 0.72], [3.4, 1.4, 0.76]]);
        assert!(at(&floor, [1., 1.]) < 0.4);
        assert!((0.65..0.85).contains(&at(&floor, [3., 1.])));
        assert_eq!(at(&floor, [1.3, 1.]), 1.);
        assert!(at(&floor, [3.6, 1.]) < 0.99);
        // A rug or ceiling never paints over the rest of the room.
        floor.block([[0., 0., 0.], [4., 4., 0.02]]);
        floor.block([[0., 0., 2.4], [4., 4., 2.5]]);
        assert_eq!(at(&floor, [2., 3.]), 1.);
    }

    #[test]
    fn city_counter_and_wall_contact_follow_rotated_damage_members() {
        let building = Building {
            center: [5., -3.],
            turn: 1,
            width: 5.,
            depth: 4.,
            floors: 1,
            trade: city::Trade::Books,
            key: 237,
            lot: 0,
        };
        let [a, b] = [
            building.point(-building.width, -building.depth),
            building.point(building.width, building.depth),
        ];
        let floor_height = building.floor(0);
        let ends = [[a[0], a[1], floor_height], [b[0], b[1], building.floor(1)]];
        let mut counter = None;
        let mut wall = None;
        building.parts(|part, p| {
            if p.base == floor_height {
                if part == Part::Counter {
                    counter = Some(p);
                }
                if matches!(
                    part,
                    Part::Wall {
                        side: 0,
                        door: false
                    }
                ) {
                    wall = Some(p);
                }
            }
        });
        let counter = counter.unwrap();
        let wall = wall.unwrap();
        let at_counter = building.point(
            (counter.x0 + counter.x1) * 0.5,
            (counter.y0 + counter.y1) * 0.5,
        );
        let at_wall = building.point((wall.x0 + wall.x1) * 0.5, wall.y1 + 0.025);
        let at_door = building.point(0., -building.depth + 0.09);
        let whole = Floor::city(ends, &[building], &Damage::default());
        assert!(at(&whole, at_counter) < 0.5);
        assert!(at(&whole, at_wall) < 0.7);
        assert_eq!(at(&whole, at_door), 1.);
        let mut bytes = vec![0; usize::from(counter.member.max(wall.member)) / 4 + 1];
        for member in [counter.member, wall.member] {
            let i = usize::from(member);
            bytes[i / 4] |= 3 << (2 * (i % 4));
        }
        let ruined = Floor::city(ends, &[building], &Damage::read(&bytes));
        assert_eq!(at(&ruined, at_counter), 1.);
        assert!(at(&ruined, at_wall) > at(&whole, at_wall));
    }

    #[test]
    fn cottage_bakes_the_surviving_voxels_and_leaves_empty_floor_clear() {
        let mut plan = Plan::new(Frame::level([9., -4., 0.]));
        let hall = Hall {
            frame: 0,
            from: [0; 3],
            to: [4000, 4000, 3000],
            pitch: 0.,
            between: None,
            ahead: None,
        };
        plan.seats.push(Seat::of(
            [1000, 1000, 0],
            [800, 120, 600],
            [2, 1, 1],
            Material::Oak,
        ));
        plan.seats
            .push(Seat::new([0, 0, 0], [4000, 4000, 40], Material::Pine));
        plan.seats
            .push(Seat::new([2800, 2800, 0], [500, 500, 800], Material::Glass));
        let mut pieces: Vec<_> = (0..plan.seats.len() as u16)
            .map(|i| plan.whole(i))
            .collect();
        let whole = Floor::cottage(&plan, &pieces, &hall);
        assert!(at(&whole, [10.2, -2.94]) < 0.4);
        assert!(at(&whole, [10.6, -2.94]) < 0.4);
        assert_eq!(at(&whole, [12., -0.99]), 1.);
        pieces[0].cells.take(0);
        let damaged = Floor::cottage(&plan, &pieces, &hall);
        assert_eq!(at(&damaged, [10.2, -2.94]), 1.);
        assert!(at(&damaged, [10.6, -2.94]) < 0.4);
        let authored =
            distributed_game_world::masonry::cottage::cottage(237, Frame::level([0.; 3]));
        let standing: Vec<_> = (0..authored.seats.len() as u16)
            .map(|i| authored.whole(i))
            .collect();
        let actual = Floor::cottage(&authored, &standing, &authored.halls[0]);
        assert!(actual.pixels.iter().any(|&p| p < 0.5));
        assert!(actual.pixels.iter().filter(|&&p| p > 0.99).count() > PIXELS / 4);
    }
}
