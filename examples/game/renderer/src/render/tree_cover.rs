//! One renewable tree draw per streamed room. The masonry and tree trunks
//! retain their established footprints while crown sprays lose and regain
//! their true triangles, including their shadows and rain interception.
use super::*;
use crate::{
    architecture::{
        self,
        tree_cover::{crown_chart, TreeCoverModel},
    },
    habitat::CoverScars,
};
use distributed_game_world::architecture::{old_growth::spray_uv, Mesh as Architecture};

pub(super) struct TreeCover {
    pub surface: clip::Surface,
    model: TreeCoverModel,
    base: Arc<BufferGeometry>,
    revision: Vec<u8>,
    season: Season,
    gust_phase: f32,
}

fn geometry(mesh: Architecture, old: bool) -> Result<Arc<BufferGeometry>, String> {
    let mut uv = architecture::facade_uv(&mesh);
    let tags = architecture::finish_codes(&mesh, 0, &[]);
    let mut centers = vec![0.; mesh.positions.len() / 3 * 2];
    let chart = crown_chart(&mesh, &mut uv);
    if old {
        uv = spray_uv(&mesh);
    }
    for tree in &mesh.placements {
        for i in tree.vertices.clone() {
            centers[i * 2..i * 2 + 2].copy_from_slice(&tree.center);
        }
    }
    let mut geom = mesh_from(mesh.positions, uv, mesh.indices)?;
    geom.set_attribute(
        "uv1",
        Attribute::F32(BufferAttribute::new(chart, 2, false).map_err(|e| e.to_string())?),
    );
    geom.set_attribute(
        "uv2",
        Attribute::F32(BufferAttribute::new(centers, 2, false).map_err(|e| e.to_string())?),
    );
    set_layer_colors(&mut geom, &mesh.colors, tags)?;
    Ok(Arc::new(geom))
}

fn staged_geometry(
    base: &BufferGeometry,
    mesh: Architecture,
) -> Result<Arc<BufferGeometry>, String> {
    let tags = architecture::finish_codes(&mesh, 0, &[]);
    // A scar only removes complete sprays and changes pigment. Reuse the
    // precomputed normals, texture charts and bounds of the live canopy.
    let mut geom = base.clone();
    geom.set_index(Some(mesh.indices));
    set_layer_colors(&mut geom, &mesh.colors, tags)?;
    Ok(Arc::new(geom))
}

impl TreeCover {
    pub fn new(
        gpu: &mut GpuApp,
        group: Object3D,
        ctx: &PitRoomContext,
        source: Architecture,
        (scars, season): (&CoverScars, Season),
        [ordinary, ancient]: [Arc<Material>; 2],
        rain: &mut rain::Rain,
    ) -> Result<Option<Self>, String> {
        let model = TreeCoverModel::new(source);
        if model.empty() {
            return Ok(None);
        }
        let revision = model.revision(scars);
        let damaged = revision.iter().any(|&grade| grade != 0) || season != Season::Summer;
        let healthy = model.mesh(&vec![0; revision.len()], Season::Summer);
        if !damaged {
            rain.tree_roofs(ctx, &healthy);
        }
        let old = game_sim::mobpit::wonders::wood(ctx.seed, (ctx.x, ctx.y));
        let material = if old { ancient } else { ordinary };
        let base = geometry(healthy, old)?;
        let draw_geometry = if damaged {
            let mesh = model.mesh(&revision, season);
            rain.tree_roofs(ctx, &mesh);
            staged_geometry(&base, mesh)?
        } else {
            Arc::clone(&base)
        };
        let node = gpu
            .spawn_with_material(
                group,
                Arc::clone(&draw_geometry),
                material,
                Default::default(),
            )
            .map_err(|e| e.to_string())?;
        let draw = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
        draw.cast_shadow = true;
        draw.receive_shadow = true;
        Ok(Some(Self {
            surface: clip::Surface::canopy(node, &draw_geometry),
            model,
            base,
            revision,
            season,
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

    /// The shadow and colour passes share the same per-room uniforms.
    /// No change of material or geometry is required on a windy frame.
    pub fn bend(&self, gpu: &mut GpuApp, wind: [f32; 2], time: f32) -> Result<(), String> {
        let draw = gpu
            .scene_mut()
            .get_mut(self.surface.node)
            .map_err(|e| e.to_string())?;
        if let NodeKind::Mesh(mesh) = &mut draw.kind {
            Arc::make_mut(&mut mesh.materials[0])
                .properties_mut()
                .vertex_uniforms[1] = [time + self.gust_phase, wind[0], -wind[1], 1.];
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
        let mesh = self.model.mesh(&revision, season);
        rain.tree_roofs(ctx, &mesh);
        let geometry = if revision.iter().any(|&grade| grade != 0) || season != Season::Summer {
            staged_geometry(&self.base, mesh)?
        } else {
            Arc::clone(&self.base)
        };
        let draw = gpu
            .scene_mut()
            .get_mut(self.surface.node)
            .map_err(|e| e.to_string())?;
        if let NodeKind::Mesh(mesh) = &mut draw.kind {
            self.surface = clip::Surface::canopy(self.surface.node, &geometry);
            mesh.geometry = geometry;
            self.revision = revision;
            self.season = season;
        }
        Ok(())
    }
}
