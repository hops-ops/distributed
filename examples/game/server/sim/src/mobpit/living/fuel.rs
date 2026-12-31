//! Static combustible ground survey used by fire authority and rendering.
//! A coarse fire cell may contain both dry soil and non-burning structures
//! or water. Keep a stable anchor and sixteen local support samples.
use super::{
    altitude, fuel_moisture, grid, uv, world, PitRoomContext, PitRoomLayout, Sites, WaterField,
    ROOM_SIZE,
};
use crate::{
    arena::HALF,
    mobpit::{
        drainage::{coast, BASIN},
        meadow::{self, Clearings},
        roads::{settlement_recipes, RoadNetwork},
        terrain, village, RoomTerrain, DOORWAYS, DOOR_HALF,
    },
};
use distributed_game_world::{
    combustion::FuelCell,
    ecology::{
        woodland::{FuelBed, FuelMass, Scar, Woodland, CELLS, GRID},
        MAX_RISE,
    },
    grass::Stand,
    settlement::Recipe,
};

const SIDE: usize = 4;
const SAMPLES: usize = SIDE * SIDE;
const CELL: f32 = ROOM_SIZE / GRID as f32;
const STEP: f32 = CELL / SIDE as f32;
const DRY: f32 = -BASIN.bank - 0.03;
const EMPTY: f32 = f32::NEG_INFINITY;
const WATER_MARGIN: f32 = 0.02;
const MIN_STAND: f32 = 0.5 / 255.;

#[derive(Clone, Copy, Debug)]
pub struct FuelSample {
    pub point: [f32; 2],
    pub altitude: f32,
    pub elevation: f32,
    /// Fuel cell and one-metre index in row-major order.
    pub index: usize,
    pub local: usize,
    /// Equilibrium dead-fuel moisture before rain, melt and dousing.
    pub moisture: f32,
    low: f32,
}

impl FuelSample {
    /// Reject a flooded channel even when its centre lies above the water.
    pub fn dry_at(self, field: WaterField) -> bool {
        self.low > field.at(uv(self.point)) + WATER_MARGIN
    }
}

#[derive(Clone, Copy)]
struct SampleBed {
    stand: Stand,
    altitude: f32,
    moisture: f32,
    low: f32,
    litter: f32,
    wood: f32,
    crop: f32,
}

