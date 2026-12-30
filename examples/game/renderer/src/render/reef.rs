//! A bounded school draw per deep-water site, with actual benthic flora
//! rooted in the surveyed terrain. Fish deformation and schooling run in
//! one GPU batch per school; no individual actor or per-fish CPU update.
use super::*;
use distributed_game_world::ecology::WaterField;
mod model;
use model::School;

pub(super) struct ReefRenderer {
    pub(super) fish: Arc<Material>,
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
        let plan = model::GardenPlan::new(ctx, layout, terrain, &schools);
        let cover = if let Some((far, near)) = reef_lods(&plan, layout, terrain)? {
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
                surface: clip::Surface::plants(id, &far),
                plan,
                near,
                build: None,
                far,
                detailed: false,
            })
        } else {
            None
        };
        let mut out = Vec::new();
        for school in schools {
            let model = model::fish_mesh(school);
            let mut geometry = attribute_mesh(model.positions, model.uv, model.indices)?;
            let normals = BufferAttribute::new(model.normals, 3, false);
            let normals = Attribute::F32(normals.map_err(|e| e.to_string())?);
            geometry.set_attribute("normal", normals);
            set_colors(&mut geometry, model.chart)?;
            // fish.wgsl clamps the formation even after fleeing a swimmer
            // or boat. Enclose its full orbit, not just the resting mesh at
            // the origin. Pitch, roll and heading preserve body length.
            let motion = school.motion();
            let travel = (school.radius - motion[1] * 0.97 - 0.025).max(0.42);
            if let Some(sphere) = &mut geometry.bounding_sphere {
                let body = sphere.center.length() + sphere.radius;
                // Up to .165 m vertical motion, .263 lengths of tail beat
                // and a fin stroke of at most .56 times its radius.
                sphere.center = Vector3::ZERO;
                sphere.radius =
                    f64::from(travel.hypot(0.17) + 0.27 * motion[1]) + 1.57 * body + 0.01;
            }
            let mut material = Arc::clone(&self.fish);
            let phase = game_sim::grid::unit(school.seed) * std::f32::consts::TAU;
            let params = &mut Arc::make_mut(&mut material)
                .properties_mut()
                .vertex_uniforms;
            params[0] = [0., school.radius, phase, school.count as f32];
            params[1] = motion;
            params[4] = [school.below, school.fish.spread(), 0., 0.];
            let id = gpu
                .spawn_with_material(root, Arc::new(geometry), material, Default::default())
                .map_err(|e| e.to_string())?;
            let node = gpu.scene_mut().get_mut(id).map_err(|e| e.to_string())?;
            node.name = "Schooling reef fish".into();
            node.position = Vector3::new(
                f64::from(school.center[0]),
                f64::from(game_sim::mobpit::drainage::BASIN.level() - school.below),
                f64::from(school.center[1]),
            );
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

type ReefLods = (Arc<BufferGeometry>, Option<Arc<BufferGeometry>>);
fn reef_lods(
    plan: &model::GardenPlan,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
) -> Result<Option<ReefLods>, String> {
    if plan.empty() {
        return Ok(None);
    }
    let far = plan.build(layout, terrain, model::REEF_FAR_TRIANGLES);
    if !far.indices.is_empty() {
        return Ok(Some((cover_geometry(far)?, None)));
    }
    // A small colony may have no low-detail specimen under its budget.
    let near = plan.build(layout, terrain, model::REEF_TRIANGLES);
    if near.indices.is_empty() {
        return Ok(None);
    }
    let near = cover_geometry(near)?;
    Ok(Some((Arc::clone(&near), Some(near))))
}

struct ReefCover {
    surface: clip::Surface,
    plan: model::GardenPlan,
    near: Option<Arc<BufferGeometry>>,
    build: Option<model::GardenBuild>,
    far: Arc<BufferGeometry>,
    detailed: bool,
}

impl ReefCover {
    fn advance(
        &mut self,
        gpu: &mut GpuApp,
        ground: (&PitRoomLayout, &RoomTerrain),
        distance: f32,
        budget: &mut StreamBudget,
    ) -> Result<(), String> {
        let detailed = distance < 11. || (self.detailed && distance < 15.);
        if self.near.is_none() && budget.admit_reef_detail(distance, detailed) {
            let (layout, terrain) = ground;
            let build = self
                .build
                .get_or_insert_with(|| model::GardenBuild::new(model::REEF_TRIANGLES));
            let cold_close = budget.cold && detailed;
            if cold_close {
                // The initial close reef must already be fully detailed
                // when the first frame is presented.
                build.advance(&self.plan, layout, terrain, usize::MAX);
            }
            if build.complete(&self.plan) {
                // Final normals/geometry conversion has its own budgeted
                // frame, separate from the last group of specimens.
                let mesh = self.build.take().expect("completed reef").mesh;
                self.near = Some(if mesh.indices.is_empty() {
                    Arc::clone(&self.far)
                } else {
                    cover_geometry(mesh)?
                });
            } else {
                build.advance(&self.plan, layout, terrain, self.plan.chunk());
            }
        }
        let ready = detailed && self.near.is_some();
        if ready != self.detailed {
            let node = gpu
                .scene_mut()
                .get_mut(self.surface.node)
                .map_err(|e| e.to_string())?;
            if let NodeKind::Mesh(mesh) = &mut node.kind {
                mesh.geometry = Arc::clone(if ready {
                    self.near.as_ref().expect("ready reef")
                } else {
                    &self.far
                });
                self.surface = clip::Surface::plants(self.surface.node, &mesh.geometry);
            }
            self.detailed = ready;
        }
        if distance > 32. {
            self.build = None;
            // Returning from a quick orbit keeps the dense mesh; a remote
            // reef keeps only its far geometry and small immutable survey.
            if self
                .near
                .as_ref()
                .is_some_and(|near| !Arc::ptr_eq(near, &self.far))
            {
                self.near = None;
            }
        }
        Ok(())
    }
}

/// Real render-space interaction sites, converted into the signed room's
/// surveyed local coordinates. A material receives at most two influences.
pub(super) struct Presence<'a> {
    pub room_origin: Vector3,
    pub swimmer: Option<Vector3>,
    pub vessels: &'a [surf::VesselFrame],
}

