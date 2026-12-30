//! Fish schools and benthic gardens on the actual deep surveyed bed.
use distributed_game_world::botany::{self, Detail, Mesh, Root, Species};
use game_sim::{
    arena::HALF,
    grid,
    mobpit::{
        drainage::{survey, BASIN},
        PitRoomContext, PitRoomLayout, RoomTerrain, ROOM_SIZE,
    },
};
use std::f32::consts::TAU;

const DATUM: f32 = -BASIN.bank;
// Includes fish body height, pitch, bank, vertical shoaling and fin strokes.
const SWIM_DRAFT: f32 = 0.42;
fn unit(key: u32) -> f32 {
    grid::unit(distributed_game_world::variation(key))
}
fn offset(p: [f32; 2], a: f32, r: f32) -> [f32; 2] {
    [p[0] + a.cos() * r, p[1] + a.sin() * r]
}
fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}
fn clear(layout: &PitRoomLayout, p: [f32; 2], radius: f32) -> bool {
    let [x, z] = p;
    let inside = |x0: f32, z0: f32, x1: f32, z1: f32| {
        x + radius >= x0 && x - radius <= x1 && z + radius >= z0 && z - radius <= z1
    };
    x.abs().max(z.abs()) < HALF - 0.7 - radius
        && layout.holes.iter().all(|h| !inside(h.x0, h.y0, h.x1, h.y1))
        && layout.ramps.iter().all(|h| !inside(h.x0, h.y0, h.x1, h.y1))
        && layout
            .platforms
            .iter()
            .all(|h| !inside(h.x0, h.y0, h.x1, h.y1))
        && layout
            .obstacles
            .iter()
            .all(|o| distance(p, [o.x, o.y]) > radius + o.r + 0.12)
}

/// The whole school and its bodies remain within a surveyed disc. Every
/// actual terrain triangle intersecting that disc has all four cell corners
/// checked, so a narrow bank finger cannot hide between perimeter samples.
fn sheltered_depth(terrain: &RoomTerrain, center: [f32; 2], radius: f32) -> Option<f32> {
    if terrain.cell <= 0. || terrain.nx < 2 || terrain.ny < 2 {
        return None;
    }
    let start = [terrain.min_x, terrain.min_y];
    let min = [0, 1].map(|i| ((center[i] - radius - start[i]) / terrain.cell).floor() as i32);
    let max = [0, 1].map(|i| ((center[i] + radius - start[i]) / terrain.cell).floor() as i32);
    if min[0] < 0
        || min[1] < 0
        || max[0] >= i32::from(terrain.nx) - 1
        || max[1] >= i32::from(terrain.ny) - 1
    {
        return None;
    }
    let width = usize::from(terrain.nx);
    let mut depth = f32::INFINITY;
    for j in min[1]..=max[1] {
        for i in min[0]..=max[0] {
            let corner = [
                start[0] + i as f32 * terrain.cell,
                start[1] + j as f32 * terrain.cell,
            ];
            let axis = |k: usize| {
                (corner[k] - center[k])
                    .max(center[k] - (corner[k] + terrain.cell))
                    .max(0.)
            };
            if axis(0).hypot(axis(1)) > radius {
                continue;
            }
            let k = j as usize * width + i as usize;
            for at in [k, k + 1, k + width, k + width + 1] {
                let h = *terrain.heights.get(at)?;
                if !h.is_finite() || h < -100. {
                    return None;
                }
                depth = depth.min(DATUM - h);
            }
        }
    }
    depth.is_finite().then_some(depth)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fish {
    Tang,
    Butterfly,
    Wrasse,
    Anthias,
    Cod,
    Trout,
}
impl Fish {
    pub fn code(self) -> f32 {
        self as u8 as f32
    }
    // The dorsal/ventral silhouette and cross-section vary along the body,
    // including a pointed butterflyfish snout and broad, blunt cod head.
    fn ring(self, x: f32, r: f32) -> [f32; 4] {
        let head = ((x - 0.23) / 0.26).clamp(0., 1.);
        let rear = ((-x - 0.18) / 0.29).clamp(0., 1.);
        match self {
            Self::Tang => [x, r * (1. + 0.10 * (1. - head)), r * 0.87, 0.],
            Self::Butterfly => [
                x + 0.065 * head * head,
                r * (1. - 0.25 * head),
                r * 0.82,
                -0.047 * head,
            ],
            Self::Wrasse => [
                x,
                r * (1. + 0.09 * rear),
                r * (1. + 0.10 * head),
                -0.018 * head,
            ],
            Self::Anthias => [x, r * (1. + 0.09 * rear), r * 0.93, 0.015 * (1. - head)],
            Self::Cod => [
                x,
                r * (1. + 0.38 * head),
                r * (1. + 0.43 * head),
                -0.026 * head,
            ],
            Self::Trout => [
                x,
                r * (1. + 0.09 * rear),
                r * (1. - 0.10 * rear),
                -0.016 * head,
            ],
        }
    }
    fn profile(self) -> Profile {
        match self {
            Self::Tang => Profile {
                length: 0.39,
                body: 0.31,
                width: 0.105,
                back: [0.18, 0.30, 0.54],
                belly: [0.38, 0.77, 0.82],
                fin: [0.91, 0.67, 0.12],
                tail: 0.22,
            },
            Self::Butterfly => Profile {
                length: 0.31,
                body: 0.34,
                width: 0.092,
                back: [0.94, 0.73, 0.20],
                belly: [0.86, 0.91, 0.78],
                fin: [0.91, 0.64, 0.18],
                tail: 0.18,
            },
            Self::Wrasse => Profile {
                length: 0.46,
                body: 0.17,
                width: 0.105,
                back: [0.08, 0.38, 0.34],
                belly: [0.31, 0.73, 0.59],
                fin: [0.28, 0.55, 0.62],
                tail: 0.17,
            },
            Self::Anthias => Profile {
                length: 0.29,
                body: 0.23,
                width: 0.10,
                back: [0.79, 0.25, 0.27],
                belly: [0.99, 0.59, 0.29],
                fin: [0.88, 0.25, 0.39],
                tail: 0.24,
            },
            Self::Cod => Profile {
                length: 0.51,
                body: 0.17,
                width: 0.12,
                back: [0.32, 0.41, 0.31],
                belly: [0.69, 0.80, 0.76],
                fin: [0.44, 0.56, 0.51],
                tail: 0.18,
            },
            Self::Trout => Profile {
                length: 0.45,
                body: 0.18,
                width: 0.11,
                back: [0.24, 0.37, 0.28],
                belly: [0.71, 0.81, 0.71],
                fin: [0.49, 0.48, 0.32],
                tail: 0.20,
            },
        }
    }
}
#[derive(Clone, Copy)]
struct Profile {
    length: f32,
    body: f32,
    width: f32,
    back: [f32; 3],
    belly: [f32; 3],
    fin: [f32; 3],
    tail: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct School {
    pub center: [f32; 2],
    pub radius: f32,
    pub below: f32,
    minimum_depth: f32,
    pub seed: u32,
    pub count: usize,
    pub fish: Fish,
    pub marine: bool,
    pub warm: bool,
}

impl School {
    pub fn motion(self) -> [f32; 4] {
        let (turn, beat) = match self.fish {
            Fish::Tang => (0.27, 8.9),
            Fish::Butterfly => (0.25, 8.0),
            Fish::Wrasse => (0.35, 10.2),
            Fish::Anthias => (0.30, 11.4),
            Fish::Cod => (0.19, 6.0),
            Fish::Trout => (0.31, 7.6),
        };
        [self.fish.code(), self.fish.profile().length, turn, beat]
    }
    fn depth_band(&self) -> f32 {
        let fraction = match self.fish {
            Fish::Tang => 0.50,
            Fish::Butterfly => 0.54,
            Fish::Wrasse => 0.59,
            Fish::Anthias => 0.43,
            Fish::Cod => 0.61,
            Fish::Trout => 0.52,
        };
        // Leave a minimum draft margin for every body and fin, even in
        // the shallower extreme of its formation. No school straddles air.
        (self.minimum_depth * fraction)
            .clamp(SWIM_DRAFT, (self.minimum_depth - SWIM_DRAFT).min(1.85))
    }
}

/// The bottom of a shoal's swept body volume at the lowest water stage.
/// Taller solid colonies can grow around this passage; the space below
/// it still supports compact corals and encrusting organisms.
fn swim_ceiling(schools: &[School], min: [f32; 2], max: [f32; 2]) -> f32 {
    schools
        .iter()
        .filter(|school| {
            let closest = [
                school.center[0].clamp(min[0], max[0]),
                school.center[1].clamp(min[1], max[1]),
            ];
            distance(closest, school.center) <= school.radius
        })
        .map(|school| DATUM - school.below - SWIM_DRAFT - 0.006)
        .fold(f32::INFINITY, f32::min)
}

/// The native hard species fit inside this horizontal radius, including
/// the minor sponge sway. Use the same footprint at every detail tier.
fn colony_ceiling(root: &Root, schools: &[School]) -> f32 {
    let radius = 1.25 * root.height + 0.02;
    let [x, _, z] = root.position;
    swim_ceiling(schools, [x - radius, z - radius], [x + radius, z + radius])
}

/// Keep a hard-bodied colony below the shoal without cutting across its
/// organic contours. A broad lower growth habit retains the colony's
/// whole footprint and its connection to the substrate.
fn fit_solid_colony(mesh: &mut Mesh, anchor: [f32; 3], ceiling: f32) {
    if !ceiling.is_finite() || mesh.positions.is_empty() {
        return;
    }
    let top = mesh
        .positions
        .as_chunks::<3>()
        .0
        .iter()
        .map(|p| p[1])
        .fold(f32::NEG_INFINITY, f32::max);
    if top > ceiling {
        let scale = (ceiling - anchor[1]) / (top - anchor[1]);
        for p in mesh.positions.as_chunks_mut::<3>().0 {
            p[1] = anchor[1] + scale * (p[1] - anchor[1]);
        }
        for wind in mesh.wind.as_chunks_mut::<2>().0 {
            wind[1] *= scale;
        }
    }
}

pub(super) fn schools(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
) -> Vec<School> {
    let seed = grid::mix(ctx.seed, 0x6551, ctx.x, ctx.y);
    let mut candidates = Vec::new();
    let axis = |p: f32| (p + HALF) * grid::CELL / ROOM_SIZE;
    for i in -5..=5 {
        for j in -5..=5 {
            let key = grid::mix(seed, 0x39, i, j);
            let p = [
                i as f32 * 3.1 + (unit(key ^ 18) - 0.5) * 1.2,
                j as f32 * 3.1 + (unit(key ^ 53) - 0.5) * 1.2,
            ];
            let Some((h, _)) = terrain.surface(p[0], p[1]) else {
                continue;
            };
            let deep = DATUM - h;
            if deep < 0.95 {
                continue;
            }
            let sample = survey(ctx.seed, (ctx.x, ctx.y), p[0], p[1]);
            let marine = sample.sea > 0.16;
            let maximum =
                (1.28 + 0.36 * unit(key ^ 57) + 0.38 * (deep - 1.).clamp(0., 1.)).min(2.15);
            let Some((radius, minimum)) = [maximum, maximum * 0.82]
                .into_iter()
                .filter(|&r| clear(layout, p, r))
                .find_map(|r| {
                    sheltered_depth(terrain, p, r)
                        .filter(|d| *d >= 0.95)
                        .map(|d| (r, d))
                })
            else {
                continue;
            };
            let altitude = grid::height(ctx.seed, (ctx.x, ctx.y), (axis(p[0]), axis(p[1])));
            let warm = marine && altitude < 0.56;
            let fish = if warm {
                [Fish::Tang, Fish::Butterfly, Fish::Wrasse, Fish::Anthias][key as usize % 4]
            } else if marine {
                Fish::Cod
            } else {
                Fish::Trout
            };
            let below = 0.45;
            let count = if warm {
                9 + (key % 5) as usize
            } else {
                6 + (key % 4) as usize
            };
            let rank = minimum.min(2.4) * 0.44 + 0.59 * unit(key ^ 131) + 0.16 * sample.sea;
            candidates.push((
                rank,
                School {
                    center: p,
                    radius,
                    below,
                    minimum_depth: minimum,
                    seed: key,
                    count,
                    fish,
                    marine,
                    warm,
                },
            ));
        }
    }
    candidates.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.seed.cmp(&b.1.seed)));
    let mut chosen: Vec<School> = Vec::new();
    for (_, mut site) in candidates {
        if chosen
            .iter()
            .any(|other| distance(other.center, site.center) < 6.5)
        {
            continue;
        }
        if site.warm {
            let kinds = [Fish::Tang, Fish::Butterfly, Fish::Wrasse, Fish::Anthias];
            for j in 0..kinds.len() {
                let fish = kinds[(site.seed as usize + j) % kinds.len()];
                if chosen.iter().all(|s| s.fish != fish) {
                    site.fish = fish;
                    break;
                }
            }
        }
        site.below = site.depth_band();
        chosen.push(site);
        if chosen.len() == 4 {
            break;
        }
    }
    chosen
}