impl Default for SampleBed {
    fn default() -> Self {
        Self {
            stand: Stand::default(),
            altitude: 0.,
            moisture: 0.,
            low: EMPTY,
            litter: 0.,
            wood: 0.,
            crop: 0.,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct FuelSite {
    pub point: [f32; 2],
    pub altitude: f32,
    pub elevation: f32,
    pub cover: f32,
    pub tree: bool,
    moisture: f32,
    scale: f32,
}

impl FuelSite {
    pub fn volume(self, heat: f32) -> [f32; 2] {
        [
            (0.57 + heat * 1.05) * self.scale,
            (0.79 + heat * 1.43 + if self.tree { 1.12 } else { 0. }) * self.scale,
        ]
    }

    pub fn cell(self, ctx: &PitRoomContext, centre: [f32; 2], biome: u8) -> FuelCell {
        let s = grid::noise(
            ctx.seed,
            151,
            (ctx.x, ctx.y),
            ((centre[0] + 20.) * 0.8, (centre[1] + 20.) * 0.8),
            4,
        );
        let fertile = biome == 2 || biome == 3;
        FuelCell {
            elevation: self.elevation.into(),
            fuel: self.cover * (0.70 + 0.30 * s),
            fuel_rate: if fertile {
                0.62 + s * 0.21
            } else {
                0.46 + s * 0.14
            },
            moisture: self.moisture,
            char_threshold: 0.37,
        }
    }
}

/// One shared fuel survey per 1/32 of the year. A room first opened
/// halfway through a band must agree with its already-running neighbor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FuelSeason(u8);

impl FuelSeason {
    pub fn at(year: f32) -> Self {
        Self((year.rem_euclid(1.) * 32.) as u8)
    }

    fn midpoint(self) -> f32 {
        (f32::from(self.0) + 0.5) / 32.
    }
}

pub struct FuelSurvey {
    pub sites: [FuelSite; CELLS],
    samples: [[f32; SAMPLES]; CELLS],
    beds: Vec<[SampleBed; SAMPLES]>,
    wood_roots: Vec<(usize, usize, [f32; 2])>,
}

fn cell_center(i: usize) -> [f32; 2] {
    [i % GRID, i / GRID].map(|n| (n as f32 + 0.5) * CELL - HALF)
}

fn sample_point(i: usize, j: usize) -> [f32; 2] {
    let centre = cell_center(i);
    let offset = [j % SIDE, j / SIDE].map(|n| (n as f32 + 0.5) * STEP - CELL * 0.5);
    [centre[0] + offset[0], centre[1] + offset[1]]
}

fn sample_number(index: usize, point: [f32; 2]) -> usize {
    let centre = cell_center(index);
    let axis =
        |i: usize| (((point[i] - centre[i] + CELL * 0.5) / STEP).floor() as usize).min(SIDE - 1);
    axis(0) + axis(1) * SIDE
}

fn walled([x, y]: [f32; 2], open: u8) -> bool {
    let edge = HALF - STEP * 0.5;
    if x.abs() >= edge && y.abs() >= edge {
        return true;
    }
    DOORWAYS.iter().any(|&(bit, (dx, dy))| {
        let facing = x * dx as f32 + y * dy as f32;
        let along = x * dy as f32 + y * dx as f32;
        open & bit == 0 && facing >= edge && along.abs() + STEP * 0.5 > DOOR_HALF
    })
}

fn paving_in_square([x, y]: [f32; 2], roads: &RoadNetwork) -> bool {
    // The 1 m support square contains four of the half-metre road tiles.
    let quarter = STEP * 0.25;
    [-quarter, quarter].into_iter().any(|dy| {
        [-quarter, quarter]
            .into_iter()
            .any(|dx| roads.covers([x + dx, y + dy]))
    })
}

impl FuelSurvey {
    pub fn new(
        ctx: &PitRoomContext,
        layout: &PitRoomLayout,
        sites: Sites,
        ground: impl Fn(f32, f32) -> Option<f32>,
    ) -> Self {
        let terrain = terrain(ctx);
        let recipes = settlement_recipes(ctx, layout, &terrain);
        let roads = RoadNetwork::for_room(layout, &terrain, &recipes, &sites);
        Self::build(ctx, layout, sites, &terrain, &roads, &recipes, ground)
    }

    /// Reuse the exact terrain and, when available, its canonical settlement mask.
    pub fn from_terrain(
        ctx: &PitRoomContext,
        layout: &PitRoomLayout,
        sites: Sites,
        terrain: &RoomTerrain,
        roads: Option<&RoadNetwork>,
    ) -> Self {
        let recipes = settlement_recipes(ctx, layout, terrain);
        let owned;
        let roads = if let Some(roads) = roads {
            roads
        } else {
            owned = RoadNetwork::for_room(layout, terrain, &recipes, &sites);
            &owned
        };
        Self::build(ctx, layout, sites, terrain, roads, &recipes, |x, y| {
            terrain.surface(x, y).map(|(height, _)| height)
        })
    }

    fn build(
        ctx: &PitRoomContext,
        layout: &PitRoomLayout,
        sites: Sites,
        terrain: &RoomTerrain,
        roads: &RoadNetwork,
        recipes: &[Recipe],
        ground: impl Fn(f32, f32) -> Option<f32>,
    ) -> Self {
        let ledges: Vec<_> = sites.ledge().collect();
        let village = village::sites(layout, recipes, terrain);
        let settled_trees = || {
            layout
                .obstacles
                .iter()
                .zip(recipes)
                .filter_map(|(obstacle, recipe)| {
                    (*recipe == Recipe::Tree).then_some((
                        [obstacle.x, obstacle.y],
                        (0.70 + obstacle.r * 0.75).min(2.1),
                    ))
                })
        };
        let high = BASIN.level() + MAX_RISE + 0.025;
        let solid = |p: [f32; 2], margin: f32| {
            let [x, y] = p;
            let rect = |x0: f32, y0: f32, x1: f32, y1: f32| {
                x + margin >= x0 && x - margin <= x1 && y + margin >= y0 && y - margin <= y1
            };
            let disk = |q: [f32; 2], radius: f32| {
                ((x - q[0]).abs() - margin).max(0.).powi(2)
                    + ((y - q[1]).abs() - margin).max(0.).powi(2)
                    <= radius.powi(2)
            };
            layout
                .obstacles
                .iter()
                .zip(recipes)
                .zip(&village)
                .any(|((o, recipe), village)| {
                    *recipe != Recipe::Tree && village.is_none() && disk([o.x, o.y], o.r)
                })
                || layout.holes.iter().any(|h| rect(h.x0, h.y0, h.x1, h.y1))
                || layout.ramps.iter().any(|r| rect(r.x0, r.y0, r.x1, r.y1))
                || layout
                    .platforms
                    .iter()
                    .any(|r| rect(r.x0, r.y0, r.x1, r.y1))
                || sites.smithy.is_some_and(|p| disk(p, 0.92))
                || ledges.iter().any(|&(p, r, _)| disk(p, r))
        };
        let dry = |p: [f32; 2], margin| {
            (!solid(p, margin))
                .then(|| ground(p[0], p[1]))
                .flatten()
                .filter(|h| h.is_finite() && *h >= DRY)
        };
        let coast = coast(ctx.seed, (ctx.x, ctx.y));
        let clear = Clearings::new(layout, &village, roads, &sites);
        let mut samples = [[EMPTY; SAMPLES]; CELLS];
        let mut beds = vec![[SampleBed::default(); SAMPLES]; CELLS];
        for (i, heights) in samples.iter_mut().enumerate() {
            for (j, h) in heights.iter_mut().enumerate() {
                let point @ [x, y] = sample_point(i, j);
                if walled(point, layout.open) || paving_in_square(point, roads) {
                    continue;
                }
                let Some(elevation) = dry(point, STEP * 0.5) else {
                    continue;
                };
                // The half-metre terrain survey includes the edges and the
                // middle of the square. A wet vertex cuts this contact site.
                let offsets = [-STEP * 0.5, 0., STEP * 0.5];
                let low = offsets
                    .into_iter()
                    .flat_map(|dy| {
                        offsets.map(|dx| {
                            ground(x + dx, y + dy)
                                .filter(|h| h.is_finite())
                                .unwrap_or(EMPTY)
                        })
                    })
                    .fold(elevation, f32::min);
                if low < DRY {
                    continue;
                }
                let slope = terrain.surface(x, y).map_or([0.; 2], |(_, slope)| {
                    let col = ((x - terrain.min_x) / terrain.cell).round() as usize;
                    let row = ((y - terrain.min_y) / terrain.cell).round() as usize;
                    let [a, b, c] = meadow::vertex_normal(terrain, row, col);
                    if b > 0. {
                        [-a / b, -c / b]
                    } else {
                        slope
                    }
                });
                let clearance = clear.cover(point, |_| false);
                let wild = meadow::stand(ctx, point, slope, elevation, clearance, &coast);
                let stand = clear.mow(point, wild);
                let moisture = fuel_moisture(layout.biome)
                    + 0.06 * stand.shade
                    + 0.09 * (1. - (low - BASIN.level()).max(0.) / 0.45).max(0.);
                beds[i][j] = SampleBed {
                    stand,
                    low,
                    moisture,
                    altitude: altitude(ctx.seed, world(ctx, point)),
                    ..Default::default()
                };
                if stand.cover >= MIN_STAND {
                    *h = elevation;
                }
            }
        }
        let trees = sites
            .tree
            .into_iter()
            .map(|p| (p, 1.65))
            .chain(settled_trees());
        let crops = sites
            .garden
            .into_iter()
            .flat_map(|g| (0..3).map(move |n| (g.plot(n), 0.44)));
        let mut wood_roots = Vec::new();
        for ((point, amount), tree) in trees.map(|p| (p, true)).chain(crops.map(|p| (p, false))) {
            let i = Scar::index(uv(point));
            let j = sample_number(i, point);
            let slot = &mut beds[i][j];
            if slot.low < DRY || dry(point, 0.).is_none() {
                continue;
            }
            if tree {
                wood_roots.push((i, j, point));
                slot.wood += amount;
                slot.litter += 0.24 * amount;
                slot.moisture = slot.moisture.max(fuel_moisture(layout.biome) + 0.045);
            } else {
                slot.crop += amount;
                slot.litter += 0.12 * amount;
            }
            let [x, y] = sample_point(i, j);
            samples[i][j] = ground(x, y).unwrap_or(EMPTY);
        }
        let sites = std::array::from_fn(|i| {
            let centre = cell_center(i);
            let belongs = |p| Scar::index(uv(p)) == i;
            let protected = sites
                .tree
                .into_iter()
                .map(|p| (p, true, 0.38))
                .chain(
                    sites
                        .garden
                        .into_iter()
                        .flat_map(|g| (0..3).map(move |n| (g.plot(n), false, 0.28))),
                )
                .chain(settled_trees().map(|(point, _)| (point, true, 0.30)))
                .find_map(|(p, tree, cover)| {
                    (belongs(p) && samples[i][sample_number(i, p)].is_finite())
                        .then(|| dry(p, 0.))
                        .flatten()
                        .map(|h| (p, h, tree, cover))
                });
            let mut cover =
                samples[i].iter().filter(|h| h.is_finite()).count() as f32 / SAMPLES as f32;
            let (point, elevation, tree) = if let Some((point, elevation, tree, minimum)) =
                protected
            {
                cover = cover.max(minimum);
                (point, elevation, tree)
            } else {
                let score = |p: [f32; 2], h: f32| {
                    h.min(high) - 0.08 * ((p[0] - centre[0]).powi(2) + (p[1] - centre[1]).powi(2))
                };
                let middle = SIDE / 2 * (SIDE + 1);
                let mut best = dry(centre, 0.25)
                    .filter(|_| samples[i][middle].is_finite())
                    .map(|h| (centre, h));
                for (j, &h) in samples[i].iter().enumerate().filter(|(_, h)| h.is_finite()) {
                    let p = sample_point(i, j);
                    if best.is_none_or(|(old, level)| score(p, h) > score(old, level)) {
                        best = Some((p, h));
                    }
                }
                // Broad, dry ground can support a less regular ignition pattern.
                // Keep the existing anchor for mixed cells, flood margins and
                // protected vegetation. The offset stays within the four
                // surveyed samples next to the centre.
                if cover == 1. && best.is_some_and(|(point, h)| point == centre && h >= high) {
                    let point = std::array::from_fn(|axis| {
                        let salt = 12401 + 2 * i as u32 + axis as u32;
                        let offset = grid::unit(grid::mix(ctx.seed, salt, ctx.x, ctx.y));
                        centre[axis] + 1.26 * (offset - 0.5)
                    });
                    let axis = |n: usize| SIDE / 2 - usize::from(point[n] < centre[n]);
                    let sample = axis(0) + axis(1) * SIDE;
                    if let Some(h) =
                        dry(point, 0.25).filter(|h| *h >= high && samples[i][sample] >= high)
                    {
                        best = Some((point, h));
                    }
                }
                let (point, elevation) = best.unwrap_or((centre, -100.));
                if elevation >= DRY {
                    cover = cover.max(1. / SAMPLES as f32);
                }
                (point, elevation, false)
            };
            let id = grid::mix(ctx.seed, 9973 + i as u32, ctx.x, ctx.y);
            FuelSite {
                point,
                altitude: altitude(ctx.seed, world(ctx, point)),
                elevation,
                cover,
                tree,
                moisture: beds[i][sample_number(i, point)]
                    .moisture
                    .max(fuel_moisture(layout.biome)),
                scale: 0.88 + grid::unit(id) * 0.27,
            }
        });
        Self {
            sites,
            samples,
            beds,
            wood_roots,
        }
    }

    pub fn at(&self, point: [f32; 2]) -> FuelSite {
        self.sites[Scar::index(uv(point))]
    }

    /// The existing one-metre support heights, ordered by local y then x.
    /// A missing or obstructed support sample has a height of negative infinity.
    pub fn support_samples(&self, index: usize) -> Option<&[f32; SAMPLES]> {
        self.samples.get(index)
    }

    /// One-metre bed geometry. Points use the room's local axes.
    pub fn sample(&self, index: usize, local: usize) -> Option<FuelSample> {
        let elevation = *self.samples.get(index)?.get(local)?;
        let bed = self.beds[index][local];
        elevation.is_finite().then(|| FuelSample {
            point: sample_point(index, local),
            altitude: bed.altitude,
            elevation,
            index,
            local,
            moisture: bed.moisture,
            low: bed.low,
        })
    }

    pub fn sample_at(&self, point: [f32; 2]) -> Option<FuelSample> {
        if point.into_iter().any(|p| !(-HALF..HALF).contains(&p)) {
            return None;
        }
        let index = Scar::index(uv(point));
        self.sample(index, sample_number(index, point))
    }

    /// One canonical surface for live simulation, seasonal updates and replays.
    pub fn apply(&self, woods: &mut Woodland, ctx: PitRoomContext, season: FuelSeason) {
        let origin = [ctx.x, ctx.y].map(|axis| axis * ROOM_SIZE as i32);
        let year = season.midpoint();
        woods.set_landscape(origin, ctx.seed, year, |i| self.fuel_bed(i, year));
    }

    fn fuel_bed(&self, index: usize, year: f32) -> FuelBed {
        let Some(beds) = self.beds.get(index) else {
            return FuelBed::default();
        };
        FuelBed {
            elevation: self.samples[index],
            mass: self.fuel_composition(index, year),
            moisture: beds.map(|bed| bed.moisture),
        }
    }

    /// Exact woody root assigned to a supported metre. The room's orchard
    /// takes precedence if two roots share a support square.
    pub fn wood_root(&self, index: usize, local: usize) -> Option<[f32; 2]> {
        self.wood_roots
            .iter()
            .find_map(|&(i, j, point)| (i == index && j == local).then_some(point))
    }

    /// Initial standing and fallen dry mass at each site, from the shared
    /// seasonal stand. Weather is applied separately during combustion.
    pub fn fuel_composition(&self, index: usize, year: f32) -> [FuelMass; SAMPLES] {
        let Some(samples) = self.support_samples(index) else {
            return [FuelMass::default(); SAMPLES];
        };
        let beds = &self.beds[index];
        std::array::from_fn(|j| {
            if !samples[j].is_finite() {
                return FuelMass::default();
            }
            let bed = beds[j];
            let turf = bed.stand.fuel(year);
            FuelMass {
                green: turf.green + 0.79 * bed.crop,
                cured: turf.cured + 0.21 * bed.crop,
                litter: turf.litter + bed.litter,
                wood: bed.wood,
            }
        })
    }

    /// Ground-level exposure to the actual flame, not the smoke volume.
    /// Inundated, obstructed and overhead support samples cannot burn a
    /// traveller. The cached one-metre samples bound work per actor.
    pub fn exposed(&self, point: [f32; 2], feet: f32, field: WaterField, heat: f32) -> bool {
        if heat <= 0.42 || point.into_iter().any(|p| !(-HALF..HALF).contains(&p)) {
            return false;
        }
        let index = Scar::index(uv(point));
        let site = self.sites[index];
        let Some(sample) = self.sample_at(point) else {
            return false;
        };
        let bed = sample.elevation;
        let level = field.at(uv(point));
        if site.cover <= 0.
            || !sample.dry_at(field)
            || feet <= level + 0.02
            || site.elevation <= field.at(uv(site.point))
        {
            return false;
        }
        let [width, rise] = site.volume(heat);
        let radius = width * 0.82 + 0.24;
        let top = site.elevation + 2. * rise * (0.077 + 0.52 * heat) * 1.1;
        (point[0] - site.point[0]).hypot(point[1] - site.point[1]) <= radius
            && feet >= site.elevation - 0.55
            && feet >= bed - 0.55
            && feet <= top
            && feet <= bed + 2.4
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobpit::{pit_room, Obstacle, Platform, RoomMovement, DEFAULT_SEED};

    #[test]
    fn fuel_surveys_share_a_season_across_activation_times_and_year_wrap() {
        for i in 0..32 {
            let start = i as f32 / 32.;
            let band = FuelSeason::at(start);
            assert_eq!(band, FuelSeason::at(start + 0.031));
            assert_eq!(band, FuelSeason::at(band.midpoint()));
            assert_ne!(band, FuelSeason::at(start + 1. / 32.));
        }
        assert_eq!(FuelSeason::at(0.), FuelSeason::at(1.));
    }

    fn open_room(ctx: &PitRoomContext) -> PitRoomLayout {
        let mut layout = pit_room(ctx);
        layout.open = 15;
        layout.obstacles.clear();
        layout.holes.clear();
        layout.ramps.clear();
        layout.platforms.clear();
        layout
    }

    fn fixture(
        ctx: &PitRoomContext,
        layout: &PitRoomLayout,
        sites: Sites,
        ground: impl Fn(f32, f32) -> Option<f32>,
    ) -> FuelSurvey {
        let mut field = terrain(ctx);
        for (i, height) in field.heights.iter_mut().enumerate() {
            let x = field.min_x + (i % usize::from(field.nx)) as f32 * field.cell;
            let y = field.min_y + (i / usize::from(field.nx)) as f32 * field.cell;
            *height = ground(x, y).unwrap_or(crate::mobpit::TERRAIN_HOLE);
        }
        let recipes = settlement_recipes(ctx, layout, &field);
        FuelSurvey::build(
            ctx,
            layout,
            sites,
            &field,
            &RoadNetwork::empty(0),
            &recipes,
            ground,
        )
    }

    #[test]
    fn static_fuel_and_contact_follow_the_exact_bed_and_swept_wet_cut() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: 2,
            y: -7,
        };
        let mut layout = open_room(&ctx);
        layout.obstacles = vec![Obstacle {
            x: 2.,
            y: 2.,
            r: 3.,
            look: 4,
        }];
        layout.platforms = vec![Platform {
            x0: 4.,
            y0: 0.,
            x1: 8.,
            y1: 4.,
            height: 4.,
        }];
        let orchard = [10.3, 10.6];
        let places = Sites {
            tree: Some(orchard),
            ..Default::default()
        };
        let fuel = fixture(&ctx, &layout, places, |x, _| {
            Some(if x == -10. { -0.04 } else { 0.24 })
        });
        let dry = WaterField([BASIN.level(); 4]);
        let flooded = WaterField([0.04; 4]);
        assert!(fuel.sample_at([2., 2.]).is_none());
        assert!(fuel.sample_at([6., 2.]).is_none());
        let sample = fuel.sample_at(orchard).unwrap();
        assert!(fuel.at(orchard).tree && sample.dry_at(dry));
        assert_eq!(fuel.at(orchard).point, orchard);
        let mass = fuel.fuel_composition(sample.index, 0.21);
        assert_eq!(mass[sample.local].wood, 1.65);
        assert_eq!(mass.iter().filter(|site| site.wood > 0.).count(), 1);
        assert!(!fuel.exposed(orchard, 3.8, dry, 1.));
        assert!(fuel.exposed(orchard, 0.24, dry, 1.));
        let edge = fuel.sample_at([-9.5, 10.5]).unwrap();
        assert_eq!(edge.elevation, 0.24);
        assert!(edge.dry_at(dry));
        assert!(!edge.dry_at(flooded));
        assert!(fuel.sample_at([-8.5, 10.5]).unwrap().dry_at(flooded));
        assert!(fuel.sample_at([HALF, 10.]).is_none());
    }

    #[test]
    fn dry_flat_anchors_vary_reproducibly_and_stay_in_supported_sites() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: -999_982,
            y: 999_981,
        };
        let layout = open_room(&ctx);
        let flat = |context: &PitRoomContext| {
            fixture(context, &layout, Sites::default(), |_, _| Some(0.24))
        };
        let first = flat(&ctx);
        let again = flat(&ctx);
        let other = flat(&PitRoomContext {
            x: ctx.x + 1,
            ..ctx
        });
        let new_seed = flat(&PitRoomContext {
            seed: ctx.seed.wrapping_add(1),
            ..ctx
        });
        let field = WaterField([BASIN.level() + MAX_RISE; 4]);
        let mut shifted = 0;
        for (index, site) in first.sites.iter().enumerate() {
            let centre = cell_center(index);
            let offset = (site.point[0] - centre[0]).hypot(site.point[1] - centre[1]);
            assert_eq!(site.point, again.sites[index].point);
            assert_eq!(Scar::index(uv(site.point)), index);
            if site.cover != 1. {
                continue;
            }
            assert!(offset <= 0.9);
            assert!(first.sample_at(site.point).unwrap().dry_at(field));
            if offset > 0.15 {
                shifted += 1;
                assert_ne!(site.point, other.sites[index].point);
                assert_ne!(site.point, new_seed.sites[index].point);
            }
        }
        assert!(shifted > CELLS / 3);
    }

