//! Recut the bed, shoreline, and the surfaces seated on them. Room
//! identity, actors, broken walls, and the weather stay intact.
use super::*;
use game_sim::mobpit::earth::{DryCuts, Excavation, Pools};

#[wasm_bindgen]
impl PitRenderer {
    /// False while the streamed room is still waiting for its first mesh.
    #[wasm_bindgen(js_name = observeEarth)]
    pub fn observe_earth(
        &self,
        seed: u32,
        x: i32,
        y: i32,
        cuts: &[u8],
        pools: &[u8],
    ) -> Result<bool, String> {
        let inner = &mut *self.inner.borrow_mut();
        let Some(room) = inner
            .rooms
            .get_mut(&(x, y))
            .filter(|r| r.context.seed == seed)
        else {
            return Ok(false);
        };
        let next = Excavation::unpack(cuts).ok_or("Invalid soil runs")?;
        let pools = Pools::unpack(pools).ok_or("Invalid pool levels")?;
        if next.same_floor(&room.cuts) {
            if *room.dry.pools() != pools {
                room.observe_pools(
                    &mut inner.gpu,
                    inner.environment.as_mut(),
                    inner.grid.as_ref(),
                    pools,
                )?;
            }
            room.cuts.ruts = next.ruts;
        } else {
            inner.graphics.room_changed(x, y);
            if inner.gpu.temporal_stats().mode != TemporalMode::Off {
                // Include the adjacent triangles around disturbed posts and
                // cover restored soil when replaying an earlier snapshot.
                let mut lo = [f32::INFINITY; 2];
                let mut hi = [f32::NEG_INFINITY; 2];
                for p in next.changed_posts(&room.cuts) {
                    for k in 0..2 {
                        lo[k] = lo[k].min(p[k]);
                        hi[k] = hi[k].max(p[k]);
                    }
                }
                if lo[0].is_finite() {
                    let center = |i: usize, room: i32| {
                        f64::from(room) * f64::from(ROOM_SIZE) + f64::from(lo[i] + hi[i]) * 0.5
                    };
                    let extent = |i: usize| 1. + f64::from(hi[i] - lo[i]) * 0.5;
                    inner.gpu.invalidate_temporal_region(
                        distributed_game_three::Vec3::new(center(0, x), 0., -center(1, y)),
                        distributed_game_three::Vec3::new(extent(0), 100., extent(1)),
                    );
                }
            }
            room.recut(
                &mut inner.gpu,
                inner.environment.as_mut(),
                inner.grid.as_ref(),
                next,
                pools,
            )?;
            // An otherwise stationary swing or warning can straddle an
            // edited room boundary. Resurvey on its next visible frame.
            for body in inner.bodies.values_mut() {
                body.slam = None;
                body.strike = Default::default();
            }
        }
        Ok(true)
    }

    /// Only water elevations changed. Both render paths interpolate
    /// them in the water shader on the next draw.
    #[wasm_bindgen(js_name = observePools)]
    pub fn observe_pools(&self, seed: u32, x: i32, y: i32, pools: &[u8]) -> Result<bool, String> {
        let inner = &mut *self.inner.borrow_mut();
        let Some(room) = inner
            .rooms
            .get_mut(&(x, y))
            .filter(|r| r.context.seed == seed)
        else {
            return Ok(false);
        };
        room.observe_pools(
            &mut inner.gpu,
            inner.environment.as_mut(),
            inner.grid.as_ref(),
            Pools::unpack(pools).ok_or("Invalid pool levels")?,
        )?;
        Ok(true)
    }