/// Marine flora forms layered islands across the actual shelf, leaving
/// porous sand tongues between colonies. A per-island budget preserves the
/// same spatial coverage on fully submerged rooms and narrow channels.
pub(super) const REEF_TRIANGLES: usize = 120_000;
pub(super) const REEF_FAR_TRIANGLES: usize = 10_000;

#[derive(Clone, Copy)]
struct ReefPatch {
    center: [f32; 2],
    key: u32,
    warm: bool,
    density: f32,
    hero: bool,
}

fn patches(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
    schools: &[School],
) -> Vec<ReefPatch> {
    const STRATA: i32 = 15;
    let step = ROOM_SIZE / STRATA as f32;
    let axis = |p: f32| (p + HALF) * grid::CELL / ROOM_SIZE;
    let mut out = Vec::new();
    for j in 0..STRATA {
        for i in 0..STRATA {
            let key = grid::mix(
                ctx.seed,
                0x4b91,
                ctx.x.wrapping_mul(STRATA).wrapping_add(i),
                ctx.y.wrapping_mul(STRATA).wrapping_add(j),
            );
            let p = [
                -HALF + (i as f32 + 0.21 + 0.58 * unit(key ^ 31)) * step,
                -HALF + (j as f32 + 0.21 + 0.58 * unit(key ^ 71)) * step,
            ];
            if !clear(layout, p, 0.21) {
                continue;
            }
            let Some((h, _)) = terrain.surface(p[0], p[1]) else {
                continue;
            };
            if DATUM - h < 0.38 {
                continue;
            }
            let sea = survey(ctx.seed, (ctx.x, ctx.y), p[0], p[1]).sea;
            if sea < 0.16 {
                continue;
            }
            let local = (axis(p[0]), axis(p[1]));
            // Broad substrate bands retain exposed sand amid densely
            // occupied clumps, instead of a uniform carpet on every metre.
            let patch = 0.64 * grid::noise(ctx.seed, 0xa710, (ctx.x, ctx.y), local, 4)
                + 0.36 * grid::noise(ctx.seed, 0x4a2, (ctx.x, ctx.y), local, 2);
            let schooling = schools
                .iter()
                .any(|s| s.marine && distance(s.center, p) < 3.4);
            let density = (0.28 + 0.72 * patch + if schooling { 0.18 } else { 0. }).clamp(0., 1.);
            if unit(key ^ 232) > density {
                continue;
            }
            let warm = grid::height(ctx.seed, (ctx.x, ctx.y), local) < 0.56;
            out.push(ReefPatch {
                center: p,
                key,
                warm,
                density,
                hero: unit(key ^ 0x7715) + density * 0.28 + if schooling { 0.13 } else { 0. }
                    > 0.88,
            });
        }
    }
    out
}

