//! Visualize dry, reached fuel and its residue independently of shared
//! smoke, sound and light. The fixed GPU budgets belong to the viewport.
use super::*;
use crate::{burn_sites, scorch};
use distributed_game_world::{
    combustion::fireline::{offset, Authority, Fuel, Key, SAMPLES, SIDE},
    ecology::{
        woodland::{gust, Scar, CELLS, GRID},
        Front,
    },
};
use game_sim::{grid, mobpit::living};

mod firebrands;
mod front;
mod incident;

const BURNS: usize = 18;
const CLOUDS: usize = 11;
const TOTAL: usize = BURNS + CLOUDS;

#[derive(Clone, Copy)]
struct Parcel {
    id: u64,
    position: Vector3,
    scale: Vector3,
    distance: f64,
    params: [f32; 4],
    flow: [f32; 2],
}

struct Burn {
    id: u32,
    key: Key,
    origin: Vector3,
    site: living::FuelSite,
    scar: Scar,
    flow: [f32; 2],
    rich: bool,
}

pub(super) struct Wildfire {
    front: front::FireBed,
    cells: Vec<Burn>,
    slots: Vec<Object3D>,
    trails: firebrands::Trails,
    params: GpuBuffer,
    pub scorch: GpuBuffer,
    survey: scorch::Survey,
    burns: Vec<Parcel>,
    ash: Vec<Parcel>,
    active: Vec<incident::Site>,
    incidents: incident::Incidents,
    seed: Option<u32>,
    rich_rooms: HashSet<(i32, i32)>,
    next_rich_rooms: HashSet<(i32, i32)>,
    selected: incident::VolumeSelection<BURNS>,
    pub emitters: Vec<fire::Emitter>,
    pub lights: Vec<fire::Emitter>,
    pub stats: [u32; 11],
    visible: usize,
}

pub(super) fn fuel(room: &RoomChunk) -> &living::FuelSurvey {
    room.living.fuel.get_or_init(|| {
        let roads = room.settlement.as_ref().and_then(|s| s.canonical_roads());
        Box::new(living::FuelSurvey::from_terrain(
            &room.context,
            &room.layout,
            room.living.sites,
            &room.terrain,
            roads,
        ))
    })
}

fn trunk(room: &RoomChunk, point: [f32; 2]) -> Option<[f32; 2]> {
    let fuel = fuel(room);
    let sample = fuel.sample_at(point)?;
    fuel.wood_root(sample.index, sample.local)
}

pub(super) fn burn_point(room: &RoomChunk, index: usize) -> Option<([f32; 2], bool)> {
    let site = fuel(room).sites.get(index)?;
    (site.cover > 0.).then_some((site.point, site.tree))
}

/// Share the exact fuel anchors with the map and bearings. Already burnt
/// ground can persist under a rising tide, but it cannot carry a flame.
pub(super) fn survey(
    room: &RoomChunk,
) -> impl Iterator<Item = (usize, living::FuelSite, Scar)> + '_ {
    let last_patch = room
        .living
        .fire
        .as_ref()
        .and_then(|view| view.patches.last());
    let occupied = room
        .living
        .trees
        .len()
        .max(last_patch.map_or(0, |p| usize::from(p.index) + 1));
    (0..occupied.min(CELLS)).filter_map(|i| {
        let mut scar = room
            .living
            .trees
            .as_bytes()
            .get(i)
            .map_or_else(Scar::default, |&c| Scar::decode(c));
        if let Some(view) = &room.living.fire {
            let patch = view.patch(i);
            if patch.is_none() && scar.char == 0. {
                return None;
            }
            let survey = fuel(room);
            let mut site = survey.sites[i];
            scar.heat = 0.;
            if let Some(patch) = patch {
                let allowed = patch.reached & !patch.quenched;
                for (j, signal) in patch.sites.iter().enumerate() {
                    scar.char = scar.char.max(signal.char);
                    if allowed & (1 << j) == 0 || signal.release <= scar.heat {
                        continue;
                    }
                    if let Some(sample) = survey
                        .sample(i, j)
                        .filter(|sample| sample.dry_at(room.living.field))
                    {
                        scar.heat = signal.release;
                        site.point = sample.point;
                        site.elevation = sample.elevation;
                    }
                }
            }
            return (scar.heat > 0. || scar.char > 0.).then_some((i, site, scar));
        }
        if scar.heat == 0. && scar.char == 0. {
            return None;
        }
        let site = fuel(room).sites.get(i)?;
        if site.cover <= 0. {
            return None;
        }
        if site.elevation <= room.living.field.at(living::uv(site.point)) {
            scar.heat = 0.;
        }
        (scar.heat > 0. || scar.char > 0.).then_some((i, *site, scar))
    })
}