impl Presence<'_> {
    fn local(&self, position: Vector3, school: School, elevation: f32, rise: f32) -> [f32; 3] {
        let p = position - self.room_origin;
        [
            p.x as f32 - school.center[0],
            p.y as f32 - elevation + rise,
            -p.z as f32 - school.center[1],
        ]
    }
    fn contacts(&self, school: School, elevation: f32) -> [[f32; 4]; 2] {
        let swimmer = self
            .swimmer
            .map(|point| self.local(point, school, elevation, 0.65));
        let vessel = self
            .vessels
            .iter()
            .map(|v| self.local(v.position, school, elevation, -0.12))
            .filter(|p| p[0].hypot(p[2]) <= school.radius + 3.)
            .min_by(|a, b| a[0].hypot(a[2]).total_cmp(&b[0].hypot(b[2])));
        let influence = |contact: Option<[f32; 3]>, reach: f32| {
            contact
                .filter(|p| p[0].hypot(p[2]) <= school.radius + reach)
                .map_or([0.; 4], |p| [p[0], p[1], p[2], reach])
        };
        [influence(swimmer, 1.45), influence(vessel, 2.10)]
    }
}

pub(super) struct RoomReef {
    schools: Vec<(School, Object3D)>,
    cover: Option<ReefCover>,
}
impl RoomReef {
    pub fn surface(&self) -> Option<&clip::Surface> {
        Some(&self.cover.as_ref().filter(|c| !c.plan.empty())?.surface)
    }

    pub fn excavate(
        &mut self,
        gpu: &mut GpuApp,
        layout: &PitRoomLayout,
        bed: &RoomTerrain,
        cuts: &game_sim::mobpit::earth::Excavation,
    ) -> Result<(), String> {
        let Some(cover) = &mut self.cover else {
            return Ok(());
        };
        if !cover.plan.excavate(cuts) {
            return Ok(());
        }
        cover.build = None;
        cover.detailed = false;
        let node = gpu
            .scene_mut()
            .get_mut(cover.surface.node)
            .map_err(|e| e.to_string())?;
        let lods = reef_lods(&cover.plan, layout, bed)?;
        node.visible = lods.is_some();
        if let Some((far, near)) = lods {
            if let NodeKind::Mesh(mesh) = &mut node.kind {
                mesh.geometry = Arc::clone(&far);
            }
            cover.surface = clip::Surface::plants(cover.surface.node, &far);
            cover.far = far;
            cover.near = near;
        }
        Ok(())
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "room survey, live water and actual actor/hull contacts"
    )]
    pub fn advance(
        &mut self,
        gpu: &mut GpuApp,
        seconds: f64,
        field: WaterField,
        distance: f32,
        ground: (&PitRoomLayout, &RoomTerrain),
        presence: Presence<'_>,
        budget: &mut StreamBudget,
    ) -> Result<(), String> {
        if !seconds.is_finite() {
            return Ok(());
        }
        let clock = seconds.rem_euclid(4096.) as f32;
        if let Some(cover) = self.cover.as_mut().filter(|c| !c.plan.empty()) {
            cover.advance(gpu, ground, distance, budget)?;
        }
        for &(school, id) in &self.schools {
            let node = gpu.scene_mut().get_mut(id).map_err(|e| e.to_string())?;
            let elevation = field.at(school.center.map(|v| v / ROOM_SIZE + 0.5)) - school.below;
            node.position.y = f64::from(elevation);
            if let NodeKind::Mesh(mesh) = &mut node.kind {
                let uniforms = &mut Arc::make_mut(&mut mesh.materials[0])
                    .properties_mut()
                    .vertex_uniforms;
                uniforms[0][0] = clock;
                [uniforms[2], uniforms[3]] = presence.contacts(school, elevation);
            }
        }
        Ok(())
    }
}
