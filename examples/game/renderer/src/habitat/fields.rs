//! Decorative cultivation on surveyed dry parcels. The working garden is
//! reserved by the authority and remains a separate harvestable feature.
use super::{apply_damage, focus::Catalogue, garden_reserved, reserved, site, Cover, CoverScars};
use crate::architecture::RoadNetwork;
use distributed_game_world::{
    botany::{self, Biome, BiomeInfo, Detail, Organ, PlantTexture, Root, Season, Species},
    ecology::MAX_RISE,
};
use game_sim::{
    arena::HALF,
    grid,
    mobpit::{drainage::BASIN, living::Sites, PitRoomContext, PitRoomLayout, RoomTerrain},
};

const STEP: f32 = 0.5;
const SIDE: usize = 80;
const DRY: f32 = -BASIN.bank + MAX_RISE + 0.06;

/// The source's twelve bed plans and seven seeded arable profiles become
/// organized field parcels when selected in the local planting preview.
pub(crate) fn profile(preset: Option<&str>) -> Option<&'static BiomeInfo> {
    let Biome::Preset(p) = botany::habitat(preset?)? else {
        return None;
    };
    (!p.rows.is_empty()
        || matches!(
            p.id,
            "palatinate"
                | "medieval"
                | "albLentils"
                | "cloverLey"
                | "coverCrop"
                | "aftermath"
                | "fallow"
        ))
    .then_some(p)
}

#[derive(Clone, Debug)]
struct Parcel {
    center: [f32; 2],
    length: f32,
    width: f32,
    east_west: bool,
    seed: u32,
    rows: Vec<f32>,
    roots: Vec<Root>,
    edge_colors: [[f32; 3]; 8],
}

impl Parcel {
    fn point(&self, along: f32, across: f32) -> [f32; 2] {
        let [x, z] = if self.east_west {
            [along, across]
        } else {
            [-across, along]
        };
        [self.center[0] + x, self.center[1] + z]
    }
    fn contains(&self, [x, z]: [f32; 2], margin: f32) -> bool {
        let [dx, dz] = [(x - self.center[0]).abs(), (z - self.center[1]).abs()];
        let (along, across) = if self.east_west { (dx, dz) } else { (dz, dx) };
        along <= self.length * 0.5 + margin && across <= self.width * 0.5 + margin
    }
    fn ridge(&self, across: f32) -> f32 {
        let distance = self
            .rows
            .iter()
            .map(|v| (v - across).abs())
            .fold(f32::INFINITY, f32::min);
        (1. - distance / 0.26).clamp(0., 1.).powi(2)
    }
    fn edge(&self, along: f32, across: f32) -> f32 {
        let margin = (self.length * 0.5 - along.abs()).min(self.width * 0.5 - across.abs());
        (margin / 0.20).clamp(0., 1.)
    }
    fn surface(&self, terrain: &RoomTerrain, along: f32, across: f32) -> [f32; 3] {
        let [x, z] = self.point(along, across);
        let h = terrain.surface(x, z).expect("surveyed parcel floor").0;
        let ridge = self.ridge(across) * (0.62 + 0.38 * self.noise(along, across, 3.2, 0x177));
        let y = h + 0.018 + self.edge(along, across) * (0.014 + ridge * 0.051);
        [x, y, z]
    }

    fn margin(&self, along: f32, across: f32) -> f32 {
        (self.length * 0.5 - along.abs()).min(self.width * 0.5 - across.abs())
    }

    fn noise(&self, along: f32, across: f32, scale: f32, salt: u32) -> f32 {
        let [x, z] = [along * scale, across * scale];
        let [i, j] = [x.floor() as i32, z.floor() as i32];
        let smooth = |t: f32| t * t * (3. - 2. * t);
        let sample = |dx, dz| grid::unit(botany::cell_seed(self.seed ^ salt, i + dx, j + dz));
        let mix = |a, b, t| a + (b - a) * t;
        let u = smooth(x - i as f32);
        let v = smooth(z - j as f32);
        mix(
            mix(sample(0, 0), sample(1, 0), u),
            mix(sample(0, 1), sample(1, 1), u),
            v,
        )
    }

    // Cultivation stays within the surveyed rectangle, but its last spade
    // strokes and worn ends have gently irregular, inward-curved boundaries.
    fn irregular_edge(&self, u: f32, v: f32) -> [f32; 2] {
        let along_edge = (1. - (self.length * 0.5 - u.abs()) / 0.46).clamp(0., 1.);
        let across_edge = (1. - (self.width * 0.5 - v.abs()) / 0.42).clamp(0., 1.);
        let a = 0.025 + 0.16 * self.noise(u, v, 1.7, 0x18a);
        let b = 0.018 + 0.13 * self.noise(u, v, 2.1, 0x4b1);
        [
            u - u.signum() * along_edge * a,
            v - v.signum() * across_edge * b,
        ]
    }

