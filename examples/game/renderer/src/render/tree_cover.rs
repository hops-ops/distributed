//! One renewable tree draw per streamed room. The masonry and tree trunks
//! retain their established footprints while crown sprays lose and regain
//! their true triangles, including their shadows and rain interception.
use super::*;
use crate::{
    architecture::tree_cover::{crown_charts, simplify_crowns, TreeCoverModel},
    bough::{Boughs, FALLS},
    habitat::{focus::spatial_faces, CoverScars},
};
use distributed_game_world::{
    architecture::{
        trees::{self, spray_uv, Plant},
        Mesh as Architecture,
    },
    botany::{self, Root},
};

/// The trunk and the crown of a `bearing_tree` among the other `trees`.
pub(super) fn orchard(trees: &mut Architecture, root: &Root) {
    trees::tree(trees, Plant::Fig, root.position, 0.49, root.seed);
}

/// The fruit on that tree.
pub(super) fn figs(root: &Root, detail: botany::Detail) -> botany::Mesh {
    let mut tree = Architecture::default();
    orchard(&mut tree, root);
    botany::figs(root, &trees::twigs(&tree), detail)
}

pub(super) struct TreeCover {
    pub surface: clip::Surface,
    model: TreeCoverModel,
    compact: bool,
    revision: Vec<u8>,
    season: Season,
    gust_phase: f32,
    pub boughs: Boughs,
    /// The highest root of the room: the wind bends nothing below it.
    ground: f32,
}

// wood/bough.wgsl limits the bend to .76 × 1.13 × .8 m, with another
// .153 × .76 × .3 m of horizontal flutter. Vertically even six coincident
// snow releases add at most 6 × (.09 + .15) m to the .153 m flutter.
pub(super) const SWAY: Vector3 = Vector3::new(0.75, 1.6, 0.75);

// Tree shaders read the species from the UV chart. Share the same
// vertex layout in the color and shadow passes, carrying just the
// pigment in the unused tangent. See wood/tree.wgsl.
fn pigment(geometry: &mut BufferGeometry, colors: &[f32]) -> Result<(), String> {
    let weights = std::iter::repeat_n(1., colors.len() / 3);
    set_packed_colors(geometry, true, colors, weights)
}

fn geometry(mesh: Architecture) -> Result<Arc<BufferGeometry>, String> {
    let (uv, charts) = (spray_uv(&mesh), crown_charts(&mesh));
    let sites = mesh.placements.iter().map(|t| (t.vertices.end, t.center));
    let mut geom = mesh_from(mesh.positions, uv, spatial_faces(mesh.indices, sites))?;
    // Each shadow map tests this sphere before the wind bends the trees.
    if let Some(sphere) = &mut geom.bounding_sphere {
        sphere.radius += SWAY.length();
    }
    for (name, chart) in ["uv1", "uv2"].into_iter().zip(charts) {
        let chart = BufferAttribute::new(chart, 2, false).map_err(|e| e.to_string())?;
        geom.set_attribute(name, Attribute::F32(chart));
    }
    pigment(&mut geom, &mesh.colors)?;
    Ok(Arc::new(geom))
}

fn staged_geometry(
    base: &BufferGeometry,
    mesh: Architecture,
) -> Result<Arc<BufferGeometry>, String> {
    // A scar only removes complete sprays and changes pigment. Reuse the
    // precomputed normals, texture charts and bounds of the live canopy.
    let mut geom = base.clone();
    let sites = mesh.placements.iter().map(|t| (t.vertices.end, t.center));
    geom.set_index(Some(spatial_faces(mesh.indices, sites)));
    geom.draw_range = Default::default();
    pigment(&mut geom, &mesh.colors)?;
    Ok(Arc::new(geom))
}

/// What is drawn of the trees. In winter the rain falls through a crown, but its
/// twigs are there still: the shader cuts them out of the same sprays.
fn crowns(
    model: &TreeCoverModel,
    revision: &[u8],
    season: Season,
    compact: bool,
    ctx: &PitRoomContext,
    rain: &mut rain::Rain,
) -> Architecture {
    let mut mesh = model.mesh(revision, season);
    rain.tree_roofs(ctx, &mesh);
    if season == Season::Winter {
        mesh = model.mesh(revision, Season::Summer);
    }
    if compact {
        simplify_crowns(&mut mesh);
    }
    mesh
}