fn specimen(
    patch: ReefPatch,
    index: usize,
    depth: f32,
    position: [f32; 3],
    seed: u32,
    detail: Detail,
    schools: &[School],
) -> Mesh {
    use Species::*;
    let theme = (patch.key % 4) as usize;
    let choices: &[Species] = if patch.warm {
        match theme {
            0 => &[
                TableCoral,
                SeaFan,
                BrainCoral,
                RedOgo,
                ReefRose,
                SeaAnemone,
                SeaStar,
                TurtleGrass,
            ],
            1 => &[
                SeaFan, AntlerAlga, BlueFork, ReefRose, TableCoral, CoralWeed, ScrollAlga,
                SeaFeather,
            ],
            2 => &[
                BrainCoral,
                CushionSponge,
                ReefRose,
                SeaAnemone,
                SeaCucumber,
                TableCoral,
                CoralWeed,
                RedOgo,
            ],
            _ => &[
                TurtleGrass,
                SeaFeather,
                ScrollAlga,
                SeaCactus,
                ReefRose,
                AntlerAlga,
                SeaFan,
                BlueFork,
            ],
        }
    } else {
        &[
            TurtleGrass,
            SeaFeather,
            ScrollAlga,
            AntlerAlga,
            CoralWeed,
            TurtleGrass,
            SeaCactus,
            SeaFeather,
            TurtleGrass,
            RedOgo,
        ]
    };
    // Kelp thrives in coherent beds on cold shelves rather than occupying
    // the centre of every otherwise contrasting algae colony.
    let kelp_bed = patch.density > 0.56 || unit(patch.key ^ 0x7a56) < 0.43;
    if !patch.warm && depth > 0.72 && kelp_bed && (index == 0 || unit(seed ^ 127) < 0.23) {
        return botany::kelp_mesh(
            position,
            (1.06 + 1.44 * unit(seed ^ 14)).min(depth * 0.85),
            depth,
            seed,
            detail,
        );
    }
    let species = if index == 0 {
        choices[0]
    } else if index == 1 && patch.hero && patch.warm {
        [BrainCoral, TableCoral, SeaAnemone, SeaFan][theme]
    } else {
        choices[1 + (seed as usize % (choices.len() - 1))]
    };
    let mut root = Root::new(species, position, seed);
    root.water_depth = depth;
    let scale = 0.80 + 0.46 * unit(seed ^ 15);
    let size = match species {
        SeaFan => 0.98,
        TableCoral => 0.76,
        BrainCoral => 0.54,
        CushionSponge | SeaAnemone => 0.43,
        SeaStar | SeaCucumber => 0.13,
        TurtleGrass => 0.42,
        SeaFeather | SeaCactus => 0.24,
        ScrollAlga | ReefRose => 0.15,
        AntlerAlga | BlueFork => 0.30,
        RedOgo => 0.42,
        CoralWeed => 0.22,
        _ => 0.65,
    };
    root.height = (size * scale * if index == 0 { 1.16 } else { 0.90 })
        .min(depth * 0.82)
        .max(0.06);
    root.state.maturity = 0.35 + 0.43 * unit(seed ^ 40);
    root.state.growth = 0.78 + 0.22 * unit(seed ^ 19);
    root.vigor = 0.94;
    root.exposure = 0.85;
    let ceiling = if matches!(species, TableCoral | BrainCoral | CushionSponge) {
        colony_ceiling(&root, schools)
    } else {
        f32::INFINITY
    };
    if ceiling - position[1] < (0.035f32).max(root.height * 0.22) {
        // Thin grass can give way to a passing fish where a rigid coral
        // head would fill the water column. Use the same decision at both
        // levels of detail, retaining the rooted patch seed.
        let mut grass = Root::new(TurtleGrass, position, seed);
        grass.height = (root.height * 0.64).min(depth * 0.58);
        grass.water_depth = depth;
        grass.state = root.state;
        grass.vigor = root.vigor;
        grass.exposure = root.exposure;
        return botany::get_plant_data(&grass, detail);
    }
    let mut mesh = botany::get_plant_data(&root, detail);
    fit_solid_colony(&mut mesh, position, ceiling);
    let info = species.info();
    // Living coral tissue catches light at the colored terminal tips.
    // Lift those natural pigments slightly within underwater haze.
    if patch.warm
        && (info.animal
            || matches!(
                species,
                ReefRose | RedOgo | BlueFork | CoralWeed | AntlerAlga
            ))
    {
        let accent = botany::pigment(info.accent).map(f32::sqrt);
        for color in mesh.colors.as_chunks_mut::<3>().0 {
            for (v, a) in color.iter_mut().zip(accent) {
                *v = if species == BrainCoral {
                    (*v + 0.035 * a) * 1.03
                } else if matches!(
                    species,
                    RedOgo | BlueFork | CoralWeed | AntlerAlga | ReefRose
                ) {
                    (*v + 0.03 * a) * 0.93
                } else {
                    (*v + 0.12 * a) * 1.10
                };
            }
        }
    }
    mesh
}

/// A shared spatial survey. Both LODs use identical patch centres and
/// their original individual triangle budgets.
pub(super) struct GardenPlan {
    patches: Vec<ReefPatch>,
    removed: Vec<bool>,
    near_weight: usize,
    schools: Vec<School>,
}

impl GardenPlan {
    pub fn new(
        ctx: &PitRoomContext,
        layout: &PitRoomLayout,
        terrain: &RoomTerrain,
        schools: &[School],
    ) -> Self {
        let patches = patches(ctx, layout, terrain, schools);
        let near_weight = patches.iter().map(|p| if p.hero { 5 } else { 2 }).sum();
        Self {
            removed: vec![false; patches.len()],
            patches,
            near_weight,
            schools: schools.to_vec(),
        }
    }

    /// A colony shares its crust and neighbouring growth. Retire the
    /// entire island if a triangle supporting any of its feet gives way,
    /// keeping the draw budget of every other colony unchanged.
    pub fn excavate(&mut self, cuts: &game_sim::mobpit::earth::Excavation) -> bool {
        let mut changed = false;
        for (gone, patch) in self.removed.iter_mut().zip(&self.patches) {
            let [x, y] = patch.center;
            // Feet occupy at most 1.7 metres around the survey point.
            let hit = !cuts.is_empty()
                && (-3..=3).any(|i| {
                    (-3..=3).any(|j| {
                        i * i + j * j <= 13
                            && cuts.disturbed(x + i as f32 * 0.5, y + j as f32 * 0.5)
                    })
                });
            changed |= *gone != hit;
            *gone = hit;
        }
        changed
    }

    pub fn empty(&self) -> bool {
        self.removed.iter().all(|&removed| removed)
    }

