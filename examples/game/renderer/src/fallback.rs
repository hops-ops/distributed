//! GPU-independent mesh exports for the optional Babylon habitat renderer.
//! They use the same room survey, architecture and botany as WebGPU and
//! never mount or request a WebGPU device.
use crate::{actors, architecture, guardian, habitat, landmark, terrain_mesh};
use distributed_game_world::{
    architecture::{foundry, Mesh as Architecture, Region},
    botany::Detail,
    masonry::Building,
    surface,
    water::spectral,
};
use game_sim::mobpit::{
    earth::Excavation, living::Sites, pit_room, roads::settlement_recipes, ruin::Site, terrain,
    village, PitRoomContext, PitRoomLayout, RoomTerrain,
};
use wasm_bindgen::prelude::*;

/// A batch is handed across the Wasm boundary once. The take methods transfer
/// the owned arrays so disposing the batch releases its remaining memory.
#[wasm_bindgen]
#[derive(Default)]
pub struct HabitatMesh {
    positions: Vec<f32>,
    colors: Vec<f32>,
    indices: Vec<u32>,
}

#[wasm_bindgen]
impl HabitatMesh {
    pub fn positions(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.positions)
    }
    pub fn colors(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.colors)
    }
    pub fn indices(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.indices)
    }
}

impl HabitatMesh {
    fn append(&mut self, positions: Vec<f32>, colors: Vec<f32>, indices: Vec<u32>) {
        let start = (self.positions.len() / 3) as u32;
        self.positions.extend(positions);
        self.colors.extend(colors);
        self.indices.extend(indices.into_iter().map(|i| start + i));
    }

    fn append_architecture(&mut self, mut mesh: Architecture, origin: [f32; 3], angle: f32) {
        let (sin, cos) = angle.sin_cos();
        for p in mesh.positions.as_chunks_mut::<3>().0 {
            let x = p[0];
            let z = p[2];
            p[0] = origin[0] + cos * x + sin * z;
            p[1] += origin[1];
            p[2] = origin[2] - sin * x + cos * z;
        }
        self.append(mesh.positions, mesh.colors, mesh.indices);
    }
}

fn append_smithy(
    stone: &mut HabitatMesh,
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    bed: &RoomTerrain,
    [x, z]: [f32; 2],
) {
    let region = match layout.biome {
        0 => Region::Highlands,
        1 => Region::Steppe,
        2 => Region::Forest,
        _ => Region::Meadow,
    };
    let height = bed.surface(x, z).map_or(0., |p| p.0);
    let seed = game_sim::grid::mix(ctx.seed, 14004, ctx.x, ctx.y);
    let angle = (-x).atan2(-z) + (game_sim::grid::unit(seed) - 0.5) * 0.35;
    let assets = foundry::foundry_assets(region, seed);
    stone.append_architecture(assets.foundation, [x, height, z], angle);
    let (sin, cos) = angle.sin_cos();
    let [cx, cy, cz] = foundry::CRUCIBLE;
    stone.append_architecture(
        assets.crucible,
        [
            x + cos * cx + sin * cz,
            height + cy,
            z - sin * cx + cos * cz,
        ],
        angle,
    );
}

#[wasm_bindgen]
pub struct HabitatRoom {
    soil: Vec<f32>,
    stone: HabitatMesh,
    plants: HabitatMesh,
    hearths: Vec<f32>,
    ctx: PitRoomContext,
    biome: u8,
    bed: RoomTerrain,
    paving: architecture::Footings,
    roots: architecture::Footings,
}

/// The static vertices already live on the GPU. A cut changes only the
/// supported runs of triangles and the small batch of loose fragments.
#[wasm_bindgen]
pub struct HabitatPatch {
    paving: Option<Vec<u32>>,
    roots: Option<Vec<u32>>,
    fragments: HabitatMesh,
}

#[wasm_bindgen]
impl HabitatPatch {
    pub fn paving(&mut self) -> Option<Vec<u32>> {
        self.paving.take()
    }
    pub fn roots(&mut self) -> Option<Vec<u32>> {
        self.roots.take()
    }
    pub fn fragments(&mut self) -> HabitatMesh {
        std::mem::take(&mut self.fragments)
    }
}

