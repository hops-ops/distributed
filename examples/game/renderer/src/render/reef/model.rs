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
    pub seed: u32,
    pub count: usize,
    pub fish: Fish,
    pub marine: bool,
    pub warm: bool,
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
            if deep < 0.78 {
                continue;
            }
            let sample = survey(ctx.seed, (ctx.x, ctx.y), p[0], p[1]);
            let marine = sample.sea > 0.16;
            let radius =
                (1.28 + 0.36 * unit(key ^ 57) + 0.38 * (deep - 1.).clamp(0., 1.)).min(2.15);
            if !clear(layout, p, radius) {
                continue;
            }
            // All eight perimeter directions and the inner ring have sufficient
            // water for the complete school trajectory, with space above bed.
            let mut minimum = deep;
            for k in 0..16 {
                let a = k as f32 * TAU / 8.;
                let q = offset(p, a, if k < 8 { radius } else { radius * 0.52 });
                minimum = minimum.min(terrain.surface(q[0], q[1]).map_or(-1., |(h, _)| DATUM - h));
            }
            if minimum < 0.68 {
                continue;
            }
            let altitude = grid::height(ctx.seed, (ctx.x, ctx.y), (axis(p[0]), axis(p[1])));
            let warm = marine && altitude < 0.56;
            let fish = if warm {
                [Fish::Tang, Fish::Butterfly, Fish::Wrasse, Fish::Anthias][key as usize % 4]
            } else if marine {
                Fish::Cod
            } else {
                Fish::Trout
            };
            let below = (minimum * 0.46).clamp(0.36, 1.22);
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
pub(super) const REEF_TRIANGLES: usize = 34_000;
pub(super) const REEF_FAR_TRIANGLES: usize = 10_000;

#[derive(Clone, Copy)]
struct ReefPatch {
    center: [f32; 2],
    key: u32,
    warm: bool,
    density: f32,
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
            SeaCactus,
            SeaFeather,
            RedOgo,
        ]
    };
    if !patch.warm && depth > 0.72 && (index == 0 || unit(seed ^ 127) < 0.31) {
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
    } else {
        choices[1 + (seed as usize % (choices.len() - 1))]
    };
    let info = species.info();
    let mut root = Root::new(species, position, seed);
    root.water_depth = depth;
    let scale = 0.80 + 0.46 * unit(seed ^ 15);
    let size = match species {
        SeaFan => 0.98,
        TableCoral => 0.76,
        BrainCoral => 0.54,
        CushionSponge | SeaAnemone | ReefRose => 0.43,
        SeaStar | SeaCucumber => 0.13,
        TurtleGrass | SeaFeather => 0.78,
        ScrollAlga | SeaCactus => 0.52,
        _ => 0.65,
    };
    root.height = (size * scale * if index == 0 { 1.16 } else { 0.90 })
        .min(depth * 0.82)
        .max(0.06);
    root.state.maturity = 0.35 + 0.43 * unit(seed ^ 40);
    root.state.growth = 0.78 + 0.22 * unit(seed ^ 19);
    root.vigor = 0.94;
    root.exposure = 0.85;
    let mut mesh = botany::get_plant_data(&root, detail);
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
                *v = (*v + 0.12 * a) * 1.10;
            }
        }
    }
    mesh
}

/// A shared spatial survey. Both LODs use identical patch centres and
/// their original individual triangle budgets.
pub(super) struct GardenPlan {
    patches: Vec<ReefPatch>,
}

impl GardenPlan {
    pub fn new(
        ctx: &PitRoomContext,
        layout: &PitRoomLayout,
        terrain: &RoomTerrain,
        schools: &[School],
    ) -> Self {
        Self {
            patches: patches(ctx, layout, terrain, schools),
        }
    }

    pub fn empty(&self) -> bool {
        self.patches.is_empty()
    }

    pub fn chunk(&self) -> usize {
        self.patches.len().div_ceil(8).clamp(1, 24)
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
        let share = (self.budget / plan.patches.len()).max(32);
        let end = self.next.saturating_add(count).min(plan.patches.len());
        for &patch in &plan.patches[self.next..end] {
            append_patch(&mut self.mesh, patch, share, self.budget, layout, terrain);
        }
        self.next = end;
    }
}