    fn local_edge_colors(
        &mut self,
        ctx: &PitRoomContext,
        layout: &PitRoomLayout,
        terrain: &RoomTerrain,
        coast: &distributed_game_world::water::coast::Coast,
    ) {
        let [u, v] = [self.length * 0.5, self.width * 0.5];
        let positions: Vec<_> = [
            [-u, -v],
            [0., -v],
            [u, -v],
            [u, 0.],
            [u, v],
            [0., v],
            [-u, v],
            [-u, 0.],
        ]
        .into_iter()
        .flat_map(|[a, b]| {
            let [x, z] = self.point(a, b);
            [x, terrain.surface(x, z).expect("surveyed edge").0, z]
        })
        .collect();
        let colors = super::coastal_soil(ctx, layout, &positions, coast);
        self.edge_colors.copy_from_slice(colors.as_chunks::<3>().0);
    }

    fn edge_color(&self, u: f32, v: f32) -> [f32; 3] {
        let a = (u / self.length + 0.5).clamp(0., 1.);
        let b = (v / self.width + 0.5).clamp(0., 1.);
        let interpolate = |first: usize, middle: usize, last: usize, t: f32| {
            if t <= 0.5 {
                mix_color(self.edge_colors[first], self.edge_colors[middle], 2. * t)
            } else {
                mix_color(
                    self.edge_colors[middle],
                    self.edge_colors[last],
                    2. * t - 1.,
                )
            }
        };
        let du = self.length * 0.5 - u.abs();
        let dv = self.width * 0.5 - v.abs();
        let side = if v < 0. {
            interpolate(0, 1, 2, a)
        } else {
            interpolate(6, 5, 4, a)
        };
        let end = if u < 0. {
            interpolate(0, 7, 6, b)
        } else {
            interpolate(2, 3, 4, b)
        };
        // Blend adjacent side samples independently at the rounded corners.
        mix_color(end, side, du / (du + dv).max(0.001))
    }
}

#[derive(Default)]
pub(crate) struct FieldPlan {
    parcels: Vec<Parcel>,
}

#[derive(Clone, Copy)]
struct Rect {
    x: usize,
    z: usize,
    w: usize,
    h: usize,
    east_west: bool,
}
impl Rect {
    fn center(self) -> [f32; 2] {
        [
            -HALF + (self.x as f32 + self.w as f32 * 0.5) * STEP,
            -HALF + (self.z as f32 + self.h as f32 * 0.5) * STEP,
        ]
    }
}

fn prefix(mask: &[bool]) -> Vec<u16> {
    let stride = SIDE + 1;
    let mut sum = vec![0; stride * stride];
    for z in 0..SIDE {
        let mut row = 0;
        for x in 0..SIDE {
            row += u16::from(mask[z * SIDE + x]);
            sum[(z + 1) * stride + x + 1] = sum[z * stride + x + 1] + row;
        }
    }
    sum
}
fn clear(sum: &[u16], r: Rect) -> bool {
    let stride = SIDE + 1;
    // Include a half-metre walking margin around the tilled surface.
    let [x, z, w, h] = [r.x - 1, r.z - 1, r.w + 2, r.h + 2];
    let count = sum[(z + h) * stride + x + w] + sum[z * stride + x];
    count == sum[z * stride + x + w] + sum[(z + h) * stride + x]
}

fn unsafe_tiles(
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
    sites: &Sites,
    roads: &RoadNetwork,
) -> Vec<bool> {
    let circles: Vec<_> = sites.cylinders().chain(sites.ledge()).collect();
    (0..SIDE * SIDE)
        .map(|i| {
            let p = [
                -HALF + (i % SIDE) as f32 * STEP + STEP * 0.5,
                -HALF + (i / SIDE) as f32 * STEP + STEP * 0.5,
            ];
            let [x, z] = p;
            x.abs().min(z.abs()) < 1.25
                || (x.abs() - 4.5).hypot(z.abs() - 4.5) < 1.5
                || reserved(layout, x, z)
                || roads.covers(p)
                || sites.garden.is_some_and(|g| garden_reserved(g, x, z))
                || sites.ruin.is_some_and(|r| !r.clear(p, 0.75))
                || circles
                    .iter()
                    .any(|(q, r, _)| (x - q[0]).hypot(z - q[1]) < r + 0.75)
                || layout.mobs.iter().any(|m| (x - m.x).hypot(z - m.y) < 0.65)
                || [
                    [0., 0.],
                    [-0.25, -0.25],
                    [0.25, -0.25],
                    [-0.25, 0.25],
                    [0.25, 0.25],
                ]
                .into_iter()
                .any(|[dx, dz]| {
                    terrain
                        .surface(x + dx, z + dz)
                        .is_none_or(|(h, slope)| h < DRY || slope[0].hypot(slope[1]) > 0.48)
                })
        })
        .collect()
}