    pub fn chunk(&self) -> usize {
        self.patches.len().div_ceil(10).clamp(1, 24)
    }

    pub fn build(&self, layout: &PitRoomLayout, terrain: &RoomTerrain, budget: usize) -> Mesh {
        let mut build = GardenBuild::new(budget);
        build.advance(self, layout, terrain, usize::MAX);
        build.mesh
    }
}

/// In-progress, CPU-only near geometry. No partial mesh is shown, so a
/// room keeps its complete far garden until the dense version is ready.
pub(super) struct GardenBuild {
    pub mesh: Mesh,
    next: usize,
    budget: usize,
}

impl GardenBuild {
    pub fn new(budget: usize) -> Self {
        Self {
            mesh: Mesh::default(),
            next: 0,
            budget,
        }
    }

    pub fn complete(&self, plan: &GardenPlan) -> bool {
        self.next == plan.patches.len()
    }

    pub fn advance(
        &mut self,
        plan: &GardenPlan,
        layout: &PitRoomLayout,
        terrain: &RoomTerrain,
        count: usize,
    ) {
        if self.complete(plan) {
            return;
        }
        let near = self.budget > REEF_FAR_TRIANGLES;
        let end = self.next.saturating_add(count).min(plan.patches.len());
        for (&patch, &gone) in plan.patches[self.next..end]
            .iter()
            .zip(&plan.removed[self.next..end])
        {
            if gone {
                continue;
            }
            let share = if near {
                self.budget * if patch.hero { 5 } else { 2 } / plan.near_weight
            } else {
                self.budget / plan.patches.len()
            };
            append_patch(
                &mut self.mesh,
                patch,
                share,
                self.budget,
                (layout, terrain),
                &plan.schools,
                near,
            );
        }
        self.next = end;
    }
}

/// The encrusting base is common to both LODs and hugs actual surveyed soil.
/// Refuse a larger buttress at a narrow, sloping bank or submerged obstacle.
fn buttress(
    patch: ReefPatch,
    ground: (&PitRoomLayout, &RoomTerrain),
    center: [f32; 2],
    radius: f32,
    key: u32,
    detail: Detail,
    schools: &[School],
) -> Option<(Mesh, [f32; 3])> {
    let (layout, terrain) = ground;
    let (radius, depth) = [radius, radius * 0.63]
        .into_iter()
        .filter(|&r| clear(layout, center, r))
        .find_map(|r| {
            sheltered_depth(terrain, center, r)
                .filter(|&d| d > 0.34)
                .map(|d| (r, d))
        })?;
    let ceiling = swim_ceiling(
        schools,
        center.map(|v| v - radius),
        center.map(|v| v + radius),
    );
    let rise = (0.07 + 0.10 * unit(key ^ 0x815))
        .min(depth * 0.30)
        .min(radius * 0.22)
        .min(ceiling - (DATUM - depth));
    if rise < 0.009 {
        return None;
    }
    botany::reef_crust(center, radius, rise, key, patch.warm, detail, |p| {
        terrain.surface(p[0], p[1]).map(|s| s.0)
    })
}

// The first slots occupy the interior of the buttress. Later slots expand
// toward the adjoining exposed sand, without moving any far-tier specimen.
fn specimen_point(patch: ReefPatch, index: usize, seed: u32) -> [f32; 2] {
    let r = if index == 0 {
        0.
    } else {
        (0.36 + 1.12 * (index as f32 / 15.).sqrt())
            * (0.88 + 0.20 * unit(seed ^ 47))
            * (0.80 + 0.33 * patch.density)
    };
    offset(
        patch.center,
        index as f32 * 2.399 + unit(patch.key ^ 0x7792) * TAU,
        r,
    )
}

fn append_patch(
    mesh: &mut Mesh,
    patch: ReefPatch,
    share: usize,
    budget: usize,
    ground: (&PitRoomLayout, &RoomTerrain),
    schools: &[School],
    near: bool,
) {
    let (layout, terrain) = ground;
    let start = mesh.triangle_count();
    let mut anchor = None;
    let radius = 0.64 + 0.40 * patch.density + 0.16 * unit(patch.key ^ 0xab71);
    let level = if near {
        if patch.hero {
            Detail::Mid
        } else {
            Detail::Far
        }
    } else {
        Detail::Stand
    };
    if let Some((crust, top)) = buttress(
        patch,
        ground,
        patch.center,
        radius,
        patch.key,
        level,
        schools,
    ) {
        if crust.triangle_count() <= share
            && mesh.triangle_count() + crust.triangle_count() <= budget
        {
            mesh.append(crust);
            anchor = Some(top);
        }
    }
    if near && share >= 180 {
        // Small neighboring encrustations are broad and low, revealing the
        // bed between real colony feet instead of isolated floating objects.
        for i in 0..if patch.hero { 2 } else { 1 } {
            let key = patch.key ^ ((i + 1) as u32).wrapping_mul(0x871a87);
            let center = offset(
                patch.center,
                unit(key) * TAU,
                0.91 + 0.26 * unit(key ^ 0x85),
            );
            let radius = 0.21 + 0.24 * unit(key ^ 0x56);
            if let Some((rubble, _)) =
                buttress(patch, ground, center, radius, key, Detail::Stand, schools)
            {
                if mesh.triangle_count() - start + rubble.triangle_count() <= share / 4
                    && mesh.triangle_count() + rubble.triangle_count() <= budget
                {
                    mesh.append(rubble);
                }
            }
        }
    }
    let count = if near {
        if patch.hero {
            12
        } else {
            8
        }
    } else {
        5
    };
    for i in 0..count {
        let remaining = share.saturating_sub(mesh.triangle_count() - start);
        if remaining < 8 {
            break;
        }
        let seed = patch.key ^ ((i + 1) as u32).wrapping_mul(0x9e3779b9);
        let p = specimen_point(patch, i, seed);
        if !clear(layout, p, 0.13) {
            continue;
        }
        let Some((bed, _)) = terrain.surface(p[0], p[1]) else {
            continue;
        };
        let position = if i == 0 {
            anchor.unwrap_or([p[0], bed, p[1]])
        } else {
            [p[0], bed, p[1]]
        };
        let depth = DATUM - position[1];
        if depth < 0.29 {
            continue;
        }
        let wanted = if near {
            if remaining >= 1000 {
                Detail::Near
            } else if remaining >= 300 {
                Detail::Mid
            } else if remaining >= 58 {
                Detail::Far
            } else {
                Detail::Stand
            }
        } else if remaining >= 135 {
            Detail::Far
        } else {
            Detail::Stand
        };
        for level in [Detail::Near, Detail::Mid, Detail::Far, Detail::Stand]
            .into_iter()
            .filter(|&d| d <= wanted)
        {
            let plant = specimen(patch, i, depth, position, seed, level, schools);
            let cost = plant.triangle_count();
            if cost <= remaining && mesh.triangle_count() + cost <= budget {
                mesh.append(plant);
                break;
            }
        }
    }
}

#[cfg(test)]
pub(super) fn garden(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
    schools: &[School],
    budget: usize,
) -> Mesh {
    GardenPlan::new(ctx, layout, terrain, schools).build(layout, terrain, budget)
}

