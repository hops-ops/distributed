//! Recut the bed, shoreline, and the surfaces seated on them. Room
//! identity, actors, broken walls, and the weather stay intact.
use super::*;
use game_sim::mobpit::earth::{observe, DryCuts, Excavation};

#[wasm_bindgen]
impl PitRenderer {
    /// False while the streamed room is still waiting for its first mesh.
    #[wasm_bindgen(js_name = observeEarth)]
    pub fn observe_earth(&self, seed: u32, x: i32, y: i32, cuts: &[u8]) -> Result<bool, String> {
        let inner = &mut *self.inner.borrow_mut();
        let Some(room) = inner
            .rooms
            .get_mut(&(x, y))
            .filter(|r| r.context.seed == seed)
        else {
            return Ok(false);
        };
        let next = Excavation::unpack(cuts).ok_or("Invalid soil runs")?;
        if next != room.cuts {
            room.recut(
                &mut inner.gpu,
                inner.environment.as_mut(),
                inner.grid.as_ref(),
                next,
            )?;
        }
        observe(room.context, room.cuts.clone());
        Ok(true)
    }

    /// Transient effects are sent separately from the persistent edit so
    /// crossing a room boundary never replays an explosion.
    #[wasm_bindgen(js_name = blast)]
    pub fn blast(&self, rx: i32, ry: i32, x: f32, y: f32, z: f32) -> Result<(), String> {
        let inner = &mut *self.inner.borrow_mut();
        let Some(room) = inner.rooms.get(&(rx, ry)) else {
            return Ok(());
        };
        let Some(env) = inner.environment.as_mut() else {
            return Ok(());
        };
        if inner.clock.reduced {
            return Ok(());
        }
        let mut blows = vec![ruin::Blow {
            at: [x, y, z + 0.1],
            size: 1.8,
            normal: [0., 0., 1.],
            flies: ruin::Flies::Earth,
            after: 0.,
        }];
        for i in 0..5 {
            let (s, c) = (i as f32 * std::f32::consts::TAU / 5.).sin_cos();
            blows.push(ruin::Blow {
                at: [x + c * 0.83, y + s * 0.83, z],
                size: 0.94,
                normal: [c * 0.8, s * 0.8, 0.6],
                flies: ruin::Flies::Earth,
                after: 0.045 + i as f32 * 0.009,
            });
        }
        env.dust
            .raise(&mut inner.gpu, room.root, &blows, env.time, |a, b| {
                sample_height(&room.terrain, a, b)
            })
    }
}

impl RoomChunk {
    pub(super) fn stage(&self, p: [f32; 2]) -> f32 {
        self.dry
            .level(p, self.living.field.at(game_sim::mobpit::living::uv(p)))
    }

    fn recut(
        &mut self,
        gpu: &mut GpuApp,
        env: Option<&mut Environment>,
        grid: Option<&water::Grid>,
        cuts: Excavation,
    ) -> Result<(), String> {
        let Some(node) = self.floor else {
            return Ok(());
        };
        let base = self.original.get_or_insert_with(|| self.terrain.clone());
        self.dry = DryCuts::survey(&cuts, &base.heights);
        self.terrain = cuts.surface(base);
        self.cuts = cuts;
        let habitat = self
            .coast
            .as_ref()
            .map(|c| (&self.context, &self.layout, c));
        let mut floor = mesh_from_terrain(&self.terrain, habitat, &self.cuts, &self.dry)?;
        if let Some(env) = env {
            water::set_ground_phase(&mut floor, &self.context)?;
            let bed = self.dry.water_bed(&self.terrain);
            env.water.recut(&self.context, &bed);
            if self.surface.is_some() {
                self.surface = Some(crate::hydrology::build_with_shore(&self.context, &bed));
            }
            if let Some(plan) = &mut self.settlement {
                plan.cuts.clone_from(&self.cuts);
            }
            // The regular streaming budget replaces paving, loose stones
            // and undergrowth without touching the separate ruin root.
            self.refresh = self.landscape.is_some();
            self.placement_authored = None;
            self.pending_cover = None;
            self.grass = Default::default();
        } else if let Some(grid) = grid {
            if let Some(old) = self.basin.take() {
                gpu.dispose(old).map_err(|e| e.to_string())?;
            }
            let sheet =
                crate::hydrology::build_surface(&self.context, &self.dry.water_bed(&self.terrain));
            if !sheet.indices.is_empty() {
                let geometry = Arc::new(water::WaterRenderer::grid_geometry(sheet)?);
                let handle = gpu
                    .spawn_with_material(
                        self.root,
                        geometry,
                        Arc::clone(&grid.surface),
                        Default::default(),
                    )
                    .map_err(|e| e.to_string())?;
                let node = gpu.scene_mut().get_mut(handle).map_err(|e| e.to_string())?;
                node.render_order = -2;
                node.name = "Basin".into();
                self.basin = Some(handle);
            }
        }
        let node = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
        if let NodeKind::Mesh(mesh) = &mut node.kind {
            mesh.geometry = Arc::new(floor);
        }
        Ok(())
    }
}