fn choose_rect(mask: &[bool], seed: u32, anchor: [f32; 2], auto: bool) -> Option<Rect> {
    let sum = prefix(mask);
    let mut best = None;
    let mut top = f32::NEG_INFINITY;
    for (length, width) in [(16, 10), (14, 8), (12, 7), (10, 6), (8, 5), (6, 4)] {
        for east_west in [true, false] {
            let (w, h) = if east_west {
                (length, width)
            } else {
                (width, length)
            };
            for z in 2..SIDE - h - 2 {
                for x in 2..SIDE - w - 2 {
                    let r = Rect {
                        x,
                        z,
                        w,
                        h,
                        east_west,
                    };
                    if !clear(&sum, r) {
                        continue;
                    }
                    let p = r.center();
                    let reach = (p[0] - anchor[0]).hypot(p[1] - anchor[1]);
                    if auto && reach > 13. {
                        continue;
                    }
                    // Favor a coherent patch near the current room's entry or
                    // working garden, while keeping every eligible size viable.
                    let score = (w * h) as f32 * 0.11 - reach * (if auto { 0.53 } else { 0.36 })
                        + 0.7
                            * grid::unit(grid::mix(
                                seed,
                                length as u32 * 29 + width as u32,
                                x as i32,
                                z as i32,
                            ));
                    if score > top {
                        top = score;
                        best = Some(r);
                    }
                }
            }
        }
    }
    best
}

impl FieldPlan {
    pub(crate) fn survey(
        ctx: &PitRoomContext,
        layout: &PitRoomLayout,
        terrain: &RoomTerrain,
        sites: &Sites,
        roads: &RoadNetwork,
        preset: Option<&str>,
    ) -> Self {
        let seed = grid::mix(ctx.seed, 0x713bf, ctx.x, ctx.y);
        let explicit = profile(preset);
        let (profile, anchor, count) = if let Some(profile) = explicit {
            (profile, [4.5, 4.5], 3)
        } else {
            let Some(garden) = sites.garden else {
                return Self::default();
            };
            // Supplementary agricultural parcels live near an existing
            // kitchen garden and portray grains or cover crops. The actual
            // harvest interactions remain on the three occupied beds.
            let soil = site(ctx, garden.center[0], garden.center[1]);
            if preset.is_some()
                || layout.boss
                || layout.biome == 0
                || seed.is_multiple_of(3)
                || soil.moisture < 0.28
            {
                return Self::default();
            }
            // The low ternary digit already selected the fallow rooms.
            let id = ["medieval", "cloverLey", "coverCrop"][(seed as usize / 3) % 3];
            let Some(Biome::Preset(p)) = botany::habitat(id) else {
                return Self::default();
            };
            (p, garden.center, 1)
        };
        let auto = explicit.is_none();
        let mut mask = unsafe_tiles(layout, terrain, sites, roads);
        let mut parcels = Vec::new();
        let coast = game_sim::mobpit::drainage::coast(ctx.seed, (ctx.x, ctx.y));
        for i in 0..count {
            let key = grid::hash32(seed ^ (i as u32).wrapping_mul(0x9e3779b9));
            let Some(r) = choose_rect(&mask, key, anchor, auto) else {
                break;
            };
            let length = (if r.east_west { r.w } else { r.h }) as f32 * STEP;
            let width = (if r.east_west { r.h } else { r.w }) as f32 * STEP;
            let rows = botany::field_rows(profile, key, length, width);
            let mut parcel = Parcel {
                center: r.center(),
                length,
                width,
                east_west: r.east_west,
                seed: key,
                rows: rows.rows,
                roots: Vec::new(),
                edge_colors: [[0.4; 3]; 8],
            };
            parcel.local_edge_colors(ctx, layout, terrain, &coast);
            let mut roots = rows.roots;
            // Recover a few widely spaced seedlings within their original
            // species section. A repeated row can then develop a full leafy
            // canopy without growing into its neighboring walking lane.
            let mut seedlings = Vec::new();
            for pair in roots.windows(2) {
                let [a, b] = pair else { continue };
                if a.species != b.species
                    || (a.position[2] - b.position[2]).abs() > 0.12
                    || b.position[0] - a.position[0] < 0.56
                    || seedlings.len() + roots.len() >= 144
                {
                    continue;
                }
                let mut root = *a;
                root.seed = grid::hash32(a.seed ^ b.seed ^ 0xc57);
                root.variant = (root.seed % u32::from(root.species.info().variants)) as u8;
                root.position = [
                    (a.position[0] + b.position[0]) * 0.5,
                    0.,
                    (a.position[2] + b.position[2]) * 0.5,
                ];
                root.height *= 0.84 + 0.10 * grid::unit(root.seed ^ 12);
                root.yaw += (grid::unit(root.seed ^ 39) - 0.5) * 0.8;
                seedlings.push(root);
            }
            roots.extend(seedlings);
            for mut root in roots {
                let [along, _, across] = root.position;
                root.position = parcel.surface(terrain, along, across);
                root.slope = terrain
                    .surface(root.position[0], root.position[2])
                    .unwrap()
                    .1;
                if !parcel.east_west {
                    root.yaw += std::f32::consts::FRAC_PI_2;
                }
                let fullness = match root.species.info().recipe {
                    botany::Recipe::Root
                    | botany::Recipe::Rosette
                    | botany::Recipe::Cabbage
                    | botany::Recipe::Broadleaf => 1.42,
                    botany::Recipe::Fruit | botany::Recipe::Vine => 1.18,
                    _ => 1.12,
                };
                root.height = (root.height * fullness).clamp(0.11, 1.22);
                parcel.roots.push(root);
            }
            for z in r.z - 1..r.z + r.h + 1 {
                for x in r.x - 1..r.x + r.w + 1 {
                    mask[z * SIDE + x] = true;
                }
            }
            parcels.push(parcel);
        }
        Self { parcels }
    }