#[derive(Clone, Debug, Default)]
pub(super) struct FishMesh {
    pub positions: Vec<f32>,
    pub uv: Vec<f32>,
    pub colors: Vec<f32>,
    pub indices: Vec<u32>,
}
impl FishMesh {
    fn vert(&mut self, p: [f32; 3], uv: [f32; 2], c: [f32; 3]) -> u32 {
        let i = self.positions.len() as u32 / 3;
        self.positions.extend(p);
        self.uv.extend(uv);
        self.colors.extend(c);
        i
    }
    fn quad(&mut self, a: u32, b: u32, c: u32, d: u32) {
        self.indices.extend([a, b, c, a, c, d]);
    }
    fn fin(
        &mut self,
        id: usize,
        scale: f32,
        root: [f32; 3],
        contour: &[[f32; 3]],
        tone: [f32; 3],
        part: f32,
    ) {
        let base = self.vert(
            root.map(|v| v * scale),
            uv(id, root[0], part + 0.01),
            tone.map(|v| v * 0.78),
        );
        let start = self.positions.len() as u32 / 3;
        for (i, &p) in contour.iter().enumerate() {
            let mut mid = std::array::from_fn(|j| root[j] * 0.42 + p[j] * 0.58);
            // Subtle camber between rays catches light without turning the
            // fin into a flat polygonal blade.
            mid[2] += 0.018 * (i as f32 * 1.7).sin();
            let ridge = if i % 2 == 0 { 0.93 } else { 1.08 };
            self.vert(
                mid.map(|v| v * scale),
                uv(id, mid[0], part + 0.52),
                tone.map(|v| v * ridge),
            );
            self.vert(
                p.map(|v| v * scale),
                uv(id, p[0], part + 0.96),
                tone.map(|v| v * 0.93),
            );
        }
        for i in 0..contour.len() as u32 - 1 {
            let a = start + i * 2;
            self.indices.extend([base, a, a + 2]);
            self.quad(a, a + 1, a + 3, a + 2);
        }
    }
}
fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}
fn uv(id: usize, x: f32, part: f32) -> [f32; 2] {
    [
        id as f32 + 0.02 + 0.96 * (x + 0.68).clamp(0., 1.25) / 1.25,
        part,
    ]
}

