//! A bounded school draw per deep-water site, with actual benthic flora
//! rooted in the surveyed terrain. Fish deformation and schooling run in
//! one GPU batch per school; no individual actor or per-fish CPU update.
use super::*;
use distributed_game_world::ecology::WaterField;
mod model;
use model::School;

pub(super) struct ReefRenderer {
    fish: Arc<Material>,
}

impl ReefRenderer {
    pub async fn new(gpu: &GpuApp, climate: &GpuBuffer) -> Result<Self, String> {
        let source = format!(
            "{}\n{}",
            include_str!("climate.wgsl"),
            include_str!("reef/fish.wgsl")
        );
        let shader = ShaderProgram::new(gpu.renderer(), &source, &[climate])
            .await
            .map_err(|e| e.to_string())?;
        let mut mat = MeshBasicMaterial::default();
        mat.properties.vertex_program = Some(Arc::new(shader));
        mat.properties.vertex_colors = true;
        mat.properties.side = Side::Double;
        mat.properties.fog = true;
        Ok(Self {
            fish: Arc::new(Material::Basic(mat)),
        })
    }

    pub fn room(
        &self,
        gpu: &mut GpuApp,
        root: Object3D,
        ctx: &PitRoomContext,
        layout: &PitRoomLayout,
        terrain: &RoomTerrain,
        vegetation: &Vegetation,
    ) -> Result<RoomReef, String> {
        let schools = model::schools(ctx, layout, terrain);
        let far = model::garden(ctx, layout, terrain, &schools, model::REEF_FAR_TRIANGLES);
        let near = model::garden(ctx, layout, terrain, &schools, model::REEF_TRIANGLES);
        let cover = if !near.indices.is_empty() {
            let near = cover_geometry(near)?;
            let far = if far.indices.is_empty() {
                Arc::clone(&near)
            } else {
                cover_geometry(far)?
            };
            let id = gpu
                .spawn_with_material(
                    root,
                    Arc::clone(&far),
                    Arc::clone(&vegetation.material),
                    Default::default(),
                )
                .map_err(|e| e.to_string())?;
            let node = gpu.scene_mut().get_mut(id).map_err(|e| e.to_string())?;
            node.name = "Rooted coral, algae and kelp garden".into();
            node.receive_shadow = true;
            Some(ReefCover {
                id,
                near,
                far,
                detailed: false,
            })
        } else {
            None
        };
        let mut out = Vec::new();
        for school in schools {
            let model = model::fish_mesh(school);
            let mut geometry = mesh_from(model.positions, model.uv, model.indices)?;
            set_colors(&mut geometry, model.colors)?;
            let mut material = Arc::clone(&self.fish);
            let phase = game_sim::grid::unit(school.seed) * std::f32::consts::TAU;
            let params = &mut Arc::make_mut(&mut material)
                .properties_mut()
                .vertex_uniforms;
            params[0] = [0., school.radius, phase, school.count as f32];
            params[1] = [school.fish.code(), 0., 0., 0.];
            let id = gpu
                .spawn_with_material(root, Arc::new(geometry), material, Default::default())
                .map_err(|e| e.to_string())?;
            let node = gpu.scene_mut().get_mut(id).map_err(|e| e.to_string())?;
            node.name = "Schooling reef fish".into();
            node.position = Vector3::new(
                f64::from(school.center[0]),
                f64::from(-0.48 - school.below),
                f64::from(school.center[1]),
            );
            node.frustum_culled = false;
            out.push((school, id));
        }
        Ok(RoomReef {
            schools: out,
            cover,
        })
    }
}

fn cover_geometry(reef: habitat::Cover) -> Result<Arc<BufferGeometry>, String> {
    let normals = reef.normals();
    let mut geometry = attribute_mesh(reef.positions, reef.wind, reef.indices)?;
    geometry.set_attribute(
        "normal",
        Attribute::F32(BufferAttribute::new(normals, 3, false).map_err(|e| e.to_string())?),
    );
    set_layer_colors(
        &mut geometry,
        &reef.colors,
        reef.maps.into_iter().map(|m| m as u8),
    )?;
    geometry.set_attribute(
        "uv1",
        Attribute::F32(BufferAttribute::new(reef.texcoords, 2, false).map_err(|e| e.to_string())?),
    );
    Ok(Arc::new(geometry))
}

struct ReefCover {
    id: Object3D,
    near: Arc<BufferGeometry>,
    far: Arc<BufferGeometry>,
    detailed: bool,
}

pub(super) struct RoomReef {
    schools: Vec<(School, Object3D)>,
    cover: Option<ReefCover>,
}
impl RoomReef {
    pub fn advance(
        &mut self,
        gpu: &mut GpuApp,
        seconds: f64,
        field: WaterField,
        distance: f32,
    ) -> Result<(), String> {
        if !seconds.is_finite() {
            return Ok(());
        }
        let clock = seconds.rem_euclid(4096.) as f32;
        if let Some(cover) = &mut self.cover {
            let detailed = distance < 11. || (cover.detailed && distance < 15.);
            if detailed != cover.detailed {
                let node = gpu
                    .scene_mut()
                    .get_mut(cover.id)
                    .map_err(|e| e.to_string())?;
                if let NodeKind::Mesh(mesh) = &mut node.kind {
                    mesh.geometry = Arc::clone(if detailed { &cover.near } else { &cover.far });
                }
                cover.detailed = detailed;
            }
        }
        for &(school, id) in &self.schools {
            let node = gpu.scene_mut().get_mut(id).map_err(|e| e.to_string())?;
            node.position.y =
                f64::from(field.at(school.center.map(|v| v / ROOM_SIZE + 0.5)) - school.below);
            if let NodeKind::Mesh(mesh) = &mut node.kind {
                Arc::make_mut(&mut mesh.materials[0])
                    .properties_mut()
                    .vertex_uniforms[0][0] = clock;
            }
        }
        Ok(())
    }
}