    pub(crate) fn contains(&self, p: [f32; 2], margin: f32) -> bool {
        self.parcels.iter().any(|r| r.contains(p, margin))
    }

    /// Keep only some of the crops.
    #[cfg(any(test, target_arch = "wasm32"))]
    pub(crate) fn retain(&mut self, keep: impl Fn(&Root) -> bool) {
        for parcel in &mut self.parcels {
            parcel.roots.retain(&keep);
        }
    }

    /// The field's cached crowns and geometry remain in the ordinary cover
    /// draw. Dynamic fire, season and soil pigments use the same scar sample.
    pub(crate) fn append(
        &self,
        mesh: &mut Cover,
        terrain: &RoomTerrain,
        detail: Detail,
        season: Season,
        scars: &CoverScars,
        cover: &mut Catalogue,
    ) {
        for parcel in &self.parcels {
            parcel.soil(mesh, terrain, detail, scars, cover);
            parcel.crops(mesh, detail, season, scars, cover);
            parcel.fringe(mesh, terrain, detail, season, scars, cover);
        }
    }
}

fn mix_color(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t.clamp(0., 1.))
}

impl Parcel {
    fn soil_color(&self, u: f32, v: f32, scar: f32) -> [f32; 3] {
        // Cool dark humus, churned aggregate and compressed treadways
        // differ in pigment and grain size. Natural patch noise crosses
        // rows while the raised furrows retain their own soft relief bands.
        let moist = botany::pigment(0x31291f).map(f32::sqrt);
        let dry = botany::pigment(0x584a34).map(f32::sqrt);
        let ridge = botany::pigment(0x62513e).map(f32::sqrt);
        let lane = botany::pigment(0x716451).map(f32::sqrt);
        let soot = botany::pigment(0x271f1a).map(f32::sqrt);
        let fine = self.noise(u, v, 8.5, 0x1953);
        let patch = self.noise(u, v, 1.2, 0xba9);
        let churn = self.noise(u, v, 3.6, 0xfcd);
        let distance = self
            .rows
            .iter()
            .map(|a| (a - v).abs())
            .fold(f32::INFINITY, f32::min);
        let packed = ((distance - 0.29) / 0.19)
            .clamp(0., 1.)
            .max((0.46 - (self.length * 0.5 - u.abs())) / 0.46);
        let base = mix_color(moist, dry, patch * 0.58 + churn * 0.42);
        let raised = mix_color(base, ridge, self.ridge(v) * (0.30 + 0.48 * churn));
        let color = mix_color(raised, lane, packed * (0.30 + 0.30 * patch))
            .map(|c| c * (0.72 + 0.48 * fine));
        let margin = (self.margin(u, v) / 0.43).clamp(0., 1.);
        let fade = margin * margin * (3. - 2. * margin);
        let color = mix_color(self.edge_color(u, v), color, fade);
        mix_color(color, soot, scar * 0.84 * fade)
    }

