//! Render the authoritative fuel grid and terrain-following ash. Streamed
//! rooms own no GPU fire resources. Each occupied cell chooses a stable site
//! and contributes at most one volume, sound and point-light candidate.
use super::*;
use crate::{burn_sites, scorch};
use distributed_game_world::{
    combustion::fireline::{Fuel, Key},
    ecology::{woodland::Scar, Front},
};
use game_sim::{grid, mobpit::living};

mod firebrands;
mod front;

const BURNS: usize = 18;
const CLOUDS: usize = 11;
const TOTAL: usize = BURNS + CLOUDS;

#[derive(Clone, Copy)]
struct Parcel {
    id: u32,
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
    pub emitters: Vec<fire::Emitter>,
    visible: usize,
}

fn fuel(room: &RoomChunk) -> &living::FuelSurvey {
    room.living.fuel.get_or_init(|| {
        Box::new(living::FuelSurvey::new(
            &room.context,
            &room.layout,
            room.living.sites,
            |x, y| room.terrain.surface(x, y).map(|p| p.0),
        ))
    })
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
    room.living.trees.bytes().enumerate().filter_map(|(i, c)| {
        let mut scar = Scar::decode(c);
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
            emitters: Vec::with_capacity(BURNS),
            visible: 0,
        })
    }

    pub fn advance(
        &mut self,
        gpu: &mut GpuApp,
        rooms: &mut HashMap<(i32, i32), RoomChunk>,
        listener: Vector3,
        clock: &life::Clock,
        dt: f32,
    ) -> Result<(), String> {
        self.trails.advance(gpu, rooms, listener, clock)?;
        let seed = rooms.values().next().map_or(0, |r| r.context.seed);
        self.survey.begin(seed, dt);
        self.cells.clear();
        self.burns.clear();
        self.ash.clear();
        self.emitters.clear();
        let t = clock.seconds;
        let now = if clock.reduced {
            0.
        } else {
            t.rem_euclid(4096.) as f32
        };
        for room in rooms.values_mut().filter(|r| {
            r.landscape.is_some() && (!r.living.trees.is_empty() || r.avalanche.is_some())
        }) {
            let origin = gpu
                .scene()
                .get(room.root)
                .map_err(|e| e.to_string())?
                .position;
            if origin.distance(listener) > 79. {
                continue;
            }
            let ctx = &room.context;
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
                });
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
                        id,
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
        self.survey.fireline.finish();
        let eye = gpu
            .scene()
            .get(gpu.camera_node())
            .map_err(|e| e.to_string())?
            .position;
        for cell in &self.cells {
            let patch = self.survey.record(cell.key);
            if cell.scar.heat <= 0. {
                continue;
            }
            // Keep the expensive smoke columns at the surveyed fuel sites.
            // Their ignition follows the local advancing front, including
            // on the far side of a portal. A solitary tree can carry fire
            // even where no square metre supports a whole stand of grass.
            let heat = if let Some(patch) = patch {
                self.front.gather(cell, patch, eye);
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
                id: cell.id,
                distance,
                position: foot + Vector3::new(0., rise - 0.1, 0.),
                scale: Vector3::new(width, rise, width),
                params: [0., heat, cell.scar.char, grid::unit(cell.id) * 113.],
                flow: cell.flow,
            });
        }
        self.front.draw(gpu, now)?;
        // Cold charcoal and the last cleared patch must reach the soil and
        // grass compute passes even after the final smoke volume retires.
        if let Some(bytes) = self.survey.update() {
            self.scorch
                .write(gpu.renderer(), 0, bytes)
                .map_err(|e| e.to_string())?;
        }
        for (items, cap) in [(&mut self.burns, BURNS), (&mut self.ash, CLOUDS)] {
            items.sort_unstable_by(|a, b| a.distance.total_cmp(&b.distance).then(a.id.cmp(&b.id)));
            items.truncate(cap);
        }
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
            if i < self.burns.len() && p.distance < 23. {
                let s = f64::from(p.params[1] * (1. + 0.10 * (p.params[3] + now * 11.).sin()));
                self.emitters.push(fire::Emitter {
                    id: p.id,
                    at: p.position - Vector3::new(0., p.scale.y * 0.62, 0.),
                    distance: p.distance,
                    intensity: s * 1.7,
                    wind: (p.flow[0].hypot(p.flow[1]) / 14.).min(1.),
                });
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