#[wasm_bindgen]
impl HabitatRoom {
    pub fn soil(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.soil)
    }
    pub fn stone(&mut self) -> HabitatMesh {
        std::mem::take(&mut self.stone)
    }
    pub fn plants(&mut self) -> HabitatMesh {
        std::mem::take(&mut self.plants)
    }
    pub fn hearths(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.hearths)
    }

    pub fn recut(&mut self, earth: &[u8]) -> HabitatPatch {
        let cuts = Excavation::unpack(earth).unwrap_or_default();
        let paving = self.paving.lost_ranges(&cuts);
        let roots = self.roots.lost_ranges(&cuts);
        let fragments = if cuts.is_empty() {
            HabitatMesh::default()
        } else {
            let pieces = architecture::fragments(
                &self.ctx,
                self.biome,
                &cuts.surface(&self.bed),
                &cuts,
                &self.paving,
            );
            HabitatMesh {
                positions: pieces.positions,
                colors: pieces.colors,
                indices: pieces.indices,
            }
        };
        HabitatPatch {
            paving,
            roots,
            fragments,
        }
    }
}

/// One room's static architecture, exact soil vertex colors and a bounded
/// leaf batch. Both renderers use the same recipes and authoritative bed.
#[wasm_bindgen(js_name = fallbackRoom)]
pub fn fallback_room(
    seed: u32,
    x: i32,
    y: i32,
    near: bool,
    planting: Option<String>,
) -> HabitatRoom {
    let ctx = PitRoomContext { seed, x, y };
    let layout = pit_room(&ctx);
    let bed = terrain(&ctx);
    let terrain = terrain_mesh::visible_terrain(&bed);
    let soil = habitat::ground_colors(&ctx, &layout, &terrain.positions);
    let sites = Sites::new(&ctx, &layout, &bed);
    let (mut built, paving) = architecture::build_with_footings(&ctx, &layout, &bed, &sites);
    // Babylon swaps the whole grid layer for the native dressing at once.
    // Keep the rock faces in the stone batch to avoid an extra draw call.
    architecture::line_trenches(&mut built, &ctx, &layout, &bed);
    for shard in std::mem::take(&mut built.shards) {
        let color = if shard.hue < 0.5 {
            [0.31, 0.89, 0.86]
        } else {
            [0.52, 0.30, 0.92]
        };
        for face in shard.faces() {
            built.face(&face, color);
        }
    }
    // Of what is built of pieces only the fire bowls: a house is too much for this page.
    let mut hearths = Vec::new();
    let recipes = settlement_recipes(&ctx, &layout, &bed);
    for (key, site) in (0..).zip(village::sites(&layout, &recipes, &bed)) {
        let bowl = |site: &Site| matches!(site.what, Building::Village(v) if v.is_fire());
        let ground = |x, y| Some(bed.surface(x, y)?.0);
        let Some(plan) = site.filter(bowl).and_then(|site| site.plan(key, ground)) else {
            continue;
        };
        for piece in (0..plan.seats.len() as u16).map(|seat| plan.whole(seat)) {
            let seat = piece.seat(&plan);
            let color = landmark::look(seat.material, seat.paint);
            for side in piece.sides(&plan) {
                let [a, b, c, d] = side.map(|[x, y, up]| [x, up, y]);
                built.face(&[a, b, d, c], color);
            }
        }
        let fires = plan.fires(&plan.seats).into_iter();
        hearths.extend(fires.flat_map(|([x, y, up], radius)| [x, up, y, radius]));
    }
    let mut stone = HabitatMesh {
        positions: built.positions,
        colors: built.colors,
        indices: built.indices,
    };
    if let Some(p) = sites.smithy {
        append_smithy(&mut stone, &ctx, &layout, &bed, p);
    }
    let mut roots =
        habitat::plants_with_garden(&ctx, &layout, &bed, planting.as_deref(), sites.garden);
    let footprints: Vec<_> = sites.cylinders().chain(sites.ledge()).collect();
    roots.retain(|root| {
        let [x, _, z] = root.position;
        footprints
            .iter()
            .all(|(p, radius, _)| (x - p[0]).hypot(z - p[1]) >= radius + 0.28)
    });
    if let Some(p) = sites.tree {
        roots.push(habitat::bearing_tree(&ctx, &bed, p));
    }
    let (grown, roots) =
        habitat::rooted_cover(&roots, if near { Detail::Mid } else { Detail::Far });
    HabitatRoom {
        ctx,
        biome: layout.biome,
        bed,
        paving,
        roots,
        soil,
        stone,
        plants: HabitatMesh {
            positions: grown.positions,
            colors: grown.colors,
            indices: grown.indices,
        },
        hearths,
    }
}