    fn soil_vertex(mesh: &mut Cover, pos: [f32; 3], color: [f32; 3], uv: [f32; 2]) {
        mesh.positions.extend(pos);
        mesh.colors.extend(color);
        mesh.wind.extend([0., 0.]);
        mesh.organs.push(Organ::Tissue);
        mesh.maps.push(PlantTexture::Surface);
        mesh.texcoords.extend(uv);
    }

    fn soil(
        &self,
        mesh: &mut Cover,
        terrain: &RoomTerrain,
        detail: Detail,
        scars: &CoverScars,
        cover: &mut Catalogue,
    ) {
        let (along_step, across_step) = if detail >= Detail::Mid {
            (0.42, 0.14)
        } else {
            (0.85, 0.28)
        };
        let cols = (self.length / along_step).ceil() as usize;
        let rows = (self.width / across_step).ceil() as usize;
        let at = |i: usize, j: usize| {
            [
                self.length * (i as f32 / cols as f32 - 0.5),
                self.width * (j as f32 / rows as f32 - 0.5),
            ]
        };
        for j in 0..rows {
            for i in 0..cols {
                let quad = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
                let mut foot = [[0.; 2]; 4];
                let start = mesh.positions.len() as u32 / 3;
                for (k, [u, v]) in quad.into_iter().enumerate() {
                    let [a, b] = self.irregular_edge(u, v);
                    let [x, z] = self.point(a, b);
                    foot[k] = [x, z];
                    let h = terrain.surface(x, z).expect("surveyed parcel floor").0;
                    let ridge = self.ridge(b) * (0.62 + 0.38 * self.noise(a, b, 3.2, 0x177));
                    let pos = [x, h + 0.018 + self.edge(u, v) * (0.014 + ridge * 0.051), z];
                    let scar = scars.at([x, z]).char;
                    let color = self.soil_color(u, v, scar);
                    Self::soil_vertex(
                        mesh,
                        pos,
                        color,
                        [[0., 0.], [1., 0.], [1., 1.], [0., 1.]][k],
                    );
                }
                cover.anchor(mesh.maps.len(), &foot);
                mesh.indices
                    .extend([start, start + 2, start + 1, start, start + 3, start + 2]);
            }
        }
        if detail >= Detail::Near {
            // A few angular low aggregates break up the smooth furrow
            // silhouettes. They follow the surveyed bed, stay in the
            // narrow side of a furrow and never approach the food crowns.
            let count = (self.length * self.width * 4.).round().min(100.) as u32;
            for i in 0..count {
                let seed = grid::hash32(self.seed ^ i.wrapping_mul(0x91a97));
                let random = |salt| grid::unit(seed ^ salt);
                let u = (random(0x37) - 0.5) * (self.length - 0.7);
                let v = (random(0x935) - 0.5) * (self.width - 0.7);
                if self.ridge(v) > 0.12 || self.rows.iter().any(|a| (a - v).abs() < 0.22) {
                    continue;
                }
                let radius = 0.035 + 0.045 * random(0x299);
                let height = 0.010 + 0.017 * random(0xba3);
                let mid = self.surface(terrain, u, v);
                let scar = scars.at([mid[0], mid[2]]).char;
                let color = self
                    .soil_color(u, v, scar)
                    .map(|c| c * (0.82 + 0.23 * random(0xea5)));
                let angle = random(0x28) * std::f32::consts::TAU;
                let ring = std::array::from_fn::<_, 5, _>(|j| {
                    let phase = angle + j as f32 * std::f32::consts::TAU / 5.;
                    let r = radius * (0.65 + 0.35 * random((j as u32 + 1) * 0x371));
                    self.surface(terrain, u + r * phase.cos(), v + r * phase.sin())
                });
                let top = [mid[0], mid[1] + height, mid[2]];
                for j in 0..ring.len() {
                    let start = mesh.positions.len() as u32 / 3;
                    let tone = color.map(|c| c * (0.78 + 0.32 * random((j as u32 + 1) * 0x8e1)));
                    for (pos, uv) in [
                        (ring[j], [0., 0.]),
                        (top, [0.5, 1.]),
                        (ring[(j + 1) % ring.len()], [1., 0.]),
                    ] {
                        Self::soil_vertex(mesh, pos, tone, uv);
                    }
                    mesh.indices.extend([start, start + 1, start + 2]);
                }
                cover.anchor(mesh.maps.len(), &[[mid[0], mid[2]]]);
            }
        }
    }

