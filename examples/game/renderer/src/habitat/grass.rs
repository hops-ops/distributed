//! A half-metre page of root conditions per room. Blades never have to
//! cross the Wasm boundary. The view only selects prefixes of these tiles.
use super::fields::FieldPlan;
use crate::{architecture::SettlementPlan, hydrology::water_depth, room_window::MAX_ROOMS};
use distributed_game_world::{grass::Stand, water::coast::Coast};
use game_sim::{
    arena::HALF,
    mobpit::{
        living::Sites,
        meadow::{self, Clearings},
        PitRoomContext, PitRoomLayout, RoomTerrain, ROOM_SIZE, TERRAIN_CELL,
    },
};
use std::sync::Arc;

pub(crate) const TILES: usize = 16;
pub(crate) const WIDTH: f32 = ROOM_SIZE / TILES as f32;
pub(crate) const HALF_DIAGONAL: f32 = WIDTH * std::f32::consts::FRAC_1_SQRT_2;
pub(crate) const SIDE: usize = (ROOM_SIZE / TERRAIN_CELL) as usize + 1;
const CELLS: usize = (SIDE - 1) / TILES;
pub(crate) const PAGE_BYTES: usize = SIDE * SIDE * 8;
const _: () = assert!(SIDE == 81 && CELLS == 5 && TILES == 16 && MAX_ROOMS == 25);

/// Live rooms form at most one five-by-five window. A departing room
/// releases its slot before its successor uploads a new page.
pub(crate) fn slot(x: i32, y: i32) -> usize {
    (x.rem_euclid(5) + y.rem_euclid(5) * 5) as usize
}

pub(crate) struct Tile {
    pub index: u8,
    pub height: f32,
    pub radius: f32,
    pub cover: f32,
    /// Whether some of it is mown.
    pub lawn: bool,
}

impl Tile {
    pub fn center(&self) -> [f32; 2] {
        let i = self.index as usize;
        [i % TILES, i / TILES].map(|v| (v as f32 + 0.5) * WIDTH - HALF)
    }
}

#[derive(Default)]
pub(crate) struct Survey {
    pub tiles: Vec<Tile>,
    /// Lowest and highest x and y of what is mown.
    pub lawn: Option<[[f32; 2]; 2]>,
    base: Arc<[u8]>,
    pub upload: Option<Arc<[u8]>>,
}

impl Survey {
    pub(crate) fn new(
        ctx: &PitRoomContext,
        layout: &PitRoomLayout,
        terrain: &RoomTerrain,
        settlement: &SettlementPlan,
        sites: &Sites,
        fields: &FieldPlan,
        coast: &Coast,
    ) -> Self {
        let clear = Clearings::new(layout, &settlement.village, &settlement.roads, sites);
        // Read the same vertices and apron normals as visible_terrain.
        // surface() rejects a whole cut quad, including its valid corners.
        // Reject those quads once in the compute pass instead of enlarging
        // a trench by a second cell along its south and west sides.
        let start = |min: f32| ((-HALF - min) / TERRAIN_CELL).round() as usize;
        let (x0, y0) = (start(terrain.min_x), start(terrain.min_y));
        let nx = usize::from(terrain.nx);
        if terrain.cell != TERRAIN_CELL
            || x0 + SIDE > nx
            || y0 + SIDE > usize::from(terrain.ny)
            || terrain.heights.len() < nx * usize::from(terrain.ny)
        {
            return Self::default();
        }
        let mut bytes = Vec::with_capacity(PAGE_BYTES);
        for j in 0..SIDE {
            for i in 0..SIDE {
                let [x, y] = [i, j].map(|v| v as f32 * TERRAIN_CELL - HALF);
                let (row, col) = (y0 + j, x0 + i);
                let h = terrain.heights[row * nx + col];
                let dry = -water_depth(h);
                let mut stand = Stand::default();
                if h > -100.
                    && dry > -0.1
                    && layout.pattern != game_sim::mobpit::city::CITY
                    && layout.pattern != game_sim::mobpit::CAVERN
                {
                    let point = [x, y];
                    let clearance = clear.cover(point, |margin| fields.contains(point, margin));
                    if clearance > 0. {
                        let [a, b, c] = meadow::vertex_normal(terrain, row, col);
                        let wild = meadow::stand(ctx, point, [-a / b, -c / b], h, clearance, coast);
                        stand = clear.mow(point, wild);
                    }
                }
                bytes.extend(h.to_le_bytes());
                bytes.extend(
                    [stand.cover, stand.length, stand.straw, stand.shade]
                        .map(|f| (f * 255.).round() as u8),
                );
            }
        }
        let base: Arc<[u8]> = bytes.into();
        Self {
            tiles: Self::tiles(&base, clear.lawn),
            lawn: clear.lawn,
            upload: Some(Arc::clone(&base)),
            base,
        }
    }