fn append_patch(
    mesh: &mut Mesh,
    patch: ReefPatch,
    share: usize,
    budget: usize,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
) {
    let start = mesh.triangle_count();
    let count = if share < 320 {
        7
    } else if share < 600 {
        11
    } else {
        16
    };
    for i in 0..count {
        let remaining = share.saturating_sub(mesh.triangle_count() - start);
        if remaining < 8 {
            break;
        }
        let seed = patch.key ^ ((i + 1) as u32).wrapping_mul(0x9e3779b9);
        let r = if i == 0 {
            0.
        } else {
            (0.30 + 1.20 * (i as f32 / (count - 1) as f32).sqrt())
                * (0.85 + 0.22 * unit(seed ^ 47))
                * (0.8 + 0.33 * patch.density)
        };
        let p = offset(patch.center, i as f32 * 2.399, r);
        if !clear(layout, p, 0.13) {
            continue;
        }
        let Some((bed, _)) = terrain.surface(p[0], p[1]) else {
            continue;
        };
        let depth = DATUM - bed;
        if depth < 0.29 {
            continue;
        }
        let position = [p[0], bed, p[1]];
        let mut detail = if i == 0 && share >= 700 {
            Detail::Near
        } else if i == 0 || i % 4 == 0 || share > 720 {
            Detail::Mid
        } else {
            Detail::Far
        };
        let mut plant = specimen(patch, i, depth, position, seed, detail);
        if i == 0 && plant.triangle_count() > remaining {
            detail = Detail::Far;
            plant = specimen(patch, i, depth, position, seed, detail);
        }
        if plant.triangle_count() > remaining && detail > Detail::Stand {
            plant = specimen(patch, i, depth, position, seed, Detail::Stand);
        }
        let cost = plant.triangle_count();
        let allowance = if i == 0 {
            remaining + share / 3
        } else {
            remaining
        };
        if cost <= allowance && mesh.triangle_count() + cost <= budget {
            mesh.append(plant);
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
    fn fin(&mut self, id: usize, scale: f32, root: [f32; 3], contour: &[[f32; 3]], tone: [f32; 3]) {
        let base = self.vert(
            root.map(|v| v * scale),
            uv(id, root[0], 1.05),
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
                uv(id, mid[0], 1.48),
                tone.map(|v| v * ridge),
            );
            self.vert(
                p.map(|v| v * scale),
                uv(id, p[0], 1.90),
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
        let sides = 12;
        let start = mesh.positions.len() as u32 / 3;
        for (x, r) in rings {
            for j in 0..=sides {
                let a = j as f32 * TAU / sides as f32;
                let y = a.cos() * body * r * scale;
                let z = a.sin() * profile.width * r * scale;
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
        // The swept caudal membrane has rounded lobes and a raised fan of
        // rays around the peduncle. Reef butterflyfish and wrasse retain a
        // rounded tail; the anthias and cold pelagic fish have deeper forks.
        let forked = matches!(school.fish, Fish::Anthias | Fish::Trout | Fish::Tang);
        let tail = profile.tail;
        let notch = if forked { -0.61 } else { -0.72 };
        mesh.fin(
            id,
            scale,
            [-0.465, 0., 0.],
            &[
                [-0.47, tail * 0.09, 0.],
                [-0.55, tail * 0.59, 0.],
                [-0.65, tail * 0.94, 0.],
                [-0.72, tail, 0.],
                [-0.75, tail * 0.79, 0.],
                [-0.71, tail * 0.47, 0.],
                [notch, 0., 0.],
                [-0.71, -tail * 0.47, 0.],
                [-0.75, -tail * 0.79, 0.],
                [-0.72, -tail, 0.],
                [-0.65, -tail * 0.94, 0.],
                [-0.55, -tail * 0.59, 0.],
                [-0.47, -tail * 0.09, 0.],
            ],
            profile.fin,
        );
        // Curving dorsal rays follow the high back, and a shorter anal fin
        // trails behind the lower abdomen. A visible ridge separates the
        // membrane from the solid body.
        let high = if matches!(school.fish, Fish::Tang | Fish::Butterfly) {
            1.30
        } else {
            1.44
        };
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
        );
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
            );
            // A contrasting eye ring and small pupil sit on each side of
            // the head, just forward of the gill cover.
            let center = [
                0.343 * scale,
                0.07 * scale,
                sign * profile.width * scale * 0.71,
            ];
            let pupil = mesh.vert(
                [center[0], center[1], center[2] + 0.015 * scale * sign],
                uv(id, 0.34, 2.5),
                [0.025, 0.033, 0.034],
            );
            let first = mesh.positions.len() as u32 / 3;
            for k in 0..7 {
                let a = k as f32 * TAU / 7.;
                mesh.vert(
                    [
                        center[0] + a.cos() * scale * 0.042,
                        center[1] + a.sin() * scale * 0.042,
                        center[2] + 0.009 * scale * sign,
                    ],
                    uv(id, 0.34, 2.5),
                    [0.72, 0.76, 0.49],
                );
            }
            for k in 0..7u32 {
                mesh.indices.extend([pupil, first + k, first + (k + 1) % 7]);
            }
            let gill0 = mesh.vert(
                [
                    0.20 * scale,
                    body * 0.61 * scale,
                    sign * profile.width * 0.74 * scale,
                ],
                uv(id, 0.2, 2.8),
                mix(profile.back, [0.08, 0.13, 0.13], 0.55),
            );
            let gill1 = mesh.vert(
                [
                    0.155 * scale,
                    -body * 0.62 * scale,
                    sign * profile.width * 0.83 * scale,
                ],
                uv(id, 0.15, 2.8),
                profile.back,
            );
            let gill2 = mesh.vert(
                [
                    0.185 * scale,
                    -body * 0.57 * scale,
                    sign * profile.width * 0.87 * scale,
                ],
                uv(id, 0.18, 2.8),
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