    fn crops(
        &self,
        mesh: &mut Cover,
        detail: Detail,
        season: Season,
        scars: &CoverScars,
        cover: &mut Catalogue,
    ) {
        let allotment = match detail {
            Detail::Near | Detail::Macro => 11_300,
            Detail::Mid => 7_000,
            _ => 3_000,
        };
        let mut left = allotment;
        // Use the entire row distribution at near detail. Middle and far
        // retain a deterministic subset without changing any crown anchor.
        for (i, original) in self.roots.iter().enumerate() {
            let rank = grid::unit(original.seed ^ 0x178);
            if rank
                > match detail {
                    Detail::Near | Detail::Macro => 1.,
                    Detail::Mid => 0.64,
                    _ => 0.35,
                }
            {
                continue;
            }
            let mut root = *original;
            root.state.season = season;
            let scar = scars.at([root.position[0], root.position[2]]);
            if season == Season::Winter && !root.species.info().present(season)
                || scar.char >= 6. / 7.
            {
                root.species = if original.species.info().has(botany::SpeciesInfo::CEREAL) {
                    Species::Stubble
                } else {
                    Species::DryStems
                };
                root.variant = (root.seed % u32::from(root.species.info().variants)) as u8;
                root.height = if scar.char >= 6. / 7. { 0.12 } else { 0.20 } + 0.11 * rank;
                root.state.maturity = 0.98;
                root.state.fruit = 0.;
                root.state.char = scar.char;
                root.state.growth = 0.8;
                // Scorched stems remain above the black furrows.
                if scar.char >= 6. / 7. && rank > 0.50 {
                    continue;
                }
            } else {
                apply_damage(&mut root, (1. - scar.char * 1.35).max(0.), scar);
            }
            let leafy = matches!(
                root.species.info().recipe,
                botany::Recipe::Root
                    | botany::Recipe::Rosette
                    | botany::Recipe::Cabbage
                    | botany::Recipe::Broadleaf
                    | botany::Recipe::Fruit
            );
            let level = if detail >= Detail::Near && leafy && i.is_multiple_of(3) {
                Detail::Near
            } else if detail >= Detail::Near && (leafy || i.is_multiple_of(4)) {
                Detail::Mid
            } else if detail >= Detail::Mid {
                Detail::Far
            } else {
                Detail::Stand
            };
            let remaining = (self.roots.len() - i).max(1);
            let share = left / remaining;
            let mut plant = botany::get_plant_data(&root, level);
            if plant.triangle_count() > (share * 2).max(60) && level > Detail::Far {
                plant = botany::get_plant_data(&root, Detail::Far);
            }
            if plant.triangle_count() > (share * 2).max(60) && level != Detail::Stand {
                plant = botany::get_plant_data(&root, Detail::Stand);
            }
            if plant.triangle_count() <= left {
                left -= plant.triangle_count();
                mesh.append(plant);
                cover.anchor(mesh.maps.len(), &[[root.position[0], root.position[2]]]);
            }
        }
    }