/// Body is a tapered fusiform ring loft with an eye, operculum, distinct
/// dorsal, anal, pectoral and forked caudal fins. A fractional UV preserves
/// the longitudinal body chart while its integral part identifies a fish in
/// the GPU school. Each animal keeps its own seeded proportions.
pub(super) fn fish_mesh(school: School) -> FishMesh {
    let mut mesh = FishMesh::default();
    let profile = school.fish.profile();
    // Tail peduncle to snout. The shoulder in front of the gill is full,
    // then the jaw tapers to a small terminal mouth.
    let rings = [
        (-0.47, 0.09),
        (-0.40, 0.18),
        (-0.31, 0.49),
        (-0.20, 0.78),
        (-0.06, 0.97),
        (0.10, 1.),
        (0.23, 0.86),
        (0.34, 0.64),
        (0.42, 0.40),
        (0.47, 0.15),
        (0.49, 0.035),
    ];
    for id in 0..school.count {
        let key = school.seed ^ (id as u32).wrapping_mul(0x7c49);
        let scale = profile.length * (0.80 + 0.35 * unit(key ^ 17));
        let body = profile.body * (0.91 + 0.18 * unit(key ^ 71));
        let sides = 10;
        let start = mesh.positions.len() as u32 / 3;
        for (x, r) in rings {
            let [x, vertical, width, offset] = school.fish.ring(x, r);
            for j in 0..=sides {
                let a = j as f32 * TAU / sides as f32;
                let y = (offset + a.cos() * body * vertical) * scale;
                let z = a.sin() * profile.width * width * scale;
                let t = (a.cos() + 1.) * 0.5;
                let color = mix(profile.belly, profile.back, t.powf(1.8))
                    .map(|v| v * (0.91 + 0.15 * unit(key ^ 21)));
                mesh.vert(
                    [x * scale, y, z],
                    uv(id, x, j as f32 / sides as f32 * 0.98),
                    color,
                );
            }
        }
        let stride = (sides + 1) as u32;
        for i in 0..rings.len() as u32 - 1 {
            for j in 0..sides as u32 {
                let a = start + i * stride + j;
                mesh.quad(a, a + 1, a + 1 + stride, a + stride);
            }
        }
        // Join both ends of the loft. The tiny jaw is a dark terminal
        // mouth instead of a hole into the triangulated body.
        for (i, [x, _, _, offset]) in [
            school.fish.ring(rings[0].0, rings[0].1),
            school
                .fish
                .ring(rings[rings.len() - 1].0, rings[rings.len() - 1].1),
        ]
        .into_iter()
        .enumerate()
        {
            let pole = mesh.vert(
                [x * scale, offset * scale, 0.],
                uv(id, x, 0.),
                if i == 0 {
                    profile.back
                } else {
                    mix(profile.back, [0.055, 0.045, 0.045], 0.68)
                },
            );
            let ring = start
                + if i == 0 {
                    0
                } else {
                    (rings.len() as u32 - 1) * stride
                };
            for j in 0..sides as u32 {
                mesh.indices.extend([pole, ring + j, ring + j + 1]);
            }
        }
        // Species-specific fork, paddle or crescent. The caudal membrane
        // rides behind the peduncle and shares its articulated stroke.
        let (rear, notch, upper) = match school.fish {
            Fish::Tang => (-0.76, -0.62, 1.),
            Fish::Butterfly => (-0.70, -0.70, 1.),
            Fish::Wrasse => (-0.72, -0.71, 1.),
            Fish::Anthias => (-0.80, -0.55, 1.14),
            Fish::Cod => (-0.68, -0.675, 1.),
            Fish::Trout => (-0.78, -0.59, 1.),
        };
        let tail = profile.tail;
        mesh.fin(
            id,
            scale,
            [-0.465, 0., 0.],
            &[
                [-0.47, tail * 0.09, 0.],
                [-0.55, tail * 0.59, 0.],
                [-0.64, tail * 0.94 * upper, 0.],
                [rear + 0.025, tail * upper, 0.],
                [rear, tail * 0.79 * upper, 0.],
                [rear + 0.015, tail * 0.44, 0.],
                [notch, 0., 0.],
                [rear + 0.015, -tail * 0.44, 0.],
                [rear, -tail * 0.79, 0.],
                [rear + 0.025, -tail, 0.],
                [-0.64, -tail * 0.94, 0.],
                [-0.55, -tail * 0.59, 0.],
                [-0.47, -tail * 0.09, 0.],
            ],
            profile.fin,
            1.,
        );
        // Curving dorsal rays follow the high back, and a shorter anal fin
        // trails behind the lower abdomen. A visible ridge separates the
        // membrane from the solid body.
        let high = if matches!(school.fish, Fish::Tang | Fish::Butterfly) {
            1.30
        } else {
            1.44
        };
        if school.fish == Fish::Cod {
            for [x, peak, width] in [[0.13, 1.40, 0.15], [-0.08, 1.18, 0.16], [-0.29, 0.81, 0.11]] {
                mesh.fin(
                    id,
                    scale,
                    [x, body * (peak - 0.56), 0.],
                    &[
                        [x + width * 0.5, body * (peak - 0.48), 0.],
                        [x + width * 0.14, body * peak, 0.],
                        [x - width * 0.36, body * (peak - 0.12), 0.],
                        [x - width * 0.72, body * (peak - 0.52), 0.],
                    ],
                    profile.fin,
                    3.,
                );
            }
        } else {
            mesh.fin(
                id,
                scale,
                [-0.035, body * 0.80, 0.],
                &[
                    [0.20, body * 0.88, 0.],
                    [0.13, body * 1.10, 0.],
                    [0.03, body * high, 0.],
                    [-0.07, body * high * 0.99, 0.],
                    [-0.18, body * 1.16, 0.],
                    [-0.28, body * 0.86, 0.],
                    [-0.36, body * 0.45, 0.],
                ],
                profile.fin,
                3.,
            );
            if school.fish == Fish::Trout {
                mesh.fin(
                    id,
                    scale,
                    [-0.32, body * 0.43, 0.],
                    &[
                        [-0.28, body * 0.52, 0.],
                        [-0.33, body * 0.80, 0.],
                        [-0.37, body * 0.65, 0.],
                        [-0.40, body * 0.32, 0.],
                    ],
                    profile.fin,
                    3.,
                );
            }
        }
        mesh.fin(
            id,
            scale,
            [-0.15, -body * 0.70, 0.],
            &[
                [0.035, -body * 0.91, 0.],
                [-0.03, -body * 1.10, 0.],
                [-0.12, -body * 1.21, 0.],
                [-0.22, -body * 1.03, 0.],
                [-0.32, -body * 0.61, 0.],
                [-0.40, -body * 0.22, 0.],
            ],
            mix(profile.fin, profile.back, 0.13),
            3.,
        );
        for sign in [-1., 1.] {
            let w = profile.width * sign;
            mesh.fin(
                id,
                scale,
                [0.15, -0.015, w * 0.93],
                &[
                    [0.09, -0.035, w * 1.08],
                    [0.055, -0.085, w * 1.49],
                    [-0.025, -0.15, w * 1.82],
                    [-0.12, -0.15, w * 1.70],
                    [-0.165, -0.095, w * 1.42],
                    [-0.075, -0.045, w * 1.21],
                    [0.08, -0.055, w * 0.98],
                ],
                mix(profile.fin, profile.belly, 0.15),
                2.,
            );
            // A contrasting eye ring and small pupil sit on each side of
            // the head, just forward of the gill cover.
            let [x, vertical, width, offset] = school.fish.ring(0.34, 0.64);
            let center = [
                x * scale,
                (offset + body * vertical * 0.32) * scale,
                sign * profile.width * width * scale * 0.97,
            ];
            let eye_size = if school.fish == Fish::Anthias {
                0.042
            } else {
                0.036
            };
            let pupil = mesh.vert(
                [center[0], center[1], center[2] + 0.012 * scale * sign],
                uv(id, x, 4.5),
                [0.018, 0.024, 0.025],
            );
            let first = mesh.positions.len() as u32 / 3;
            for ring in [0.50, 1.] {
                for k in 0..7 {
                    let a = k as f32 * TAU / 7.;
                    let c = if ring < 0.6 {
                        [0.045, 0.052, 0.048]
                    } else {
                        [0.64, 0.70, 0.41]
                    };
                    mesh.vert(
                        [
                            center[0] + a.cos() * scale * eye_size * ring,
                            center[1] + a.sin() * scale * eye_size * ring,
                            center[2] + scale * (0.006 + 0.004 * (1. - ring)) * sign,
                        ],
                        uv(id, x, 4.5),
                        c,
                    );
                }
            }
            for k in 0..7u32 {
                let next = (k + 1) % 7;
                mesh.indices.extend([pupil, first + k, first + next]);
                mesh.quad(first + k, first + k + 7, first + next + 7, first + next);
            }
            let gill0 = mesh.vert(
                [
                    0.20 * scale,
                    body * 0.61 * scale,
                    sign * profile.width * 0.74 * scale,
                ],
                uv(id, 0.2, 4.8),
                mix(profile.back, [0.08, 0.13, 0.13], 0.55),
            );
            let gill1 = mesh.vert(
                [
                    0.155 * scale,
                    -body * 0.62 * scale,
                    sign * profile.width * 0.83 * scale,
                ],
                uv(id, 0.15, 4.8),
                profile.back,
            );
            let gill2 = mesh.vert(
                [
                    0.185 * scale,
                    -body * 0.57 * scale,
                    sign * profile.width * 0.87 * scale,
                ],
                uv(id, 0.18, 4.8),
                profile.belly,
            );
            mesh.indices.extend([gill0, gill1, gill2]);
        }
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::{pit_room, terrain, DEFAULT_SEED};

    #[test]
    fn swept_school_disc_checks_hidden_banks_and_missing_cells() {
        let mut terrain = RoomTerrain {
            min_x: -4.,
            min_y: -4.,
            cell: 0.5,
            nx: 17,
            ny: 17,
            heights: vec![-2.9; 17 * 17],
        };
        assert_eq!(sheltered_depth(&terrain, [0., 0.], 1.8), Some(DATUM + 2.9));
        let bump = 9 * 17 + 10;
        terrain.heights[bump] = -0.22;
        assert!(sheltered_depth(&terrain, [0., 0.], 1.8).unwrap() < 0.);
        terrain.heights[bump] = game_sim::mobpit::TERRAIN_HOLE;
        assert!(sheltered_depth(&terrain, [0., 0.], 1.8).is_none());
        assert!(sheltered_depth(&terrain, [-3.5, -3.5], 1.8).is_none());
    }

    #[test]
    fn each_fish_has_distinct_anatomy_articulated_fin_charts_and_bounded_body() {
        for species in [
            Fish::Tang,
            Fish::Butterfly,
            Fish::Wrasse,
            Fish::Anthias,
            Fish::Cod,
            Fish::Trout,
        ] {
            let mut school = School {
                center: [-2., 7.],
                radius: 1.5,
                minimum_depth: 0.95,
                below: 0.43,
                seed: 711,
                count: 13,
                fish: species,
                marine: true,
                warm: true,
            };
            school.below = school.depth_band();
            let motion = school.motion();
            assert!(school.below >= 0.42 && school.minimum_depth - school.below >= 0.4199);
            assert!(motion[1] > 0.25 && motion[2] > 0.1 && motion[3] > 5.);
            let mesh = fish_mesh(school);
            assert!(
                mesh.indices.len() / 3 < 5400,
                "{species:?} {}",
                mesh.indices.len() / 3
            );
            assert_eq!(mesh.positions, fish_mesh(school).positions);
            let mut parts = [0; 5];
            let mut pectoral_sides = [false; 2];
            let mut root = false;
            let mut tip = false;
            for (&p, uv) in mesh
                .positions
                .as_chunks::<3>()
                .0
                .iter()
                .zip(mesh.uv.as_chunks::<2>().0)
            {
                let part = uv[1].floor() as usize;
                parts[part] += 1;
                if part == 2 {
                    pectoral_sides[usize::from(p[2] > 0.)] = true;
                    root |= uv[1].fract() < 0.02;
                    tip |= uv[1].fract() > 0.95;
                }
                // The unposed body fits inside the conservative swept school
                // margin, with extra room for the scaled tail stroke and bank.
                assert!(p[0].hypot(p[2]) < motion[1] * 0.94, "{species:?} {p:?}");
                assert!(p[1].abs() + 0.08 * p[0].abs() + 0.14 * p[2].abs() + 0.165 < 0.42);
            }
            assert!(parts.iter().all(|&n| n > 0) && pectoral_sides == [true, true] && root && tip);
            eprintln!(
                "{species:?}: {} fish, {} faces, motion {motion:?}",
                school.count,
                mesh.indices.len() / 3
            );
        }
        let side = Fish::Butterfly.ring(0.47, 0.15);
        let blunt = Fish::Cod.ring(0.47, 0.15);
        assert!(side[0] > blunt[0] && side[2] < blunt[2]);
        assert_ne!(Fish::Cod.ring(-0.4, 0.18), Fish::Trout.ring(-0.4, 0.18));
    }

    #[test]
    fn solid_reef_colonies_leave_a_stable_school_passage_at_both_detail_levels() {
        let mut school = School {
            center: [0., 0.],
            radius: 1.6,
            minimum_depth: 1.4,
            below: 0.6,
            seed: 711,
            count: 12,
            fish: Fish::Tang,
            marine: true,
            warm: true,
        };
        school.below = school.depth_band();
        let ceiling = DATUM - school.below - SWIM_DRAFT - 0.006;
        let base = DATUM - 1.45;
        let patch = ReefPatch {
            center: school.center,
            key: 0, // table coral hero
            warm: true,
            density: 0.83,
            hero: true,
        };
        let top = |mesh: &Mesh| {
            mesh.positions
                .as_chunks::<3>()
                .0
                .iter()
                .map(|p| p[1])
                .fold(f32::NEG_INFINITY, f32::max)
        };
        for detail in [Detail::Stand, Detail::Far, Detail::Near] {
            let anchor = [0., base, 0.];
            let normal = specimen(patch, 0, DATUM - base, anchor, 123, detail, &[]);
            let clear = specimen(patch, 0, DATUM - base, anchor, 123, detail, &[school]);
            assert!(top(&normal) > ceiling, "{detail:?}");
            assert!(top(&clear) <= ceiling + 0.0001, "{detail:?}");
            assert_eq!(normal.indices, clear.indices);
            for (a, b) in normal
                .positions
                .as_chunks::<3>()
                .0
                .iter()
                .zip(clear.positions.as_chunks::<3>().0)
            {
                assert_eq!([a[0], a[2]], [b[0], b[2]]);
            }
            let away = [5., base, 0.];
            let far = specimen(patch, 0, DATUM - base, away, 123, detail, &[]);
            assert_eq!(
                far,
                specimen(patch, 0, DATUM - base, away, 123, detail, &[school])
            );
            let cold = ReefPatch {
                warm: false,
                key: 3,
                ..patch
            };
            assert_eq!(
                specimen(cold, 0, DATUM - base, anchor, 123, detail, &[]),
                specimen(cold, 0, DATUM - base, anchor, 123, detail, &[school]),
            );
            // A shallower shoal has no room for an upright coral head.
            // The same crown becomes flexible grass at every level of detail.
            let shallow = [0., ceiling - 0.025, 0.];
            let grass = specimen(
                patch,
                0,
                DATUM - shallow[1],
                shallow,
                123,
                detail,
                &[school],
            );
            assert!(!grass.indices.is_empty());
            assert!(grass.organs.contains(&botany::Organ::Leaf));
        }

        // Verify the detail-independent radius for each compact hard species.
        // The actual swept body disc can therefore never be intersected by a
        // triangle whose root mesh misses the conservative footprint.
        for species in [
            Species::TableCoral,
            Species::BrainCoral,
            Species::CushionSponge,
        ] {
            for seed in 0..32 {
                let mut root = Root::new(species, [0., base, 0.], seed);
                root.height = 0.8;
                root.water_depth = DATUM - base;
                for level in [
                    Detail::Stand,
                    Detail::Far,
                    Detail::Mid,
                    Detail::Near,
                    Detail::Macro,
                ] {
                    let mesh = botany::get_plant_data(&root, level);
                    assert!(mesh
                        .positions
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .all(|p| p[0].hypot(p[2]) <= root.height * 1.25));
                }
            }
        }
    }

    #[test]
    fn excavating_a_colony_preserves_other_patches_and_reset_restores_both_details() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: -16,
            y: 29,
        };
        let layout = pit_room(&ctx);
        let bed = terrain(&ctx);
        let school = schools(&ctx, &layout, &bed);
        let mut plan = GardenPlan::new(&ctx, &layout, &bed, &school);
        let both = |plan: &GardenPlan| {
            [REEF_FAR_TRIANGLES, REEF_TRIANGLES]
                .map(|budget| plan.build(&layout, &bed, budget).positions)
        };
        let before = both(&plan);
        let mut room = game_sim::mobpit::RoomMovement::new(ctx);
        assert!(plan.patches.iter().any(|p| {
            let [x, y] = p.center;
            room.excavate([x, y, bed.surface(x, y).unwrap().0])
        }));
        assert!(plan.excavate(room.cuts()));
        assert!(!plan.excavate(room.cuts()));
        let after = both(&plan);
        for (a, b) in before.iter().zip(&after) {
            assert!(!b.is_empty() && b.len() < a.len());
        }
        assert!(plan.excavate(&Default::default()));
        assert!(before == both(&plan));
    }

    #[test]
    fn progressive_reef_matches_the_complete_dense_mesh() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: -11,
            y: -12,
        };
        let layout = pit_room(&ctx);
        let mut ground = terrain(&ctx);
        ground.heights.fill(-3.6);
        let schools = schools(&ctx, &layout, &ground);
        let plan = GardenPlan::new(&ctx, &layout, &ground, &schools);
        assert!(!plan.empty());
        let full = plan.build(&layout, &ground, REEF_TRIANGLES);
        let mut progress = GardenBuild::new(REEF_TRIANGLES);
        let mut steps = 0;
        while !progress.complete(&plan) {
            progress.advance(&plan, &layout, &ground, plan.chunk());
            steps += 1;
            assert!(progress.mesh.triangle_count() <= REEF_TRIANGLES);
        }
        assert!((3..=12).contains(&steps), "{steps} batches");
        assert_eq!(progress.mesh.positions, full.positions);
        assert_eq!(progress.mesh.indices, full.indices);
        assert_eq!(progress.mesh.colors, full.colors);
        assert_eq!(progress.mesh.texcoords, full.texcoords);
        assert_eq!(progress.mesh.wind, full.wind);
        assert_eq!(progress.mesh.maps, full.maps);
    }

    #[test]
    fn densely_aquatic_playable_rooms_keep_marine_recipes_within_both_lod_budgets() {
        for (x, y) in [
            (-3, -48),
            (-53, 0),
            (-16, 29),
            (16, -58),
            (-22, 35),
            (-33, -50),
        ] {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let layout = pit_room(&ctx);
            let terrain = terrain(&ctx);
            let sites = schools(&ctx, &layout, &terrain);
            let plan = GardenPlan::new(&ctx, &layout, &terrain, &sites);
            let start = std::time::Instant::now();
            let near = plan.build(&layout, &terrain, REEF_TRIANGLES);
            let elapsed = start.elapsed();
            let far = plan.build(&layout, &terrain, REEF_FAR_TRIANGLES);
            assert!(near.triangle_count() >= 12_000 && near.triangle_count() <= REEF_TRIANGLES);
            assert!(far.triangle_count() >= 3_000 && far.triangle_count() <= REEF_FAR_TRIANGLES);
            assert!(near
                .positions
                .as_chunks::<3>()
                .0
                .iter()
                .all(|p| p[1] <= DATUM + 0.001));
            assert!(near.normals().iter().all(|v| v.is_finite()));
            let repeat = plan.build(&layout, &terrain, REEF_TRIANGLES);
            assert_eq!(near.positions, repeat.positions);
            assert_eq!(near.indices, repeat.indices);
            eprintln!(
                "pit.{x}.{y}: {} colonies, {} near / {} far triangles, {elapsed:?} near build",
                plan.patches.len(),
                near.triangle_count(),
                far.triangle_count()
            );
        }
    }

    #[test]
    fn reef_buttresses_are_visible_at_both_lods_and_hero_shares_stay_bounded() {
        for (x, y) in [(-11, -12), (-7, -12), (6, 8)] {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let layout = pit_room(&ctx);
            let terrain = terrain(&ctx);
            let schools = schools(&ctx, &layout, &terrain);
            let plan = GardenPlan::new(&ctx, &layout, &terrain, &schools);
            let mut bases = 0;
            let mut heroes = 0;
            let mut area = 0.;
            for &patch in &plan.patches {
                let radius = 0.64 + 0.40 * patch.density + 0.16 * unit(patch.key ^ 0xab71);
                let near = buttress(
                    patch,
                    (&layout, &terrain),
                    patch.center,
                    radius,
                    patch.key,
                    Detail::Mid,
                    &schools,
                );
                let far = buttress(
                    patch,
                    (&layout, &terrain),
                    patch.center,
                    radius,
                    patch.key,
                    Detail::Stand,
                    &schools,
                );
                assert_eq!(near.as_ref().map(|v| v.1), far.as_ref().map(|v| v.1));
                if let Some((mesh, top)) = near {
                    bases += 1;
                    heroes += usize::from(patch.hero);
                    for p in mesh.positions.as_chunks::<3>().0 {
                        let (floor, _) = terrain.surface(p[0], p[2]).unwrap();
                        assert!(p[1] >= floor && p[1] <= floor + 0.171 && p[1] < DATUM);
                        let point = [p[0], p[2]];
                        let ceiling = swim_ceiling(&schools, point, point);
                        assert!(p[1] <= ceiling + 0.0001);
                    }
                    let p = mesh.positions.as_chunks::<3>().0;
                    for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
                        let [a, b, c] = [p[a as usize], p[b as usize], p[c as usize]];
                        area += ((b[0] - a[0]) * (c[2] - a[2]) - (b[2] - a[2]) * (c[0] - a[0]))
                            .abs()
                            * 0.5;
                    }
                    let (bed, _) = terrain.surface(top[0], top[2]).unwrap();
                    assert!(top[1] > bed);
                }
            }
            let start = std::time::Instant::now();
            let near = plan.build(&layout, &terrain, REEF_TRIANGLES);
            let elapsed = start.elapsed();
            let far = plan.build(&layout, &terrain, REEF_FAR_TRIANGLES);
            eprintln!("pit.{x}.{y}: {bases}/{} buttresses, {heroes} hero bases, {area:.1} m2, near/far {}/{}, near build {elapsed:?}",plan.patches.len(),near.triangle_count(),far.triangle_count());
            assert!(bases >= 8 && heroes > 0 && area > 3.);
            assert!(
                near.triangle_count() <= REEF_TRIANGLES
                    && far.triangle_count() <= REEF_FAR_TRIANGLES
            );
            assert!(near.triangle_count() > far.triangle_count());
        }
    }

    #[test]
    fn deep_reef_reference_and_fully_flooded_room_keep_dense_spatial_coverage() {
        let ctx = PitRoomContext {
            seed: 0x0B1D5EED,
            x: -11,
            y: -12,
        };
        let layout = pit_room(&ctx);
        let bed = terrain(&ctx);
        let sites = schools(&ctx, &layout, &bed);
        let actual = patches(&ctx, &layout, &bed, &sites);
        assert!(
            actual.iter().any(|p| distance(p.center, [-16., 0.]) < 3.0),
            "reference dive must approach a reef island"
        );
        let reef = garden(&ctx, &layout, &bed, &sites, REEF_TRIANGLES);
        assert!(
            reef.triangle_count() > 7_500,
            "reference reef cost {}",
            reef.triangle_count()
        );
        assert!(reef.triangle_count() <= REEF_TRIANGLES);
        let mut flooded = bed.clone();
        flooded.heights.fill(-3.6);
        let schools = schools(&ctx, &layout, &flooded);
        let patches = patches(&ctx, &layout, &flooded, &schools);
        let dense = garden(&ctx, &layout, &flooded, &schools, REEF_TRIANGLES);
        assert!(patches.len() > 65, "{} island sites", patches.len());
        assert!(
            (19_000..=REEF_TRIANGLES).contains(&dense.triangle_count()),
            "{} reef triangles",
            dense.triangle_count()
        );
        for corner in [[-10., -10.], [10., -10.], [-10., 10.], [10., 10.]] {
            assert!(patches.iter().any(|p| distance(p.center, corner) < 7.));
        }
        assert!(dense
            .positions
            .as_chunks::<3>()
            .0
            .iter()
            .any(|p| p[1] > -2.8));
        assert!(dense.normals().iter().all(|v| v.is_finite()));
        let far = garden(&ctx, &layout, &flooded, &schools, REEF_FAR_TRIANGLES);
        assert!(far.triangle_count() > 2_000 && far.triangle_count() <= REEF_FAR_TRIANGLES);
        assert!(far.triangle_count() < dense.triangle_count());
    }

    #[test]
    fn playable_dive_shelves_have_occupied_schools() {
        let mut visible = 0;
        for (x, y) in [(-11, -12), (6, 8), (6, 9), (-9, -16), (-10, -17)] {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let layout = pit_room(&ctx);
            let terrain = terrain(&ctx);
            let start = std::time::Instant::now();
            let sites = schools(&ctx, &layout, &terrain);
            eprintln!("pit.{x}.{y}: {:?} survey, {sites:?}", start.elapsed());
            for s in sites {
                assert!(sheltered_depth(&terrain, s.center, s.radius).unwrap() >= 0.95);
                assert!(s.minimum_depth - s.below >= 0.4199);
                visible += usize::from(s.marine);
            }
        }
        assert!(visible >= 3);
    }

    #[test]
    fn warm_and_cold_schools_follow_deep_marine_shelves_and_budgets() {
        let mut warm = 0;
        let mut cold = 0;
        'sites: for x in (-120..=120).step_by(12) {
            for y in (-120..=120).step_by(12) {
                let ctx = PitRoomContext {
                    seed: DEFAULT_SEED,
                    x,
                    y,
                };
                if survey(ctx.seed, (x, y), 0., 0.).sea < 0.52 {
                    continue;
                }
                let layout = pit_room(&ctx);
                let ground = terrain(&ctx);
                let first = schools(&ctx, &layout, &ground);
                assert_eq!(first, schools(&ctx, &layout, &ground));
                for school in first.iter().filter(|s| s.marine) {
                    if school.warm {
                        warm += 1;
                    } else {
                        cold += 1;
                    }
                    assert!((0. ..=5.).contains(&school.fish.code()));
                    for j in 0..8 {
                        let p = offset(school.center, j as f32 * TAU / 8., school.radius);
                        let h = ground.surface(p[0], p[1]).unwrap().0;
                        assert!(h < DATUM - school.below - 0.14);
                    }
                    let fish = fish_mesh(*school);
                    assert_eq!(fish.positions.len(), fish.colors.len());
                    assert_eq!(fish.positions.len() / 3 * 2, fish.uv.len());
                    assert!(fish
                        .indices
                        .iter()
                        .all(|&i| (i as usize) < fish.positions.len() / 3));
                    assert!(fish.positions.iter().all(|v| v.is_finite()));
                    assert!(fish.indices.len() / 3 < 5400);
                }
                let reef = garden(&ctx, &layout, &ground, &first, REEF_TRIANGLES);
                assert!(reef.triangle_count() <= REEF_TRIANGLES);
                assert!(reef
                    .positions
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .all(|p| p[1] <= DATUM + 0.001));
                assert!(reef.normals().iter().all(|v| v.is_finite()));
                if warm > 0 && cold > 0 {
                    break 'sites;
                }
            }
        }
        assert!(warm > 0 && cold > 0, "warm={warm}, cold={cold}");
    }
}