    /// The packed meadow is just 8 bytes per sample. Keep its dry-season
    /// survey and touch only the blades uprooted by the room's edits.
    pub(crate) fn excavate(
        &mut self,
        terrain: &RoomTerrain,
        cuts: &game_sim::mobpit::earth::Excavation,
        floors: &[[[f32; 2]; 2]],
    ) {
        if self.base.is_empty() {
            return;
        }
        let mut page = Arc::clone(&self.base);
        for [lo, hi] in floors {
            // Blades take their cover from the posts around them. None of those of a
            // blade below a floor has any.
            let near = |k: usize| {
                let post = |v: f32| (v + HALF) / TERRAIN_CELL;
                let [from, to] = [post(lo[k]).floor(), post(hi[k]).ceil()];
                from.max(0.) as usize..=to.min(SIDE as f32 - 1.) as usize
            };
            let data = Arc::make_mut(&mut page);
            for row in near(1) {
                for col in near(0) {
                    data[(row * SIDE + col) * 8 + 4..][..4].fill(0);
                }
            }
        }
        if !cuts.is_empty() {
            let data = Arc::make_mut(&mut page);
            for (i, [x, y], _) in cuts.posts() {
                // Physics includes a two-metre apron owned by the next
                // room. Its roots belong to that room's 81×81 page.
                if x.abs().max(y.abs()) > HALF {
                    continue;
                }
                if cuts.keeps_surface(i) {
                    continue;
                }
                let [col, row] = [x, y].map(|a| ((a + HALF) / TERRAIN_CELL) as usize);
                let at = (row * SIDE + col) * 8;
                data[at..at + 4].copy_from_slice(&terrain.heights[i].to_le_bytes());
                data[at + 4..at + 8].fill(0);
            }
        }
        self.tiles = Self::tiles(&page, self.lawn);
        self.upload = Some(page);
    }

    /// Coarse local ground cover, as sampled for the blade budget.
    pub(crate) fn cover_at(&self, point: [f32; 2]) -> f32 {
        if point.iter().any(|v| !(-HALF..HALF).contains(v)) {
            return 0.;
        }
        let [x, y] = point.map(|v| ((v + HALF) / WIDTH) as usize);
        let index = (y * TILES + x) as u8;
        self.tiles
            .binary_search_by_key(&index, |tile| tile.index)
            .ok()
            .map_or(0., |i| self.tiles[i].cover)
    }

    fn tiles(bytes: &[u8], lawn: Option<[[f32; 2]; 2]>) -> Vec<Tile> {
        let mut tiles = Vec::with_capacity(TILES * TILES);
        for index in 0..TILES * TILES {
            let start = (index % TILES + (index / TILES) * SIDE) * CELLS;
            let (mut low, mut high, mut cover) = (f32::MAX, f32::MIN, 0u8);
            for row in 0..=CELLS {
                for col in 0..=CELLS {
                    let offset = (start + row * SIDE + col) * 8;
                    let h = f32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap());
                    if h > -100. {
                        low = low.min(h);
                        high = high.max(h);
                        cover = cover.max(bytes[offset + 4]);
                    }
                }
            }
            if cover > 0 {
                // The height range is fixed for the life of the page. The
                // view only adds the current grass length to this bound.
                let half_height = (high - low) * 0.5 + 0.48;
                let from = [index % TILES, index / TILES].map(|v| v as f32 * WIDTH - HALF);
                let meets = |[min, max]: [[f32; 2]; 2]| {
                    (0..2).all(|k| min[k] < from[k] + WIDTH && from[k] < max[k])
                };
                tiles.push(Tile {
                    lawn: lawn.is_some_and(meets),
                    index: index as u8,
                    height: (low + high) * 0.5 + 0.48,
                    radius: HALF_DIAGONAL.hypot(half_height + 0.014),
                    cover: cover as f32 / 255.,
                });
            }
        }
        tiles
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::{drainage, pit_room, terrain, DEFAULT_SEED};
    use std::collections::HashSet;

    #[test]
    fn growth_and_compaction_shader_validates() {
        use naga::valid::{Capabilities, ValidationFlags, Validator};
        let warnings = game_sim::mobpit::MAX_MOBS * MAX_ROOMS;
        let frame = include_str!("../render/grass/frame.wgsl")
            .replace("WARNING_CAPACITY", &warnings.to_string());
        let lawn = format!("const LAWN:f32={:?};", game_sim::mobpit::meadow::LAWN);
        let common = [
            include_str!("../render/climate.wgsl"),
            distributed_game_world::grass::BLADES,
            &frame,
            &lawn,
        ]
        .join("\n")
        .replace("@group(1)", "@group(0)");
        let source = [
            &common,
            include_str!("../render/fire_ground.wgsl"),
            include_str!("../render/grass/verge.wgsl"),
            include_str!("../render/grass/grow.wgsl"),
            include_str!("../render/grass/pack.wgsl"),
        ]
        .join("\n");
        let shader = naga::front::wgsl::parse_str(&source)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
        Validator::new(ValidationFlags::all(), Capabilities::empty())
            .validate(&shader)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
    }