    fn fringe(
        &self,
        mesh: &mut Cover,
        terrain: &RoomTerrain,
        detail: Detail,
        season: Season,
        scars: &CoverScars,
        cover: &mut Catalogue,
    ) {
        if detail < Detail::Mid {
            return;
        }
        let count = (self.length * 2.).round().min(18.) as u32;
        let mut left = 360;
        for i in 0..count {
            let seed = grid::hash32(self.seed ^ 0xd821 ^ i.wrapping_mul(0x79a));
            let random = |salt| grid::unit(seed ^ salt);
            if random(0x37) < 0.18 {
                continue;
            }
            let u = (random(0x931) - 0.5) * (self.length - 0.8);
            let side = if i.is_multiple_of(2) { -1. } else { 1. };
            let v = side * (self.width * 0.5 - 0.09 - 0.13 * random(0x81));
            let [a, b] = self.irregular_edge(u, v);
            let pos = self.surface(terrain, a, b);
            let scar = scars.at([pos[0], pos[2]]);
            if scar.char > 0.5 {
                continue;
            }
            let species = if season == Season::Winter {
                Species::DryStems
            } else {
                [
                    Species::Plantain,
                    Species::WhiteClover,
                    Species::Painterly,
                    Species::Stonecrop,
                ][seed as usize % 4]
            };
            let mut root = Root::new(species, pos, seed);
            root.height = 0.075 + 0.10 * random(0x61);
            root.state.season = season;
            root.state.maturity = 0.65;
            root.slope = terrain.surface(pos[0], pos[2]).expect("surveyed fringe").1;
            let plant = botany::get_plant_data(&root, Detail::Stand);
            if plant.triangle_count() <= left {
                left -= plant.triangle_count();
                mesh.append(plant);
                cover.anchor(mesh.maps.len(), &[[root.position[0], root.position[2]]]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::{pit_room, terrain, DEFAULT_SEED, MAX_ROOM};

    fn fixture(
        x: i32,
        y: i32,
        preset: Option<&str>,
    ) -> (
        PitRoomContext,
        PitRoomLayout,
        RoomTerrain,
        Sites,
        RoadNetwork,
        FieldPlan,
    ) {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x,
            y,
        };
        let layout = pit_room(&ctx);
        let bed = terrain(&ctx);
        let sites = Sites::new(&ctx, &layout, &bed);
        let roads = crate::architecture::settlement_plan(&ctx, &layout, &bed, &sites, false).roads;
        let plan = FieldPlan::survey(&ctx, &layout, &bed, &sites, &roads, preset);
        (ctx, layout, bed, sites, roads, plan)
    }

    #[test]
    fn crops_go_where_something_buries_them() {
        let (.., mut plan) = fixture(3, 4, Some("rootBed"));
        let count = |plan: &FieldPlan| plan.parcels.iter().map(|p| p.roots.len()).sum::<usize>();
        let all = count(&plan);
        let middle = plan.parcels[0].center[0];
        let free = |r: &Root| r.position[0] > middle;
        plan.retain(free);
        assert!((1..all).contains(&count(&plan)));
        assert!(plan.parcels.iter().flat_map(|p| &p.roots).all(free));
    }

    #[test]
    fn a_charge_tears_out_only_the_part_of_a_field_it_hits() {
        let (ctx, _, bed, _, _, plan) = fixture(-12, 18, Some("rootBed"));
        let [x, y] = plan.parcels[0].center;
        let mut room = game_sim::mobpit::RoomMovement::new(ctx);
        let mut cover = Catalogue::room(&ctx);
        let mut mesh = Cover::default();
        plan.append(
            &mut mesh,
            &bed,
            Detail::Near,
            Season::Summer,
            &CoverScars::default(),
            &mut cover,
        );
        let field = |cover: &mut Catalogue, room: &game_sim::mobpit::RoomMovement| {
            cover.excavate(room.cuts());
            mesh.positions
                .as_chunks::<3>()
                .0
                .iter()
                .enumerate()
                .filter(|(i, _)| !cover.hidden(cover.id_at(*i)))
                .flat_map(|(_, p)| *p)
                .collect::<Vec<_>>()
        };
        let near = |p: &[f32; 3]| (p[0] - x).hypot(p[2] - y) < 1.;
        let before = field(&mut cover, &room);
        assert!(before.as_chunks::<3>().0.iter().any(near));
        assert!(room.excavate([x, y, bed.surface(x, y).unwrap().0]));
        let after = field(&mut cover, &room);
        assert!(!after.as_chunks::<3>().0.iter().any(near));
        assert!(!after.is_empty() && after.len() < before.len());
    }

    #[test]
    fn real_room_parcels_preserve_terrain_routes_sites_and_seasonal_budget() {
        for (x, y, id) in [
            (3, 4, "rootBed"),
            (-3, 2, "medieval"),
            (-12, 18, "vegetables"),
            (0, 2, "medieval"),
            (-1, -2, "saxonGarden"),
            (MAX_ROOM - 1, -MAX_ROOM + 1, "albLentils"),
        ] {
            let (ctx, layout, bed, sites, roads, plan) = fixture(x, y, Some(id));
            if (x, y) == (3, 4) || (x, y) == (-12, 18) {
                assert!(!plan.parcels.is_empty(), "fixture {x}.{y} {id}");
            }
            let again = FieldPlan::survey(&ctx, &layout, &bed, &sites, &roads, Some(id));
            assert_eq!(plan.parcels.len(), again.parcels.len());
            assert!(plan.parcels.len() <= 3);
            for (parcel, other) in plan.parcels.iter().zip(&again.parcels) {
                assert_eq!(parcel.center, other.center);
                assert_eq!(parcel.roots, other.roots);
                let mut soil = Cover::default();
                parcel.soil(
                    &mut soil,
                    &bed,
                    Detail::Near,
                    &CoverScars::default(),
                    &mut Catalogue::default(),
                );
                // Each soil edge remains inside its reserved rectangle but
                // gently changes position between sampled spade strokes.
                let edge = parcel.width * 0.5;
                let offsets: Vec<_> = [-0.4, -0.2, 0., 0.2, 0.4]
                    .into_iter()
                    .map(|u| edge - parcel.irregular_edge(parcel.length * u, edge)[1])
                    .collect();
                assert!(offsets.iter().all(|&offset| offset > 0. && offset < 0.15));
                let low = offsets.iter().copied().fold(f32::INFINITY, f32::min);
                let high = offsets.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                assert!(high - low > 0.005);
                assert!(soil
                    .colors
                    .as_chunks::<3>()
                    .0
                    .windows(2)
                    .any(|p| p[0] != p[1]));

                for &[px, h, pz] in soil.positions.as_chunks::<3>().0 {
                    let floor = bed.surface(px, pz).unwrap().0;
                    assert!(floor >= DRY && (h - floor) > 0.015 && h - floor <= 0.085);
                    assert!(!reserved(&layout, px, pz));
                    assert!(!roads.covers([px, pz]));
                    assert!(sites.ruin.is_none_or(|r| r.clear([px, pz], 0.35)));
                    assert!(sites.garden.is_none_or(|g| !garden_reserved(g, px, pz)));
                    assert!(sites
                        .cylinders()
                        .chain(sites.ledge())
                        .all(|(p, r, _)| (p[0] - px).hypot(p[1] - pz) >= r));
                }
                assert!(
                    (10..=144).contains(&parcel.roots.len()),
                    "roots {}",
                    parcel.roots.len()
                );
                assert!(parcel.roots.iter().all(|r| {
                    let p = [r.position[0], r.position[2]];
                    parcel.contains(p, 0.) && plan.contains(p, 0.)
                }));
                // Adjacent fields have separated soil footprints and a
                // continuous walking lane between their planted bands.
                let extent = |p: &Parcel| {
                    if p.east_west {
                        [p.length * 0.5, p.width * 0.5]
                    } else {
                        [p.width * 0.5, p.length * 0.5]
                    }
                };
                for other in plan.parcels.iter().filter(|p| p.center != parcel.center) {
                    let a = extent(parcel);
                    let b = extent(other);
                    assert!(
                        (0..2).any(|axis| (parcel.center[axis] - other.center[axis]).abs()
                            >= a[axis] + b[axis] + 0.5)
                    );
                }
            }
            let mut sizes = Vec::new();
            for (detail, season) in [
                (Detail::Near, Season::Summer),
                (Detail::Near, Season::Winter),
                (Detail::Far, Season::Summer),
            ] {
                let mut mesh = Cover::default();
                plan.append(
                    &mut mesh,
                    &bed,
                    detail,
                    season,
                    &CoverScars::default(),
                    &mut Catalogue::default(),
                );
                assert_eq!(mesh.maps.len(), mesh.positions.len() / 3);
                assert!(mesh
                    .positions
                    .iter()
                    .chain(&mesh.colors)
                    .all(|v| v.is_finite()));
                assert!(mesh.indices.iter().all(|i| (*i as usize) < mesh.maps.len()));
                assert!(mesh.triangle_count() < 42_000);
                if !plan.parcels.is_empty() {
                    assert!(mesh.organs.contains(&Organ::Stem));
                }
                sizes.push(mesh.triangle_count());
            }
            assert!(sizes[2] <= sizes[0]);
        }
    }

    #[test]
    fn automatic_parcels_are_near_real_gardens_and_do_not_imitate_harvest_beds() {
        let mut count = 0;
        for (x, y) in [
            (-12, 18),
            (-1, -2),
            (0, 2),
            (-3, -1),
            (4, 2),
            (7, -3),
            (-9, -11),
            (-8, 3),
            (3, 4),
        ] {
            let (_, _, _, sites, _, plan) = fixture(x, y, None);
            if let Some(parcel) = plan.parcels.first() {
                let garden = sites.garden.unwrap();
                assert!(
                    (parcel.center[0] - garden.center[0])
                        .hypot(parcel.center[1] - garden.center[1])
                        <= 13.
                );
                assert!(parcel.roots.iter().all(|r| !matches!(
                    r.species.info().harvest,
                    botany::Harvest::Lift | botany::Harvest::Head | botany::Harvest::Pick
                )));
                count += 1;
            }
        }
        assert!(count > 0);
    }
}