impl Wildfire {
    pub async fn new(gpu: &mut GpuApp, climate: &GpuBuffer) -> Result<Self, String> {
        let params = GpuBuffer::zeroed(gpu.renderer(), (TOTAL * 32) as u64, BufferAccess::Read)
            .map_err(|e| e.to_string())?;
        let source = concat!(
            include_str!("climate.wgsl"),
            "\n",
            include_str!("wildfire.wgsl")
        );
        let shader = Arc::new(
            ShaderProgram::new(gpu.renderer(), source, &[climate, &params])
                .await
                .map_err(|e| e.to_string())?,
        );
        let group = gpu.insert_group();
        let mesh = foundry::volume_proxy([-1.; 3], [1.; 3])?;
        let mut slots = Vec::with_capacity(TOTAL);
        for i in 0..TOTAL {
            let mut m = MeshBasicMaterial::default();
            m.properties.side = Side::Double;
            m.properties.force_single_pass = true;
            m.properties.transparent = true;
            m.properties.depth_write = false;
            m.properties.vertex_program = Some(Arc::clone(&shader));
            m.properties.vertex_uniforms[0][0] = i as f32;
            let node = gpu
                .spawn_with_material(
                    group,
                    Arc::clone(&mesh),
                    Arc::new(Material::Basic(m)),
                    Default::default(),
                )
                .map_err(|e| e.to_string())?;
            let n = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
            n.visible = false;
            n.render_order = 8;
            slots.push(node);
        }
        let scorch = GpuBuffer::zeroed(gpu.renderer(), scorch::BYTES as u64, BufferAccess::Read)
            .map_err(|e| e.to_string())?;
        Ok(Self {
            front: front::FireBed::new(gpu, climate).await?,
            cells: Vec::new(),
            scorch,
            survey: scorch::Survey::default(),
            slots,
            trails: firebrands::Trails::new(gpu, climate).await?,
            params,
            burns: Vec::new(),
            ash: Vec::new(),
            active: Vec::new(),
            incidents: incident::Incidents::default(),
            seed: None,
            rich_rooms: HashSet::new(),
            next_rich_rooms: HashSet::new(),
            selected: Default::default(),
            emitters: Vec::with_capacity(BURNS),
            lights: Vec::with_capacity(BURNS),
            stats: [0; 11],
            visible: 0,
        })
    }