/// Guardians are authored with feet at y=0.
#[wasm_bindgen(js_name = fallbackGuardian)]
pub fn fallback_guardian(tier: u8) -> HabitatMesh {
    let skin = guardian::build(tier, 1).skin;
    let corners = skin.uv.as_chunks::<2>().0.iter();
    let open = skin.colors.as_chunks::<4>().0;
    HabitatMesh {
        colors: corners
            .zip(open)
            .flat_map(|(uv, [open, ..])| {
                guardian::paint(tier, uv[1].round() as usize % 8).map(|c| c * (0.3 + 0.7 * open))
            })
            .collect(),
        positions: skin.positions,
        indices: skin.indices,
    }
}

#[wasm_bindgen(js_name = fallbackSword)]
pub fn fallback_sword() -> HabitatMesh {
    let sword = actors::sword();
    HabitatMesh {
        positions: sword.positions,
        colors: sword.colors,
        indices: sword.indices,
    }
}

#[wasm_bindgen]
pub struct HabitatSurface {
    pigment: Vec<u8>,
    normal: Vec<u8>,
}
#[wasm_bindgen]
impl HabitatSurface {
    pub fn size(&self) -> usize {
        surface::SIDE
    }
    pub fn pigment(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.pigment)
    }
    pub fn normal(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.normal)
    }
}

#[wasm_bindgen(js_name = fallbackSurface)]
pub fn fallback_surface() -> HabitatSurface {
    let maps = surface::substrate(0x5eeda111);
    HabitatSurface {
        pigment: maps.pigment,
        normal: maps.normals,
    }
}

/// The seeded CPU ocean for fallback materials, retaining spectral phases
/// and advected foam history across frames.
#[wasm_bindgen]
pub struct FallbackOcean {
    ocean: spectral::Ocean,
    time: f32,
}

#[wasm_bindgen]
impl FallbackOcean {
    #[wasm_bindgen(constructor)]
    pub fn new(seed: u32) -> Self {
        Self {
            ocean: spectral::Ocean::new(seed),
            time: 0.,
        }
    }

    pub fn size(&self) -> u32 {
        spectral::PADDED_SIZE as u32
    }
    pub fn periods(&self) -> Vec<f32> {
        spectral::LENGTHS.to_vec()
    }
    pub fn gains(&self) -> Vec<f32> {
        spectral::RGBA8_GAINS.to_vec()
    }

    /// Advance from elapsed real seconds and current weather, writing a
    /// vertical atlas of four padded RGBA8 tiles. A zero step provides the
    /// initial surface without advancing time or foam.
    pub fn advance(
        &mut self,
        dt: f32,
        wind: f32,
        rain: f32,
        destination: &mut [u8],
    ) -> Result<(), String> {
        if !dt.is_finite() || dt < 0. || !wind.is_finite() || !rain.is_finite() {
            return Err(
                "Ocean frame inputs must be finite, with nonnegative elapsed seconds".into(),
            );
        }
        let frame: &mut [u8; spectral::RGBA8_BYTES] = destination
            .try_into()
            .map_err(|_| format!("Ocean frame requires {} bytes", spectral::RGBA8_BYTES))?;
        let state = spectral::SeaState::weather(wind, rain.clamp(0., 1.), 0.);
        self.time =
            (self.time + (dt * state.rate).rem_euclid(spectral::LOOP)).rem_euclid(spectral::LOOP);
        self.ocean.update(self.time, dt, state);
        self.ocean.pack_rgba8(frame);
        Ok(())
    }
}