impl TreeCover {
    pub fn new(
        gpu: &mut GpuApp,
        group: Object3D,
        ctx: &PitRoomContext,
        source: Architecture,
        (scars, season): (&CoverScars, Season),
        wood: &wood::Wood,
        rain: &mut rain::Rain,
    ) -> Result<Option<Self>, String> {
        let model = TreeCoverModel::new(source);
        if model.empty() {
            return Ok(None);
        }
        let revision = model.revision(scars);
        let damaged = revision.iter().any(|&grade| grade != 0) || season != Season::Summer;
        let mut healthy = model.mesh(&vec![0; revision.len()], Season::Summer);
        if !damaged {
            rain.tree_roofs(ctx, &healthy);
        }
        let ground = healthy
            .placements
            .iter()
            .fold(f32::MIN, |high, tree| high.max(tree.elevation));
        // Keep the original sprays in the model for rain and seasonal damage.
        // Only the submitted colour and shadow geometry uses fewer triangles.
        if wood.compact {
            simplify_crowns(&mut healthy);
        }
        let base = geometry(healthy)?;
        let draw_geometry = if damaged {
            staged_geometry(
                &base,
                crowns(&model, &revision, season, wood.compact, ctx, rain),
            )?
        } else {
            base
        };
        let node = gpu
            .spawn_with_material(
                group,
                Arc::clone(&draw_geometry),
                Arc::clone(&wood.tree),
                Default::default(),
            )
            .map_err(|e| e.to_string())?;
        let draw = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
        draw.visible = draw_geometry.draw_count() != 0;
        draw.cast_shadow = true;
        draw.receive_shadow = true;
        Ok(Some(Self {
            surface: clip::Surface::canopy(node, &draw_geometry),
            model,
            compact: wood.compact,
            revision,
            season,
            boughs: Boughs::default(),
            ground,
            // Advance the same wind phase over a signed lattice. The high
            // part of a distant room's position must never enter the shader.
            gust_phase: ((f64::from(ctx.x) * 0.31 - f64::from(ctx.y) * 0.19) * f64::from(ROOM_SIZE))
                .rem_euclid(std::f64::consts::TAU) as f32,
        }))
    }

    pub fn excavate(&mut self, cuts: &game_sim::mobpit::earth::Excavation) {
        self.model.excavate(cuts);
    }

    pub fn needs_update(&self, scars: &CoverScars, season: Season) -> bool {
        self.season != season || !self.model.matches_revision(scars, &self.revision)
    }

    /// Now and then a bough lets go of its snow: one of each tree in ten minutes or so while
    /// the air is still, and more often in a wind. `snow` says how much lies at a place.
    pub fn shed(
        &mut self,
        dt: f32,
        ctx: &PitRoomContext,
        wind: f32,
        snow: impl FnOnce([f32; 2]) -> f32,
    ) {
        let eager = self.model.conifers() as f32 * (0.09 + 0.06 * wind);
        let seed = game_sim::grid::mix(ctx.seed, 5527, ctx.x, ctx.y);
        self.boughs.advance(dt, eager.min(6.), seed, |key| {
            let bough = self.model.bough(&self.revision, key)?;
            let [_, [x, _, y]] = bough.0;
            (snow([x, y]) > 0.45).then_some(bough)
        });
    }

    /// The shadow and colour passes share the same per-room uniforms.
    /// No change of material or geometry is required on a windy frame.
    pub fn bend(&self, gpu: &mut GpuApp, wind: [f32; 2], time: f32) -> Result<(), String> {
        let draw = gpu
            .scene_mut()
            .get_mut(self.surface.node)
            .map_err(|e| e.to_string())?;
        if let NodeKind::Mesh(mesh) = &mut draw.kind {
            let uniforms = &mut Arc::make_mut(&mut mesh.materials[0])
                .properties_mut()
                .vertex_uniforms;
            uniforms[0][0] = f32::from(self.season == Season::Winter);
            uniforms[1] = [time + self.gust_phase, wind[0], -wind[1], self.ground];
            uniforms[2..2 + 2 * FALLS].copy_from_slice(&self.boughs.rows());
        }
        Ok(())
    }

    pub fn update(
        &mut self,
        gpu: &mut GpuApp,
        ctx: &PitRoomContext,
        scars: &CoverScars,
        season: Season,
        rain: &mut rain::Rain,
    ) -> Result<(), String> {
        let revision = self.model.revision(scars);
        let canopy = crowns(&self.model, &revision, season, self.compact, ctx, rain);
        let draw = gpu
            .scene_mut()
            .get_mut(self.surface.node)
            .map_err(|e| e.to_string())?;
        if let NodeKind::Mesh(mesh) = &mut draw.kind {
            let geometry = staged_geometry(&mesh.geometry, canopy)?;
            // Landscape changes run after clipping. Re-check the replacement
            // next frame rather than applying stale offsets to the new faces.
            draw.draw_range = None;
            draw.cast_shadow = true;
            draw.visible = geometry.draw_count() != 0;
            self.surface = clip::Surface::canopy(self.surface.node, &geometry);
            mesh.geometry = geometry;
            self.revision = revision;
            self.season = season;
        }
        Ok(())
    }
}