    pub fn advance(
        &mut self,
        gpu: &mut GpuApp,
        rooms: &mut HashMap<(i32, i32), RoomChunk>,
        listener: Vector3,
        world_origin: Vector3,
        clock: &life::Clock,
        dt: f32,
    ) -> Result<(), String> {
        self.trails.advance(gpu, rooms, listener, clock)?;
        let seed = rooms.values().next().map_or(0, |r| r.context.seed);
        if self.seed.replace(seed) != Some(seed) {
            self.incidents = incident::Incidents::default();
            self.rich_rooms.clear();
            self.selected = Default::default();
        }
        self.next_rich_rooms.clear();
        self.survey.begin(seed, dt);
        self.cells.clear();
        self.burns.clear();
        self.ash.clear();
        self.emitters.clear();
        self.lights.clear();
        self.active.clear();
        let t = clock.seconds;
        let now = if clock.reduced {
            0.
        } else {
            t.rem_euclid(4096.) as f32
        };
        for room in rooms.values_mut().filter(|r| r.landscape.is_some()) {
            let ctx = &room.context;
            let room_key = (ctx.x, ctx.y);
            let has_history = self.rich_rooms.contains(&room_key);
            let rich_rows = room
                .living
                .fire
                .as_ref()
                .is_some_and(|v| !v.patches.is_empty());
            if !has_history
                && !rich_rows
                && room.living.trees.is_empty()
                && room.avalanche.is_none()
            {
                continue;
            }
            let origin = gpu
                .scene()
                .get(room.root)
                .map_err(|e| e.to_string())?
                .position;
            if let Some(view) = &room.living.fire {
                // Keep the rich clock for every resident room. Neither an
                // orbit cull nor a change of floating origin is a new fire.
                let mut patches = view.patches.iter().peekable();
                let delay = room.living.fire_elapsed(t);
                for index in 0..CELLS {
                    let observed = patches.next_if(|p| usize::from(p.index) == index);
                    let key = scorch::key(ctx.x, ctx.y, index);
                    let scar = room
                        .living
                        .trees
                        .as_bytes()
                        .get(index)
                        .copied()
                        .map_or_else(Scar::default, Scar::decode);
                    let history = has_history && self.survey.fireline.has_release_history(key);
                    if observed.is_none() && scar.char <= 0. && !history {
                        continue;
                    }
                    if observed.is_some() || history {
                        self.next_rich_rooms.insert(room_key);
                    }
                    let survey = fuel(room);
                    let site = survey.sites[index];
                    let live = observed
                        .is_some_and(|p| p.sites.iter().any(|s| s.release > 0. || s.smoke > 0.));
                    let wind = if history || live {
                        let point = living::world(ctx, site.point);
                        gust(point, t, Front::at(ctx.seed, point, t).wind)
                    } else {
                        [0.; 2]
                    };
                    let mut ground = 0;
                    let bed = std::array::from_fn(|i| {
                        let Some(sample) = survey.sample(index, i) else {
                            return f32::NEG_INFINITY;
                        };
                        ground |= 1u16 << i;
                        if sample.dry_at(room.living.field) {
                            sample.elevation
                        } else {
                            f32::NEG_INFINITY
                        }
                    });
                    let tick = observed.map_or(view.tick, |p| p.tick);
                    self.survey.fireline.observe_release(
                        key,
                        Authority {
                            tick,
                            elapsed: delay + view.tick.saturating_sub(tick) as f32 * 0.25,
                            patch: observed,
                            bed,
                            ground,
                            char: scar.char,
                            wind,
                        },
                    );
                    self.cells.push(Burn {
                        key,
                        site,
                        scar,
                        origin,
                        flow: [0.; 2],
                        id: grid::mix(ctx.seed, 9973 + index as u32, ctx.x, ctx.y),
                        rich: true,
                    });
                }
            } else if origin.distance(listener) <= 79. {
                for (index, site, scar) in survey(room) {
                    let key = scorch::key(ctx.x, ctx.y, index);
                    let [x, y] = scorch::corner(key);
                    let wind = if scar.heat > 0. {
                        Front::at(ctx.seed, living::world(ctx, site.point), t).wind
                    } else {
                        [0.; 2]
                    };
                    let bed = burn_sites::bed(
                        fuel(room),
                        index,
                        room.living.field,
                        |p| room.settlement.as_ref().is_some_and(|s| s.roads.covers(p)),
                        room.layout.open,
                    );
                    self.survey.fireline.observe(
                        key,
                        Fuel {
                            bed,
                            wind,
                            scar,
                            anchor: [site.point[0] - x, site.point[1] - y],
                        },
                    );
                    self.cells.push(Burn {
                        key,
                        site,
                        scar,
                        origin,
                        flow: [wind[0], -wind[1]],
                        id: grid::mix(ctx.seed, 9973 + index as u32, ctx.x, ctx.y),
                        rich: false,
                    });
                }
            }
            if let Some(avalanche) = &mut room.avalanche {
                let [x, y] = avalanche.center;
                let near = origin + Vector3::new(x.into(), 0., -f64::from(y));
                if near.distance(listener) > 44. {
                    continue;
                }
                let point = living::world(ctx, [x, y]);
                let w = Front::at(ctx.seed, point, t);
                let flow = [w.wind[0], -w.wind[1]];
                let rain = w.rain * (1. - living::cold(ctx.seed, point, t));
                let lobes = avalanche.sample(t, w.wind, rain, clock.reduced)?;
                // Interleave the dense leading cloud, the rising backwash
                // and the smaller trailing billows. Do not draw 100 boxes
                // over the same patch of screen.
                let stride = lobes.len().div_ceil(CLOUDS).max(1);
                for (index, lobe) in lobes.iter().enumerate().step_by(stride) {
                    if lobe.mass < 0.015 {
                        continue;
                    }
                    let [x, h, y] = lobe.center;
                    let position = origin + Vector3::new(x, h, -y);
                    let [wide, tall, long] = lobe.radius;
                    let id = grid::mix(ctx.seed, 6177 + index as u32, ctx.x, ctx.y);
                    self.ash.push(Parcel {
                        id: u64::from(id),
                        position,
                        scale: Vector3::new(wide, tall, long) * 1.53,
                        distance: position.distance(listener),
                        flow,
                        params: [
                            1.,
                            lobe.mass as f32,
                            lobe.basal as f32,
                            grid::unit(id) * 73.,
                        ],
                    });
                }
            }
        }
        std::mem::swap(&mut self.rich_rooms, &mut self.next_rich_rooms);
        self.survey.fireline.finish();
        let eye = gpu
            .scene()
            .get(gpu.camera_node())
            .map_err(|e| e.to_string())?
            .position;
        for cell in &self.cells {
            let patch = self.survey.record(cell.key);
            if cell.rich {
                let Some(patch) = patch else { continue };
                let [rx, ry] = cell.key.map(|p| p.div_euclid(GRID as i64) as i32);
                let room = &rooms[&(rx, ry)];
                let [x, y] = scorch::corner(cell.key);
                let [wx, wy] = patch.wind();
                if let Some((i, power)) = patch.quench_contact() {
                    let [u, v] = offset(i);
                    if let Some((h, _)) = room.terrain.surface(x + u, y + v) {
                        let at =
                            cell.origin + Vector3::new((x + u).into(), h.into(), -(y + v) as f64);
                        if at.distance(listener) < 52. {
                            self.incidents.condense(at + world_origin, power, [wx, -wy]);
                        }
                    }
                }
                let mut trunk_roots = 0;
                let mut wet_roots = 0;
                for i in 0..SAMPLES {
                    let Some(sample) = patch.emission(i) else {
                        continue;
                    };
                    if sample.release < 0.014
                        && sample.smoke <= 0.
                        && (!sample.wood || sample.glow < 0.014)
                    {
                        continue;
                    }
                    let [u, v] = offset(i);
                    let mut point = [x + u, patch.bed[i], y + v];
                    if let Some(root) = sample.wood.then(|| trunk(room, [x + u, y + v])).flatten() {
                        let Some((height, _)) =
                            room.terrain
                                .surface(root[0], root[1])
                                .filter(|(height, _)| {
                                    *height > room.living.field.at(living::uv(root)) + 0.02
                                })
                        else {
                            wet_roots |= 1 << i;
                            continue;
                        };
                        trunk_roots |= 1 << i;
                        point = [root[0], height, root[1]];
                    }
                    let [px, h, py] = point;
                    let foot =
                        cell.origin + Vector3::new(f64::from(px), f64::from(h), -f64::from(py));
                    if sample.release >= 0.014 || sample.smoke > 0. {
                        self.active.push(incident::Site {
                            key: [
                                cell.key[0] * SIDE as i64 + (i % SIDE) as i64,
                                cell.key[1] * SIDE as i64 + (i / SIDE) as i64,
                            ],
                            at: foot + world_origin,
                            gas: sample.release,
                            smoke: sample.smoke,
                            wind: [wx, -wy],
                        });
                    }
                    if trunk_roots & (1 << i) == 0
                        || (sample.release < 0.003 && sample.glow < 0.014)
                    {
                        continue;
                    }
                    let distance = foot.distance(listener);
                    if distance > 52. {
                        continue;
                    }
                    let power = f64::from(1. - (-4.4 * sample.release).exp());
                    let width = 0.53 + power * 0.33;
                    let rise = 0.51 + power * 0.96;
                    let tag = grid::hash32(cell.id ^ (i as u32).wrapping_mul(0xd1b5_4a35));
                    self.burns.push(Parcel {
                        id: (2u64 << 32) | u64::from(tag),
                        distance,
                        position: foot + Vector3::new(0., rise - 0.025, 0.),
                        scale: Vector3::new(width, rise, width),
                        params: [3., power as f32, sample.glow, grid::unit(tag) * 97.],
                        flow: [wx, -wy],
                    });
                }
                self.front.gather(
                    cell,
                    patch,
                    eye,
                    Some((&room.terrain, room.living.field)),
                    [trunk_roots, wet_roots],
                );
                continue;
            }
            if cell.scar.heat <= 0. {
                continue;
            }
            // Keep the expensive smoke columns at the surveyed fuel sites.
            // Their ignition follows the local advancing front, including
            // on the far side of a portal. A solitary tree can carry fire
            // even where no square metre supports a whole stand of grass.
            let heat = if let Some(patch) = patch {
                self.front.gather(cell, patch, eye, None, [0; 2]);
                patch.source_heat()
            } else if cell.site.tree {
                cell.scar.heat
            } else {
                continue;
            };
            if heat < 0.035 {
                continue;
            }
            let [x, y] = cell.site.point;
            let foot =
                cell.origin + Vector3::new(x.into(), cell.site.elevation.into(), -f64::from(y));
            let distance = foot.distance(listener);
            if distance > 52. {
                continue;
            }
            let [width, rise] = cell.site.volume(heat).map(f64::from);
            self.burns.push(Parcel {
                id: u64::from(cell.id),
                distance,
                position: foot + Vector3::new(0., rise - 0.1, 0.),
                scale: Vector3::new(width, rise, width),
                params: [0., heat, cell.scar.char, grid::unit(cell.id) * 113.],
                flow: cell.flow,
            });
        }
        self.incidents
            .update(&self.active, listener + world_origin, dt, |point| {
                let world = [point.x, -point.z];
                let [east, north] = gust(world, t, Front::at(seed, world, t).wind);
                [east, -north]
            });
        for smoke in &self.incidents.puffs {
            let position = smoke.at - world_origin;
            let distance = position.distance(listener);
            let density = smoke.density();
            if distance >= 52. || density < 0.006 {
                continue;
            }
            self.burns.push(Parcel {
                id: (1u64 << 32) | u64::from(smoke.id),
                distance,
                position,
                scale: smoke.scale(),
                params: [
                    if smoke.steam { 2.25 } else { 2. },
                    density,
                    smoke.maturity(),
                    grid::unit(grid::hash32(smoke.id)) * 113.,
                ],
                flow: smoke.wind,
            });
        }
        let emitter = |s: &incident::Bed| fire::Emitter {
            id: s.id,
            at: s.at - world_origin,
            distance: s.distance,
            intensity: s.strength,
            wind: s.wind,
            drive: Some((s.strength * 0.64).clamp(0.1, 1.3) as f32),
            tint: None,
            bowl: false,
        };
        self.emitters
            .extend(self.incidents.audio.iter().map(emitter));
        self.lights
            .extend(self.incidents.lights.iter().map(emitter));
        let [tongues, clipped_tongues] = self.front.draw(gpu, now)?;
        // Cold charcoal and the last cleared patch must reach the soil and
        // grass compute passes even after the final smoke volume retires.
        let mut scorch_bytes = 0;
        if let Some((offset, bytes)) = self.survey.update() {
            scorch_bytes = bytes.len();
            self.scorch
                .write(gpu.renderer(), offset, bytes)
                .map_err(|e| e.to_string())?;
        }
        let clipped_volumes = self.burns.len().saturating_sub(BURNS);
        let score = |p: &Parcel| {
            let loyalty = if self.selected.weight(p.id).is_some() {
                1.23
            } else {
                1.
            };
            let power = f64::from(p.params[1]).sqrt();
            let optics = if p.params[0] > 2.5 {
                0.48 + 0.89 * power
            } else if p.params[0] > 1.5 {
                if p.params[0] > 2. {
                    1.38 * power
                } else {
                    power
                }
            } else {
                1.
            };
            loyalty * optics / (1. + p.distance * 0.12)
        };
        self.burns
            .sort_unstable_by(|a, b| score(b).total_cmp(&score(a)).then(a.id.cmp(&b.id)));
        let retired = self.selected.select(
            self.burns
                .iter()
                .map(|p| (p.id, (2. ..2.5).contains(&p.params[0]))),
            dt,
        );
        self.burns.retain_mut(|p| {
            if let Some(weight) = self.selected.weight(p.id) {
                p.params[1] *= weight;
                true
            } else {
                false
            }
        });
        // Legacy source IDs are hashes. Even a collision must respect
        // the hard limit on the shared GPU slots.
        self.burns.truncate(BURNS);
        self.ash
            .sort_unstable_by(|a, b| a.distance.total_cmp(&b.distance).then(a.id.cmp(&b.id)));
        self.ash.truncate(CLOUDS);
        let [groups, peaks, puffs] = self.incidents.counts();
        self.stats = [
            tongues,
            clipped_tongues,
            self.active.len(),
            groups,
            peaks,
            puffs,
            self.burns.len(),
            clipped_volumes,
            retired,
            scorch_bytes,
            self.incidents.touched,
        ]
        .map(|v| v as u32);
        let n = self.burns.len() + self.ash.len();
        if n == 0 && self.visible == 0 {
            return Ok(());
        }
        let mut bytes = [0u8; TOTAL * 32];
        for (i, p) in self.burns.iter().chain(&self.ash).enumerate() {
            let node = gpu
                .scene_mut()
                .get_mut(self.slots[i])
                .map_err(|e| e.to_string())?;
            node.position = p.position;
            node.scale = p.scale;
            node.visible = true;
            let data = p
                .params
                .into_iter()
                .chain([p.flow[0], p.flow[1], now, p.distance as f32]);
            for (out, value) in bytes[i * 32..].as_chunks_mut::<4>().0.iter_mut().zip(data) {
                out.copy_from_slice(&value.to_le_bytes());
            }
            if p.params[0] < 0.5 && p.distance < 23. {
                let s = f64::from(p.params[1] * (1. + 0.10 * (p.params[3] + now * 11.).sin()));
                let emitter = fire::Emitter {
                    id: p.id as u32,
                    at: p.position - Vector3::new(0., p.scale.y * 0.62, 0.),
                    distance: p.distance,
                    intensity: s * 1.7,
                    wind: (p.flow[0].hypot(p.flow[1]) / 14.).min(1.),
                    drive: None,
                    tint: None,
                    bowl: false,
                };
                self.emitters.push(emitter);
                self.lights.push(emitter);
            }
        }
        for &slot in self.slots.iter().take(self.visible).skip(n) {
            gpu.scene_mut()
                .get_mut(slot)
                .map_err(|e| e.to_string())?
                .visible = false;
        }
        self.visible = n;
        if n > 0 {
            self.params
                .write(gpu.renderer(), 0, &bytes[..n * 32])
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}