    /// A laser met something at a place of a room that looks along the normal: it
    /// is charred there for a while, and smokes.
    #[expect(clippy::too_many_arguments, reason = "a room, a place and a normal")]
    pub fn burn(
        &self,
        rx: i32,
        ry: i32,
        x: f32,
        y: f32,
        z: f32,
        nx: f32,
        ny: f32,
        nz: f32,
    ) -> Result<(), String> {
        let inner = &mut *self.inner.borrow_mut();
        let (Some(room), Some(env)) = (inner.rooms.get(&(rx, ry)), &mut inner.environment) else {
            return Ok(());
        };
        let corner = Vector3::new(rx.into(), 0., -f64::from(ry)) * f64::from(ROOM_SIZE);
        env.burns
            .mark(corner + Vector3::new(x.into(), z.into(), -f64::from(y)));
        if inner.clock.reduced {
            return Ok(());
        }
        let blow = ruin::Blow {
            at: [x, y, z],
            size: 0.16,
            normal: [nx, ny, nz],
            of: ruin::Hit::Burn,
            blade: false,
            after: 0.,
            weight: 0.,
        };
        env.dust
            .raise(&mut inner.gpu, room.root, &[blow], env.time, |a, b| {
                sample_height(&room.terrain, a, b)
            })
    }

    /// Transient effects are sent separately from the persistent edit so
    /// crossing a room boundary never replays an explosion. A zero-strength
    /// query still classifies the hit for players who turn flashes off.
    #[wasm_bindgen(js_name = blast)]
    pub fn blast(
        &self,
        rx: i32,
        ry: i32,
        x: f32,
        y: f32,
        z: f32,
        times: f32,
    ) -> Result<Option<f32>, String> {
        let inner = &mut *self.inner.borrow_mut();
        let Some(room) = inner.rooms.get(&(rx, ry)) else {
            return Ok(None);
        };
        let overhead = |p| {
            room.cuts
                .roofs_at(&room.terrain.heights, p)
                .filter(|r| z < r.top - 0.04)
                .last()
                .map(|r| r.base)
        };
        let ceiling = overhead([x, y]);
        let level = room.stage_at_feet([x, y], z);
        // The arms pass uses the same surface to place spray in place
        // of a fireball. This also works on the unlit grid.
        let spray = (level - z > 0.035 && ceiling.is_none_or(|lid| level < lid)).then_some(level);
        let Some(env) = inner.environment.as_mut() else {
            return Ok(spray);
        };
        if inner.clock.reduced || times <= 0. {
            return Ok(spray);
        }
        let submerged = spray.is_some();
        let (height, size, of) = if submerged {
            let strength = (4.2 * times - (level - z) * 0.7).clamp(1., 4. * times);
            env.water.impact(&room.context, x, y, z, level, strength);
            (level, strength * 0.48, ruin::Hit::Water)
        } else {
            // By now the bed may already have dropped. Compare the hit to
            // the original ground so a fresh crater still throws up soil.
            let grade = room.original.as_ref().unwrap_or(&room.terrain);
            let of = if ceiling.is_none() && z > sample_height(grade, x, y) + 0.2 {
                ruin::Hit::Wall
            } else {
                ruin::Hit::Earth { ceiling }
            };
            let size = if ceiling.is_some() { 1.48 } else { 2.18 };
            (z, size * times.sqrt(), of)
        };
        let below = |h: f32, lid: Option<f32>| lid.map_or(h, |cap| h.min(cap - 0.12));
        let mut blows = vec![ruin::Blow {
            at: [x, y, below(height + 0.1, ceiling)],
            size,
            normal: [0., 0., 1.],
            of,
            blade: false,
            after: 0.,
            weight: 0.,
        }];
        // Uneven jets radiate from the impact, each with its own delay
        // and trajectory. Keep the same bounded pool as collapsing walls.
        let key = game_sim::grid::mix(
            room.context.seed,
            z.to_bits(),
            x.to_bits() as i32,
            y.to_bits() as i32,
        );
        for i in 0..6u32 {
            let roll = |n: u32| game_sim::grid::unit(game_sim::grid::hash32(key ^ (3 * i + n)));
            let (s, c) = ((i as f32 + roll(0) * 0.48) * std::f32::consts::TAU / 6.).sin_cos();
            let radius = size * (0.28 + 0.36 * roll(1));
            let height = if submerged {
                height
            } else {
                sample_height(&room.terrain, x + c * radius, y + s * radius)
                    .clamp(z - 0.18, z + 0.55)
            };
            let (px, py) = (x + c * radius, y + s * radius);
            let lid = overhead([px, py]);
            let of = if matches!(of, ruin::Hit::Earth { .. }) {
                ruin::Hit::Earth { ceiling: lid }
            } else {
                of
            };
            blows.push(ruin::Blow {
                at: [px, py, below(height, lid)],
                size: size * (0.44 + 0.25 * roll(2)),
                normal: [c * 0.8, s * 0.8, 0.6],
                of,
                blade: false,
                after: 0.052 + radius * 0.045 + 0.078 * roll(2),
                weight: 0.,
            });
        }
        env.dust
            .raise(&mut inner.gpu, room.root, &blows, env.time, |a, b| {
                room.cuts
                    .roofs_at(&room.terrain.heights, [a, b])
                    .find(|roof| roof.top <= z + 0.04)
                    .map_or_else(|| sample_height(&room.terrain, a, b), |roof| roof.top)
            })?;
        Ok(spray)
    }
}