    #[test]
    fn signed_room_window_reuses_only_vacated_pages() {
        for (x, y) in [(-1, 2), (-873_421, 991_514), (0, 0)] {
            let pages: HashSet<_> = (-2..=2)
                .flat_map(|a| (-2..=2).map(move |b| slot(x + a, y + b)))
                .collect();
            assert_eq!(pages, (0..MAX_ROOMS).collect());
            assert_eq!(slot(x - 2, y), slot(x + 3, y));
        }
    }

    #[test]
    fn doorway_damage_stops_at_the_page_edge_on_all_four_sides() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: 0,
            y: 0,
        };
        for (_, (dx, dy)) in game_sim::mobpit::DOORWAYS {
            let mut room = game_sim::mobpit::RoomMovement::new(ctx);
            let (x, y) = (19.8 * dx as f32, 19.8 * dy as f32);
            let z = room.terrain().surface(x, y).unwrap().0;
            assert!(room.excavate([x, y, z]));
            let cuts = room.cuts();
            assert!(cuts
                .posts()
                .any(|(_, [x, y], _)| x.abs().max(y.abs()) > HALF));
            let mut page = Survey {
                base: vec![1u8; PAGE_BYTES].into(),
                ..Default::default()
            };
            page.excavate(&room.terrain(), cuts, &[]);
            for (i, sample) in page.upload.unwrap().as_chunks::<8>().0.iter().enumerate() {
                let [u, v] = [i % SIDE, i / SIDE].map(|n| n as f32 * TERRAIN_CELL - HALF);
                assert_eq!(
                    sample[4..] == [0; 4],
                    cuts.vertex_depth(u, v) > 0.,
                    "{dx},{dy} at {u},{v}"
                );
            }
        }
    }

    #[test]
    fn a_charge_clips_the_grass_page_only_above_excavated_posts() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: 2,
            y: -7,
        };
        let bed = terrain(&ctx);
        let layout = pit_room(&ctx);
        let sites = Sites::new(&ctx, &layout, &bed);
        let settlement = crate::architecture::settlement_plan(&ctx, &layout, &bed, &sites, false);
        let fields = FieldPlan::survey(&ctx, &layout, &bed, &sites, &settlement.roads, None);
        let coast = drainage::coast(ctx.seed, (ctx.x, ctx.y));
        let mut page = Survey::new(&ctx, &layout, &bed, &settlement, &sites, &fields, &coast);
        assert!(!page.tiles.is_empty());
        for tile in &page.tiles {
            assert_eq!(page.cover_at(tile.center()), tile.cover);
        }
        assert_eq!(page.cover_at([HALF, 0.]), 0.);
        let before = page.upload.take().unwrap();
        let position = |i: usize| [i % SIDE, i / SIDE].map(|n| n as f32 * TERRAIN_CELL - HALF);
        let mut room = game_sim::mobpit::RoomMovement::new(ctx);
        let (i, root) = before
            .as_chunks::<8>()
            .0
            .iter()
            .enumerate()
            .find(|(i, p)| p[4] > 100 && position(*i).iter().all(|v| v.abs() < 15.))
            .unwrap();
        let [x, y] = position(i);
        assert!(room.excavate([x, y, f32::from_le_bytes(root[..4].try_into().unwrap())]));
        let lowered = room.terrain();
        page.excavate(&lowered, room.cuts(), &[]);
        let after = page.upload.take().unwrap();
        let mut scraped = 0;
        for (i, (a, b)) in before
            .as_chunks::<8>()
            .0
            .iter()
            .zip(after.as_chunks::<8>().0)
            .enumerate()
        {
            let [x, y] = position(i);
            if room.cuts().vertex_depth(x, y) > 0. {
                assert_eq!(b[4..], [0; 4]);
                assert_eq!(
                    f32::from_le_bytes(b[..4].try_into().unwrap()),
                    lowered.surface(x, y).unwrap().0
                );
                scraped += usize::from(a[4] > 0);
            } else {
                assert_eq!(a, b);
            }
        }
        assert!(scraped > 0);
        page.excavate(&bed, &Default::default(), &[]);
        assert_eq!(page.upload.unwrap(), before);
    }

    #[test]
    fn blades_stand_closer_where_the_lawn_of_a_house_is() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: 1,
            y: 2,
        };
        let bed = terrain(&ctx);
        let layout = pit_room(&ctx);
        let sites = Sites::new(&ctx, &layout, &bed);
        let settlement = crate::architecture::settlement_plan(&ctx, &layout, &bed, &sites, false);
        let fields = FieldPlan::survey(&ctx, &layout, &bed, &sites, &settlement.roads, None);
        let coast = drainage::coast(ctx.seed, (ctx.x, ctx.y));
        let survey = Survey::new(&ctx, &layout, &bed, &settlement, &sites, &fields, &coast);
        let [min, max] = survey.lawn.expect("a house stands here");
        for tile in &survey.tiles {
            let index = usize::from(tile.index);
            let middle = [index % TILES, index / TILES].map(|v| (v as f32 + 0.5) * WIDTH - HALF);
            let apart = (0..2).map(|k| (min[k] - middle[k]).max(middle[k] - max[k]));
            assert_eq!(tile.lawn, apart.fold(f32::MIN, f32::max) < WIDTH / 2.);
        }
        assert!(survey.tiles.iter().any(|tile| tile.lawn));
        assert!(survey.tiles.iter().any(|tile| !tile.lawn));
    }

    /// Worn earth lies where something stands: no blade grows there, and what
    /// lies in the open is no part of it.
    #[test]
    fn the_ground_is_worn_only_where_no_grass_grows() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: -1,
            y: 2,
        };
        let bed = terrain(&ctx);
        let layout = pit_room(&ctx);
        let sites = Sites::new(&ctx, &layout, &bed);
        let settlement = crate::architecture::settlement_plan(&ctx, &layout, &bed, &sites, false);
        let clear = Clearings::new(&layout, &settlement.village, &settlement.roads, &sites);
        let garden = sites.garden.expect("a garden");
        assert!(clear.taken(garden.center));
        let side = 2 * HALF as usize;
        let open = (0..side * side)
            .map(|i| [i % side, i / side].map(|v| v as f32 + 0.5 - HALF))
            .filter(|&p| {
                let cover = clear.cover(p, |_| false);
                assert!(!clear.taken(p) || cover == 0., "{p:?}");
                cover == 1.
            });
        assert!(open.count() > 100);
    }

    #[test]
    fn surveyed_blades_follow_land_around_paving_holes_and_rivers() {
        for (x, y) in [(2, -7), (-9, 3), (4, -4), (6, 8), (10, -7)] {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let bed = terrain(&ctx);
            let drawn = crate::terrain_mesh::visible_terrain(&bed);
            let layout = pit_room(&ctx);
            let sites = Sites::new(&ctx, &layout, &bed);
            let settlement =
                crate::architecture::settlement_plan(&ctx, &layout, &bed, &sites, false);
            let fields = FieldPlan::survey(&ctx, &layout, &bed, &sites, &settlement.roads, None);
            let coast = drainage::coast(ctx.seed, (x, y));
            let survey = Survey::new(&ctx, &layout, &bed, &settlement, &sites, &fields, &coast);
            let bytes = survey.upload.unwrap();
            assert_eq!(bytes.len(), PAGE_BYTES);
            let mut count = 0;
            let mut ground = super::super::coastal_samples(&ctx, &layout, &drawn.positions, &coast);
            for (k, p) in bytes.as_chunks::<8>().0.iter().enumerate() {
                let (_, turf, _) = ground.next().unwrap();
                let h = f32::from_le_bytes(p[..4].try_into().unwrap());
                assert_eq!(if h < -100. { 0. } else { h }, drawn.positions[k * 3 + 1]);
                if p[4] == 0 {
                    continue;
                }
                // The distant turf must match every surviving blade page,
                // including at a low-density edge or a salty shoreline.
                assert_eq!(turf.map(|v| (v * 255.).round() as u8), p[6..8]);
                let [x, y] = [k % SIDE, k / SIDE].map(|v| v as f32 * TERRAIN_CELL - HALF);
                assert!(h > -100.);
                assert!(water_depth(h) < 0.1 && !settlement.roads.covers([x, y]));
                assert!(
                    coast.sand([x, y], -water_depth(h), meadow::climate(&ctx, x, y).patch) < 0.38
                );
                count += 1;
            }
            assert!(ground.next().is_none());
            // Open Channel is mostly sea and mineral banks. It should have
            // small islands of grass, unlike the three inland landscapes.
            if (x, y) == (6, 8) {
                assert!((1..500).contains(&count));
            } else if (x, y) == (10, -7) {
                let spawn = 49 * SIDE + 49;
                assert_eq!(bytes[spawn * 8 + 4], 0, "Shell Strand opens on bare sand");
            } else {
                assert!(count > 500, "pit.{x}.{y} only has {count} turf samples");
            }
            for tile in survey.tiles {
                assert!(tile.height.is_finite() && tile.radius >= HALF_DIAGONAL && tile.cover > 0.);
                assert!(tile.center().into_iter().all(|v| v.abs() < HALF));
            }
        }
    }
}