    #[test]
    fn woody_fuel_follows_final_trees_and_excludes_promoted_stone_altars() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: -16,
            y: 16,
        };
        let layout = pit_room(&ctx);
        let movement = RoomMovement::new(ctx);
        let field = movement.terrain();
        let recipes = settlement_recipes(&ctx, &layout, &field);
        let survey = FuelSurvey::from_terrain(&ctx, &layout, movement.sites(), &field, None);
        let mut altars = 0;
        let mut wood = 0;
        for (o, recipe) in layout
            .obstacles
            .iter()
            .zip(recipes)
            .filter(|(o, _)| o.look == 2)
        {
            let point = [o.x, o.y];
            let Some(sample) = survey.sample_at(point) else {
                altars += usize::from(recipe == Recipe::Altar);
                continue;
            };
            let root = survey.wood_root(sample.index, sample.local);
            let logs = survey.fuel_composition(sample.index, 0.21)[sample.local].wood;
            match recipe {
                // Grass may grow beside it.
                Recipe::Altar => {
                    altars += 1;
                    assert_eq!((root, logs), (None, 0.), "stone altar at {point:?}");
                }
                Recipe::Tree => {
                    assert_eq!(root, Some(point));
                    assert!(logs > 0.);
                    wood += 1;
                }
                _ => {}
            }
        }
        assert!(altars > 0 && wood > 0);
    }

    #[test]
    fn visible_and_authority_surveys_agree_on_real_signed_rooms() {
        let mut paved = 0;
        let mut turf = 0;
        let mut wood = 0;
        for (x, y) in [(6, 8), (-16, 16), (-9, -16), (999_982, -999_982)] {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let layout = pit_room(&ctx);
            let movement = RoomMovement::new(ctx);
            let field = terrain(&ctx);
            assert_eq!(movement.terrain(), field);
            let recipes = settlement_recipes(&ctx, &layout, &field);
            let roads = RoadNetwork::for_room(&layout, &field, &recipes, &movement.sites());
            let authority = FuelSurvey::new(&ctx, &layout, movement.sites(), |x, y| {
                movement.ground().terrain()?.height_at([x, y]).map(|p| p.0)
            });
            let visual = FuelSurvey::from_terrain(
                &ctx,
                &layout,
                Sites::new(&ctx, &layout, &field),
                &field,
                Some(&roads),
            );
            for (index, (a, b)) in authority.sites.iter().zip(&visual.sites).enumerate() {
                assert_eq!(a.point, b.point, "{x},{y}");
                assert_eq!(a.cover, b.cover);
                assert_eq!(a.tree, b.tree);
                assert!((a.elevation - b.elevation).abs() < 1e-5);
                let authority_mass = authority.fuel_composition(index, 0.27);
                let visual_mass = visual.fuel_composition(index, 0.27);
                for (local, (a, b)) in authority_mass.iter().zip(visual_mass).enumerate() {
                    let point = sample_point(index, local);
                    assert!((a.total() - b.total()).abs() < 1e-5);
                    if paving_in_square(point, &roads) {
                        paved += 1;
                        assert!(authority.sample_at(point).is_none());
                        assert_eq!(a.total(), 0.);
                    } else {
                        turf += usize::from(a.green > 0.);
                        wood += usize::from(a.wood > 0.);
                    }
                }
            }
        }
        assert!(paved > 20 && turf > 20 && wood > 0);
    }
}