/// Where the walls of a building are, and the floor and the ceiling of a storey in
/// it (`RoomChunk::shelter`).
pub(super) type Walls = [[f32; 4]; 2];

pub(super) struct Masonry {
    /// Damage represented by this drawn mesh, even when a later report
    /// has arrived and the replacement is waiting for its streaming budget.
    pub damage: city::Damage,
    pub surface: clip::Surface,
    pub paving: Option<std::ops::Range<usize>>,
    /// What is built of pieces, and its panes, which cast no shadow.
    pub works: Option<clip::Surface>,
    pub panes: Option<Object3D>,
    pub lamps: Vec<distributed_game_three::cluster::LocalLight>,
    pub rooms: Vec<crate::architecture::city::Lamp>,
    /// The light in the storey that somebody was in last.
    pub light: Option<(Walls, Vec<[f32; 4]>)>,
    pub footings: crate::architecture::Footings,
    pub fragments: Option<Object3D>,
    pub drifts: drifts::Drifts,
}

impl Masonry {
    pub fn surfaces(&self) -> impl Iterator<Item = &clip::Surface> {
        std::iter::once(&self.surface).chain(&self.works)
    }

    pub fn nodes(&self) -> impl Iterator<Item = Object3D> + '_ {
        self.surfaces().map(|s| s.node).chain(self.panes)
    }

    pub fn light(&mut self, walls: Walls, buildings: &[city::Building]) -> &[[f32; 4]] {
        use crate::grounding::{Floor, WALL_OFFSET, WALL_ROWS};
        let light = self.light.take().filter(|(of, _)| *of == walls);
        let light = light.unwrap_or_else(|| {
            let [[w, n, e, s], [_, _, floor, ceiling]] = walls;
            let room = [[w, -s, floor], [e, -n, -ceiling]];
            let mut light = crate::architecture::city::light(room, &self.rooms);
            let grounding = Floor::city(room, buildings, &self.damage);
            grounding.pack(&mut light[WALL_OFFSET..WALL_OFFSET + WALL_ROWS]);
            (walls, light)
        });
        &self.light.insert(light).1
    }
}

impl RoomChunk {
    /// Update the index buffer only if a slab or a pebble lost support.
    /// The original buildings, flames, roof survey and wind phase survive.
    pub(super) fn refresh_supports(
        &mut self,
        gpu: &mut GpuApp,
        env: &Environment,
    ) -> Result<(), String> {
        let (Some(batch), Some(group)) = (&mut self.structure, self.landscape) else {
            return Ok(());
        };
        if let Some(reef) = &mut self.reef {
            reef.excavate(
                gpu,
                &self.layout,
                self.original.as_ref().unwrap_or(&self.terrain),
                &self.cuts,
            )?;
        }
        if let Some(trees) = &mut self.tree_cover {
            trees.excavate(&self.cuts);
        }
        let node = gpu
            .scene_mut()
            .get_mut(batch.surface.node)
            .map_err(|e| e.to_string())?;
        if let NodeKind::Mesh(mesh) = &mut node.kind {
            if let Some(indices) = batch
                .footings
                .recut(mesh.geometry.get_index().unwrap_or_default(), &self.cuts)
            {
                // Retain the geometry identity so three-rs keeps the vertex
                // buffers. Its cache checks attribute revisions before the
                // index. Mark the new draw count even for an equal-size swap.
                let geometry = Arc::make_mut(&mut mesh.geometry);
                let count = indices.len() as u32;
                geometry.set_index(Some(indices));
                if let Some(Attribute::U32(n)) = geometry.attributes.get_mut("visibleIndices") {
                    n.array_mut()[0] = count;
                } else {
                    geometry.set_attribute(
                        "visibleIndices",
                        Attribute::U32(
                            BufferAttribute::new(vec![count], 1, false)
                                .map_err(|e| e.to_string())?,
                        ),
                    );
                }
                // Strip bounds follow index order. Excavation can move a
                // triangle into another strip, even at the same draw count.
                batch.surface = clip::Surface::new(batch.surface.node, geometry);
                node.draw_range = None;
            }
        }
        if let Some(old) = batch.fragments.take() {
            self.static_surfaces.retain(|s| s.node != old);
            gpu.dispose(old).map_err(|e| e.to_string())?;
        }
        let biome = self.layout.biome;
        let fragments = crate::architecture::fragments(
            &self.context,
            biome,
            &self.terrain,
            &self.cuts,
            &batch.footings,
        );
        if fragments.indices.is_empty() {
            return Ok(());
        }
        let tags = crate::architecture::finish_codes(&fragments, biome, &[]);
        let upland =
            game_sim::mobpit::upland::upland(self.context.seed, (self.context.x, self.context.y));
        let uv: Vec<_> = fragments
            .positions
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|&[x, _, y]| strata::code(strata::rock(&upland, biome, x, y)))
            .collect();
        let len = uv.len();
        let mut debris = mesh_from(fragments.positions, uv, fragments.indices)?;
        for attr in ["uv1", "uv2"] {
            // Negative uv1.x marks newly exposed chips. An old cliff's
            // lichen and moss do not belong on fresh fracture faces.
            let mut values = vec![0.; len];
            if attr == "uv1" {
                for x in values.iter_mut().step_by(2) {
                    *x = -1.;
                }
            }
            debris.set_attribute(
                attr,
                Attribute::F32(BufferAttribute::new(values, 2, false).map_err(|e| e.to_string())?),
            );
        }
        set_stone_colors(&mut debris, &fragments.colors, tags)?;
        let handle = gpu
            .spawn_with_material(
                group,
                Arc::new(debris),
                env.finishes.rock(),
                Default::default(),
            )
            .map_err(|e| e.to_string())?;
        let node = gpu.scene_mut().get_mut(handle).map_err(|e| e.to_string())?;
        node.cast_shadow = true;
        node.receive_shadow = true;
        batch.fragments = Some(handle);
        Ok(())
    }

    pub(super) fn stage(&self, p: [f32; 2]) -> f32 {
        self.dry
            .level(p, self.living.field.at(game_sim::mobpit::living::uv(p)))
    }

    /// Water contact at this elevation, excluding a pool above a solid roof.
    pub(super) fn stage_at_feet(&self, p: [f32; 2], feet: f32) -> f32 {
        self.dry.level_at_feet(
            p,
            feet,
            self.living.field.at(game_sim::mobpit::living::uv(p)),
        )
    }

    fn observe_pools(
        &mut self,
        gpu: &mut GpuApp,
        env: Option<&mut Environment>,
        grid: Option<&water::Grid>,
        pools: Pools,
    ) -> Result<(), String> {
        // Rebuild the clipped sheet when a spill recruits new posts or
        // changes the supporting deck. Ordinary ripples keep the buffer.
        let new_posts = !self.dry.pools().same_footprint(&pools);
        let new_bed = self.dry.set_pools(pools);
        if new_posts || new_bed {
            self.refresh_water(gpu, env, grid)?;
        }
        Ok(())
    }

    fn refresh_water(
        &mut self,
        gpu: &mut GpuApp,
        env: Option<&mut Environment>,
        grid: Option<&water::Grid>,
    ) -> Result<(), String> {
        let moving = !self.dry.pools().is_empty();
        if let Some(env) = env {
            let bed = self.dry.water_bed(&self.terrain);
            env.water.shore.recut(&self.context, &bed);
            if let Some(cascade) = &mut self.waterfall {
                cascade.recut();
            }
            if let Some(sheet) = &mut self.surface {
                let updated = crate::hydrology::build_with_shore(&self.context, &bed, moving);
                if *sheet != updated {
                    *sheet = updated;
                    env.water.invalidate_surface();
                }
            }
        } else if let Some(grid) = grid {
            if let Some(old) = self.basin.take() {
                self.static_surfaces.retain(|s| s.node != old);
                gpu.dispose(old).map_err(|e| e.to_string())?;
            }
            let sheet = crate::hydrology::build_surface(
                &self.context,
                &self.dry.water_bed(&self.terrain),
                moving,
            );
            if !sheet.indices.is_empty() {
                let geometry = Arc::new(clipped_mesh(sheet.positions, sheet.uvs, sheet.indices)?);
                let handle = gpu
                    .spawn_with_material(
                        self.root,
                        Arc::clone(&geometry),
                        Arc::clone(&grid.surface),
                        Default::default(),
                    )
                    .map_err(|e| e.to_string())?;
                let node = gpu.scene_mut().get_mut(handle).map_err(|e| e.to_string())?;
                node.render_order = -2;
                node.name = "Basin".into();
                node.frustum_culled = false;
                self.static_surfaces
                    .push(clip::Surface::sheet(handle, &geometry, Vector3::ZERO));
                self.basin = Some(handle);
            }
        }
        Ok(())
    }

    /// No grass where the ground is dug out or a floor is.
    pub(super) fn mow(&mut self) {
        let floors = self.ruin.as_ref().map_or(&[][..], |wall| &wall.floors);
        self.grass.excavate(&self.terrain, &self.cuts, floors);
    }

    fn recut(
        &mut self,
        gpu: &mut GpuApp,
        mut env: Option<&mut Environment>,
        grid: Option<&water::Grid>,
        cuts: Excavation,
        pools: Pools,
    ) -> Result<(), String> {
        let Some(node) = self.floor else {
            return Ok(());
        };
        let base = self.original.get_or_insert_with(|| self.terrain.clone());
        self.dry = DryCuts::survey(&cuts, &base.heights);
        self.dry.set_pools(pools);
        // Beaches can have driftwood spanning several posts. Only a
        // change to those banks needs the full coastal placement pass.
        if let Some(coast) = &self.coast {
            let coastal =
                |(i, p, _)| self.cuts.depth(i) != cuts.depth(i) && coast.exposure(p) >= 0.25;
            self.cover_cut |= cuts.posts().any(coastal) || self.cuts.posts().any(coastal);
        }
        self.saved_cover = Default::default();
        self.beds.excavate(&self.cuts, &cuts);
        self.terrain = cuts.surface(base);
        self.cuts = cuts;
        let habitat = self
            .coast
            .as_ref()
            .map(|c| (&self.context, &self.layout, c));
        let mut floor = mesh_from_terrain(&self.terrain, habitat, &self.cuts, &self.dry)?;
        // Both the floor and the grid water sheet change bounds and can
        // change index counts. Never trim the new basin with a retired node.
        self.static_surfaces.clear();
        self.refresh_water(gpu, env.as_deref_mut(), grid)?;
        if let Some(env) = env {
            water::set_ground_phase(&mut floor, &self.context)?;
            self.refresh_supports(gpu, env)?;
            // City asphalt is a single slab. Split it around disturbed cells
            // on the next budgeted masonry update, retaining loose fragments.
            self.refresh |= !self.layout.city.is_empty() && self.landscape.is_some();
            self.mow();
            self.till(gpu)?;
            if self.cover_cut {
                self.pending_cover = None;
            }
            if self.cover.is_some() {
                self.clip_roots(gpu, &env.cover)?;
            }
        }
        self.static_surfaces.push(clip::Surface::new(node, &floor));
        let node = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
        node.cast_shadow = node.receive_shadow && terrain_casts_shadow(&self.context, &self.cuts);
        if let NodeKind::Mesh(mesh) = &mut node.kind {
            mesh.geometry = Arc::new(floor);
        }
        Ok(())
    }
}
