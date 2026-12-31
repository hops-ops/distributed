//! Flight scene for Kestrel Sound. The authority and prediction use the same
//! airframes and height posts. The GPU owns material synthesis, optics, rotor
//! exposure, gauges, scatter and weather. Only a small uniform block changes
//! each frame, plus the transforms of the independently hinged assemblies.
use super::*;
use crate::aviation::{self, mesh::Surface, scenery, Airframe, Part};
use game_sim::mobpit::airfield::{self, islands, kind, Kind, Phase, Pilot, COUNT};
use std::f64::consts::{FRAC_PI_2, TAU};
use Quaternion as Q;
use Vector3 as V;

mod atmosphere;
mod camera;
mod chart;
mod machines;
mod sea;
mod shutter;
mod visibility;

use machines::{Aircraft, Sample};

fn error(e: impl ToString) -> String {
    e.to_string()
}

// The same progress curve drives the hinges, the pilot rig and the camera.
pub(super) use aviation::ramp;

#[derive(Clone, Copy)]
pub(super) struct Ride {
    pub pilot: Pilot,
    pub ignition: aviation::boarding::Ignition,
    pub rotation: Q,
    pub stick: Q,
    pub progress: f64,
}

impl Ride {
    pub fn kind(self) -> Kind {
        kind(self.pilot.slot)
    }
    pub fn path(self) -> aviation::boarding::Climb {
        let [x, y] = self.pilot.approach;
        aviation::boarding::Climb {
            kind: self.kind(),
            t: self.progress,
            from: self.rotation.inverse() * V::new(f64::from(x), 0., -f64::from(y)),
        }
    }
    pub fn door(self) -> f64 {
        self.path().door()
    }
}

fn geometry(s: Surface) -> Result<BufferGeometry, String> {
    let mut g = BufferGeometry::default();
    for (name, data, n) in [
        ("position", s.points, 3),
        ("normal", s.normals, 3),
        ("color", s.colors, 3),
        ("uv", s.uv, 2),
        ("uv1", s.coords, 2),
    ] {
        g.set_attribute(
            name,
            Attribute::F32(BufferAttribute::new(data, n, false).map_err(error)?),
        );
    }
    g.set_index(Some(s.indices));
    g.compute_bounding_sphere().map_err(error)?;
    Ok(g)
}

use distributed_game_three::three_rs_wasm::shadow::ShadowProgram;
struct Program {
    draw: Arc<ShaderProgram>,
    depth: Option<Arc<ShadowProgram>>,
}
async fn shader(gpu: &GpuApp, source: &str, buffers: &[&GpuBuffer]) -> Result<Program, String> {
    let source = [include_str!("flight/weather.wgsl"), source].join("\n");
    Ok(Program {
        draw: Arc::new(
            ShaderProgram::new(gpu.renderer(), &source, buffers)
                .await
                .map_err(error)?,
        ),
        depth: None,
    })
}

#[derive(Default)]
struct Pass {
    slot: usize,
    glass: bool,
    shadow: bool,
    instanced: bool,
    order: i32,
}

fn spawn(
    gpu: &mut GpuApp,
    parent: Object3D,
    g: Arc<BufferGeometry>,
    program: &Program,
    pass: Pass,
) -> Result<Object3D, String> {
    let mut mat = MeshBasicMaterial::default();
    let props = &mut mat.properties;
    props.vertex_colors = true;
    props.fog = false;
    props.vertex_program = Some(Arc::clone(&program.draw));
    if pass.shadow {
        props.shadow_program = program.depth.clone();
    }
    props.vertex_uniforms[0][0] = pass.slot as f32;
    props.side = Side::Double;
    props.transparent = pass.glass;
    props.force_single_pass = true;
    props.depth_write = !pass.glass;
    let id = gpu
        .spawn_with_material(
            parent,
            g,
            Arc::new(Material::Basic(mat)),
            Default::default(),
        )
        .map_err(error)?;
    let node = gpu.scene_mut().get_mut(id).map_err(error)?;
    node.receive_shadow = !pass.glass;
    node.cast_shadow = pass.shadow;
    node.frustum_culled = !pass.instanced;
    node.render_order = pass.order;
    Ok(id)
}

/// Generate a shared paint normal and wear map on the adapter. The
/// material holds the storage binding after this one dispatch.
async fn sheet(gpu: &GpuApp) -> Result<GpuBuffer, String> {
    use distributed_game_three::three_rs_wasm::compute::ComputeKernel;
    let renderer = gpu.renderer();
    let pixels =
        GpuBuffer::zeroed(renderer, 1024 * 1024 * 4, BufferAccess::ReadWrite).map_err(error)?;
    let kernel = ComputeKernel::new(renderer, include_str!("flight/sheet.wgsl"), &[&pixels])
        .await
        .map_err(error)?;
    kernel.dispatch(renderer, [128, 128, 1]).map_err(error)?;
    Ok(GpuBuffer {
        buffer: pixels.buffer,
        access: BufferAccess::Read,
    })
}

// Eight vec4s per tail number, then one short pose history for each
// plane. Keep everything dynamic consecutive for a single upload.
const HEADER: usize = 16 + 4 * airfield::Wind::SHOWERS.len();
const AIRFRAME: usize = 32;
const HISTORY: usize = HEADER + AIRFRAME * COUNT;
const WORDS: usize = HISTORY + aviation::vortex::WORDS * (COUNT / 2);

pub(super) struct World {
    frame: GpuBuffer,
    forest: GpuBuffer,
    chart: chart::Chart,
    visibility: Result<visibility::Visibility, String>,
    sea: sea::Channel,
    shade: sea::TreeShade,
    trees: Object3D,
    groves: scenery::Groves,
    grass: Object3D,
    land: Object3D,
    port: Object3D,
    ready: bool,
    sky: Object3D,
    rain: Object3D,
    fleet: Vec<Aircraft>,
    own: Option<usize>,
    destination: Option<[f32; 4]>,
    walker: V,
    walking: bool,
    time: f64,
    pub(super) dusk: bool,
    pub(super) rear: bool,
    pub(super) blur: bool,
    evening: f64,
    rig: camera::Rig,
    paint_motion: Result<bool, String>,
    shutter: shutter::Shutter,
    cover: Object3D,
    pub(super) rescue: aviation::Rescue,
    seed: u32,
}

impl World {
    pub async fn new(gpu: &mut GpuApp) -> Result<Self, String> {
        let frame = GpuBuffer::zeroed(
            gpu.renderer(),
            (WORDS * 4 + scenery::FLOOD_PAIRS * 16) as u64,
            BufferAccess::Uniform,
        )
        .map_err(error)?;
        let forest = GpuBuffer::zeroed(
            gpu.renderer(),
            (scenery::TREE_LIMIT * 16) as u64,
            BufferAccess::Read,
        )
        .map_err(error)?;
        // Submit independent programs in the same turn. Only the two
        // dependent passes need to wait for the chart and weather buffers.
        let frame_only = [&frame];
        let depth = "fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{return p;}
            fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{return base;}";
        let (chart, sea, clouds, skin, wake, lenses, rain_program, shadow) = futures_util::try_join!(
            chart::Chart::new(gpu),
            sea::Channel::new(gpu),
            atmosphere::Clouds::new(gpu),
            sheet(gpu),
            shader(gpu, include_str!("flight/wash.wgsl"), &frame_only),
            shader(gpu, include_str!("flight/guides.wgsl"), &frame_only),
            shader(gpu, include_str!("flight/rain.wgsl"), &frame_only),
            async {
                ShadowProgram::new(gpu.renderer(), depth)
                    .await
                    .map_err(error)
            },
        )?;
        let land = [&frame, &chart.posts];
        let travel = aviation::wiper::travel();
        let bytes = bytemuck::cast_slice(&travel);
        let blades = GpuBuffer::zeroed(gpu.renderer(), bytes.len() as u64, BufferAccess::Read)
            .map_err(error)?;
        // Keep the direct path available even if an adapter cannot create
        // the optional occlusion pipeline. The renderer reports the reason.
        let patch = scenery::patch();
        let fir = scenery::fir();
        let visibility =
            visibility::Visibility::new(gpu, &chart, &forest, &patch.indices, &fir.indices).await;
        blades.write(gpu.renderer(), 0, bytes).map_err(error)?;
        let coating = [&frame, &chart.posts, &skin, &blades];
        let grove = [
            &frame,
            &chart.posts,
            visibility.as_ref().map_or(&forest, |v| v.forest.visible()),
        ];
        let (shade, sky_program, trees_program, grass_program, mut paint, optics, mut terminal) = futures_util::try_join!(
            sea::TreeShade::new(gpu, &chart.posts, &forest),
            clouds.material(gpu, include_str!("flight/sky.wgsl"), &frame_only),
            clouds.material(gpu, aviation::TREE_MATERIAL, &grove),
            clouds.material(gpu, aviation::GRASS_MATERIAL, &land),
            clouds.material(gpu, aviation::AIRCRAFT_MATERIAL, &coating),
            clouds.material(gpu, aviation::GLASS_MATERIAL, &coating),
            clouds.material(gpu, aviation::TERMINAL_MATERIAL, &land),
        )?;
        paint.depth = Some(Arc::new(shadow));
        terminal.depth = paint.depth.clone();
        // Reuse the blades' immutable GPU table. If this optional pipeline
        // is unavailable, aircraft still retain their rigid part motion.
        let paint_motion = gpu
            .register_motion_shader_with_table(
                &[&paint.draw],
                aviation::AIRCRAFT_MOTION,
                &blades.buffer,
            )
            .await
            .map_err(error);
        let ground = clouds
            .material(
                gpu,
                aviation::LAND_MATERIAL,
                &[
                    &frame,
                    &chart.posts,
                    &sea.waves,
                    &shade.atlas,
                    visibility
                        .as_ref()
                        .map_or(&chart.patches, |v| v.ground.visible()),
                ],
            )
            .await?;
        let root = gpu.insert_group();
        let sky = spawn(
            gpu,
            root,
            sphere_geometry(32)?,
            &sky_program,
            Pass {
                instanced: true,
                order: 6,
                ..Pass::default()
            },
        )?;
        let dome = gpu.scene_mut().get_mut(sky).map_err(error)?;
        dome.scale = V::splat(12700.);
        let mut streak = Surface::default();
        streak.panel(
            [-V::X - V::Y, V::X - V::Y, V::X + V::Y, -V::X + V::Y],
            aviation::mesh::PAINT,
        );
        let mut drops = geometry(streak)?;
        drops.instance_count = Some(12288);
        let rain = spawn(
            gpu,
            root,
            Arc::new(drops),
            &rain_program,
            Pass {
                instanced: true,
                glass: true,
                order: 0,
                ..Pass::default()
            },
        )?;
        spawn(
            gpu,
            root,
            Arc::new(geometry(scenery::water())?),
            &ground,
            Pass::default(),
        )?;
        let mut tile = geometry(patch)?;
        if let Ok(v) = &visibility {
            tile.gpu_indirect = Some(v.ground.command().clone());
        } else {
            tile.instance_count = Some(scenery::PATCHES as u32);
        }
        let land = spawn(
            gpu,
            root,
            Arc::new(tile),
            &ground,
            Pass {
                instanced: true,
                ..Pass::default()
            },
        )?;
        let mut clump = geometry(scenery::tuft())?;
        clump.instance_count = Some(2 * 128 * 128);
        let grass = spawn(
            gpu,
            root,
            Arc::new(clump),
            &grass_program,
            Pass {
                instanced: true,
                ..Pass::default()
            },
        )?;
        let mut cluster = geometry(fir)?;
        if let Ok(v) = &visibility {
            cluster.gpu_indirect = Some(v.forest.command().clone());
        } else {
            cluster.instance_count = Some(scenery::TREE_LIMIT as u32);
        }
        let trees = spawn(
            gpu,
            root,
            Arc::new(cluster),
            &trees_program,
            Pass {
                instanced: true,
                ..Pass::default()
            },
        )?;
        let scenery::Airport {
            terminal: apron,
            lenses: lights,
            floods,
        } = scenery::airport();
        // Static tail of the frame. Subsequent writes update only the
        // clock, weather, route and moving parts, leaving the fixtures alone.
        frame
            .write(
                gpu.renderer(),
                (WORDS * 4) as u64,
                bytemuck::cast_slice(&floods),
            )
            .map_err(error)?;
        spawn(
            gpu,
            root,
            Arc::new(geometry(lights)?),
            &lenses,
            Pass {
                glass: true,
                ..Pass::default()
            },
        )?;
        // Share the existing geometry until the room seed arrives. The
        // western district gets its own culled draw with the same material.
        let apron = Arc::new(geometry(apron)?);
        let hangars = |gpu: &mut GpuApp| {
            spawn(
                gpu,
                root,
                Arc::clone(&apron),
                &terminal,
                Pass {
                    shadow: true,
                    ..Pass::default()
                },
            )
        };
        hangars(gpu)?;
        let port = hangars(gpu)?;
        for id in [port, land, trees, grass] {
            gpu.scene_mut().get_mut(id).map_err(error)?.visible = false;
        }
        let mut fleet = Vec::new();
        for variant in [Kind::Helicopter, Kind::Plane] {
            let batches = Airframe::build(variant)
                .sections
                .into_iter()
                .map(|(part, s)| Ok((part, Arc::new(geometry(s)?))))
                .collect::<Result<Vec<_>, String>>()?;
            for home in airfield::HOME
                .into_iter()
                .filter(|s| kind(s.slot) == variant)
            {
                fleet.push(Aircraft::new(gpu, home, &batches, &paint, &optics, &wake)?);
            }
        }
        fleet.sort_by_key(|v| v.slot);
        let sun = gpu.sun_node();
        let light = gpu.scene_mut().get_mut(sun).map_err(error)?;
        light.cast_shadow = true;
        light.shadow.map_size = Some(2048);
        light.shadow.extent = 29.;
        light.shadow.bias = -0.00038;
        light.shadow.normal_bias = 0.019;
        light.shadow.radius = 1.38;
        light.shadow.far = 170.;
        if let NodeKind::Light(Light::Directional {
            color, intensity, ..
        }) = &mut light.kind
        {
            *color = Color(V::new(1., 0.905, 0.79));
            *intensity = std::f64::consts::PI * 0.84;
        }
        Ok(Self {
            frame,
            forest,
            chart,
            visibility,
            sea,
            shade,
            trees,
            groves: Default::default(),
            grass,
            land,
            port,
            ready: false,
            sky,
            rain,
            fleet,
            own: None,
            destination: None,
            walker: V::ZERO,
            walking: false,
            time: 0.,
            dusk: false,
            rear: false,
            blur: true,
            evening: 0.,
            rig: Default::default(),
            paint_motion,
            shutter: shutter::Shutter::new(gpu),
            cover: camera::cover(gpu)?,
            rescue: Default::default(),
            seed: 0,
        })
    }
    pub fn build(&mut self, gpu: &mut GpuApp, seed: u32) -> Result<(), String> {
        if self.ready && self.seed == seed {
            return Ok(());
        }
        self.sea.seed(gpu, seed)?;
        let survey = scenery::survey(seed);
        let structures = scenery::structures(seed);
        if survey.trees.len() + 2 * structures.len() > scenery::TREE_LIMIT {
            return Err("airfield scenery exceeds instance capacity".into());
        }
        let port = gpu.scene_mut().get_mut(self.port).map_err(error)?;
        if let NodeKind::Mesh(mesh) = &mut port.kind {
            mesh.geometry = Arc::new(geometry(scenery::coppercross(seed))?);
        }
        self.chart.bake(gpu, &survey)?;
        gpu.scene_mut().get_mut(self.land).map_err(error)?.visible = !survey.patches.is_empty();
        if let Ok(visibility) = &mut self.visibility {
            visibility.bake(gpu, &survey)?;
        } else {
            for (id, count) in [
                (self.land, survey.patches.len()),
                (self.trees, survey.trees.len()),
            ] {
                gpu.scene_mut().get_mut(id).map_err(error)?.instance_count = Some(count as u32);
            }
        }
        let trees = survey.trees;
        if !trees.is_empty() {
            self.forest
                .write(gpu.renderer(), 0, bytemuck::cast_slice(&trees))
                .map_err(error)?;
        }
        self.forest
            .write(
                gpu.renderer(),
                (trees.len() * 16) as u64,
                bytemuck::cast_slice(&structures),
            )
            .map_err(error)?;
        self.shade
            .bake(gpu, trees.len() as u32, structures.len() as u32)?;
        self.groves = survey.groves;
        self.seed = seed;
        self.ready = true;
        Ok(())
    }

    pub(super) fn candidates(&self, geometry: &BufferGeometry) -> Option<u32> {
        let visibility = self.visibility.as_ref().ok()?;
        let command = geometry.gpu_indirect.as_ref()?;
        [&visibility.ground, &visibility.forest]
            .into_iter()
            .find(|batch| batch.command() == command)
            .map(|batch| batch.candidates())
    }

    pub(super) fn visibility_stats(&self) -> [u32; 6] {
        self.visibility.as_ref().map_or([0; 6], |v| v.stats())
    }

    pub(super) fn motion_fallback(&self) -> Option<&str> {
        self.paint_motion.as_ref().err().map(String::as_str)
    }

    pub(super) fn fallback(&self) -> Option<&str> {
        self.visibility.as_ref().err().map(String::as_str)
    }

    /// Return a nearby pilot door's heading on the first frame back
    /// on foot, including a new session resumed at a remote landing site.
    pub fn sync(&mut self, entities: &mut [Drawn], ms: f64) -> Option<f64> {
        let mut samples = [None; COUNT];
        let mut local = None;
        let mut walker = None;
        self.walker = V::ZERO;
        // The local predicted pilot may already be stepping aboard while a
        // parked report from the previous network frame is still present.
        for entity in entities.iter() {
            if entity.mine && !entity.airborne {
                walker = Some(V::new(
                    entity.x.into(),
                    entity.z.into(),
                    -f64::from(entity.y),
                ));
                self.walker = V::new(entity.vx.into(), 0., -f64::from(entity.vy));
            }
            if let Some(sample) = Sample::read(entity) {
                let id = usize::from(sample.pilot.slot) - 1;
                if entity.mine {
                    local = Some(id);
                    self.destination = entity.destination;
                }
                if samples[id].is_none() || entity.mine || (sample.occupied() && local != Some(id))
                {
                    samples[id] = Some(sample);
                }
            }
        }
        let mut door = None;
        if local.is_some() {
            self.walking = false;
        } else if let Some(at) = walker.filter(|_| !self.walking) {
            // Prefer the previous occupied pose across a snapshot that
            // hasn't published its parked replacement yet.
            let previous = self.own.map(|i| self.fleet[i].pose);
            for craft in previous.iter().chain(samples.iter().flatten()) {
                self.walking = true;
                let [forward, right] = kind(craft.pilot.slot).door();
                let tread =
                    craft.at + craft.ride().rotation * V::new(forward.into(), 0., right.into());
                if at.distance(tread) < 1.35 {
                    door = Some(f64::from(craft.pilot.yaw));
                    break;
                }
            }
        }
        if self.own != local {
            if self.rescue.snap() {
                self.rig = camera::Rig::default();
            } else {
                self.rig.transfer(local.is_some());
            }
            self.own = local;
        }
        for (v, s) in self.fleet.iter_mut().zip(samples) {
            v.follow(s, ms, self.seed);
        }
        for e in entities {
            let p = Pilot::read(e.flight);
            if p.slot > 0 {
                let hull = &self.fleet[usize::from(p.slot) - 1];
                let at = hull.pose.at;
                e.x = at.x as f32;
                e.y = -at.z as f32;
                e.z = at.y as f32;
                e.pilot = Some(hull.pose.ride());
            }
        }
        door
    }

    /// Listener state and four spatialized engines. The worklet integrates
    /// pressure, fire order and air turbulence at the actual sample rate.
    pub fn sound(&self, eye: V, right: V, first: bool) -> Vec<f32> {
        use crate::audio_layout::{
            CABIN_RAIN, ENGINE_START, ENGINE_WIDTH, FRAME_LEN, PASS_HEIGHT, SLIP, WING_LOAD,
        };
        let mut values = vec![0.; FRAME_LEN];
        let motion = self
            .own
            .map_or(self.walker, |i| self.fleet[i].pose.velocity);
        values[0] = self.own.map_or(0., |i| {
            let seat = self.fleet[i].pose;
            f32::from(first)
                * ramp(0.46, 0.69, seat.progress) as f32
                * (1. - seat.ride().door() as f32)
        });
        values[CABIN_RAIN] = airfield::Wind::rain(eye.x as f32, -eye.z as f32);
        values[1] = (motion.length() / 58.).min(1.5) as f32;
        if let Some(index) = self.own {
            let seat = self.fleet[index].pose;
            if seat.pilot.phase == Phase::Running {
                let wind =
                    airfield::Wind::at(seat.at.x as f32, -seat.at.z as f32, seat.at.y as f32);
                let flow =
                    motion - V::new(wind.east.into(), wind.up.into(), -f64::from(wind.north));
                let local = seat.ride().rotation.inverse() * flow;
                let altitude = seat.at.y - f64::from(seat.deck);
                // Slipstream over a loaded wing and ground reflections
                // change independently of the free-running motor voice.
                values[1] = (flow.length() / 58.).min(1.5) as f32;
                values[WING_LOAD] = seat.load() as f32;
                values[PASS_HEIGHT] = (1. - ramp(2., 36., altitude)) as f32;
                values[SLIP] = (local.z / 12.).clamp(-1., 1.) as f32;
            }
        }
        values[2] = if self.own.is_none() {
            self.walker.length() as f32
        } else {
            0.
        };
        for (id, hull) in self.fleet.iter().enumerate() {
            let pose = hull.pose;
            let p = pose.pilot;
            let delta = pose.at - eye;
            let ray = delta.normalize_or_zero();
            let altitude = pose.at.y - f64::from(pose.deck);
            let index = ENGINE_START + id * ENGINE_WIDTH;
            values[index..index + ENGINE_WIDTH].copy_from_slice(&[
                pose.rpm() as f32,
                f32::from(p.power) / f32::from(airfield::FULL),
                delta.length() as f32,
                right.dot(ray) as f32,
                (pose.velocity - motion).dot(ray) as f32,
                p.phase as u8 as f32,
                pose.ride().door() as f32,
                f32::from(altitude < 0.09),
                pose.velocity() as f32,
                f32::from(self.own == Some(id)),
                pose.progress as f32,
                altitude.max(0.) as f32,
                pose.velocity.y as f32,
                f32::from(p.systems.drive) / f32::from(airfield::FULL),
                f32::from(p.systems.stall) / 127.,
                f32::from(p.systems.impact) / f32::from(airfield::FULL),
            ]);
        }
        values
    }

    fn draw(&mut self, gpu: &mut GpuApp, view: camera::View, ms: f64) -> Result<(), String> {
        let dt = ms.clamp(0., 100.) * 0.001;
        self.time = (self.time + dt) % 7200.;
        self.sea.advance(gpu, dt as f32, view.reduced)?;
        let (focus, eye, cockpit) =
            self.rig
                .apply(gpu, self.seed, view, &self.fleet, self.own, dt)?;
        let wreck = self
            .own
            .map(|i| self.fleet[i].pose.pilot)
            .filter(|p| p.phase == Phase::Wreck)
            .map(|p| p.ticks);
        let alpha = self.rescue.update(wreck, dt);
        let cover = gpu.scene_mut().get_mut(self.cover).map_err(error)?;
        cover.visible = alpha > 0.;
        if cover.visible {
            if let NodeKind::Mesh(mesh) = &mut cover.kind {
                Arc::make_mut(&mut mesh.materials[0])
                    .properties_mut()
                    .opacity = alpha;
            }
        }
        // Keep the lunar key aligned with the sun. The ridgeline and
        // paged canopy projections then remain valid at both times of day.
        let target = f64::from(self.dusk);
        if view.reduced && self.evening != target {
            gpu.reset_temporal();
        }
        self.evening = if view.reduced {
            target
        } else {
            self.evening + (target - self.evening).clamp(-dt, dt)
        };
        let dusk = ramp(0., 1., self.evening);
        let fill = gpu.hemi_node();
        if let NodeKind::Light(Light::Hemisphere { sky, intensity, .. }) =
            &mut gpu.scene_mut().get_mut(fill).map_err(error)?.kind
        {
            *sky = Color(V::splat(1.).lerp(V::new(0.52, 0.61, 1.), dusk));
            *intensity = 0.65 - 0.42 * dusk;
        }
        let sun = gpu.sun_node();
        let light = gpu.scene_mut().get_mut(sun).map_err(error)?;
        // Keep a fixed grid in the plane of the shadow map to avoid crawl.
        let center = (focus * 12.).round() / 12.;
        light.position = center + V::new(-56., 38., 39.);
        if let NodeKind::Light(Light::Directional {
            target,
            color,
            intensity,
            ..
        }) = &mut light.kind
        {
            *target = center;
            *color = Color(V::new(1., 0.905, 0.79).lerp(V::new(0.56, 0.73, 1.), dusk));
            *intensity = std::f64::consts::PI * (0.84 - 0.62 * dusk);
        }
        gpu.scene_mut().get_mut(self.sky).map_err(error)?.position = eye;
        let ground = islands::terrain(self.seed, eye.x as f32, -eye.z as f32);
        gpu.scene_mut().get_mut(self.grass).map_err(error)?.visible =
            self.ready && eye.y < f64::from(ground.max(islands::SEA)) + 38.;
        gpu.scene_mut().get_mut(self.port).map_err(error)?.visible =
            self.ready && eye.x < f64::from(islands::west::MARKET[0]) + 5300.;
        let mut words = [0f32; WORDS];
        let range = self.groves.visible(eye.x as f32);
        let canopy = gpu.scene_mut().get_mut(self.trees).map_err(error)?;
        canopy.visible = !range.is_empty();
        // The GPU compacts the selected longitude interval down to element
        // zero. Only the direct path indexes the original tree table.
        if self.visibility.is_err() {
            canopy.instance_count = Some(range.len() as u32);
            words[10] = range.start as f32;
        }
        let rain = airfield::Wind::rain(eye.x as f32, -eye.z as f32);
        words[11] = rain;
        // Light multipliers live in display space like the aviation
        // swatches. Preserve their exact values at noon.
        let fill = V::splat(1.).lerp(V::new(0.222, 0.317, 0.487), dusk);
        words[12..16].copy_from_slice(&[dusk as f32, fill.x as f32, fill.y as f32, fill.z as f32]);
        words[16..HEADER].copy_from_slice(airfield::Wind::SHOWERS.as_flattened());
        gpu.scene_mut().get_mut(self.rain).map_err(error)?.visible =
            self.ready && rain > 0.001 && !view.reduced;
        words[..4].copy_from_slice(&[
            self.time as f32,
            f32::from(view.reduced),
            self.own.map_or(0., |i| (i + 1) as f32),
            f32::from(cockpit),
        ]);
        if let Some(id) = self.own {
            let pose = self.fleet[id].pose;
            let waypoint = self.destination.unwrap_or_else(|| {
                if pose.ride().kind() == Kind::Helicopter {
                    let [x, y, z] = islands::RIDGE;
                    [x, y, z, 0.]
                } else {
                    let [lo, _, hi, _] = islands::EAST;
                    [(lo + hi) * 0.5, 0., islands::EAST_HEIGHT, (hi - lo) * 0.5]
                }
            });
            words[4..8].copy_from_slice(&waypoint);
            words[8] = pose.velocity.x as f32;
            words[9] = -pose.velocity.z as f32;
        }
        let (states, trails) = words.split_at_mut(HISTORY);
        for (v, info) in self
            .fleet
            .iter_mut()
            .zip(states[HEADER..].as_chunks_mut::<AIRFRAME>().0)
        {
            v.animate(gpu, eye, dt, info, trails, view.reduced)?;
            if matches!(self.paint_motion, Ok(true)) {
                v.save_motion(gpu, info, self.time as f32, view.reduced)?;
            }
        }
        self.frame
            .write(gpu.renderer(), 0, bytemuck::cast_slice(&words))
            .map_err(error)?;
        Ok(())
    }
}

impl Inner {
    /// The step is starboard. Looking back toward the cabin keeps the
    /// pursuit camera on that same side after a turn in flight. Keep a
    /// player's old bearing if the cabin is already in front of them.
    pub(super) fn face_pilot_door(&mut self, yaw: f64) {
        let current = if self.first_person {
            self.look_yaw - FRAC_PI_2
        } else {
            self.orbit_yaw
        };
        let away = (current - yaw).cos() < 0.79;
        self.orbit_yaw = if away { yaw + 0.11 } else { current };
        self.look_yaw = self.orbit_yaw + FRAC_PI_2;
        self.look_pitch = 0.;
        self.orbit_pitch = self.orbit_pitch.clamp(0.138, 0.19);
        self.distance = self.distance.clamp(5.35, 7.5);
        self.orbit_pending = V::ZERO;
    }

    pub(super) fn draw_airfield(&mut self, ms: f64) -> Result<(), String> {
        let Some(field) = &mut self.airfield else {
            return Ok(());
        };
        let view = camera::View {
            follow: self.follow,
            orbit: self.orbit_yaw,
            pitch: self.orbit_pitch,
            distance: self.distance,
            first: self.first_person,
            rear: field.rear && field.own.is_some(),
            blur: field.blur,
            look: self.look_yaw,
            tilt: self.look_pitch,
            reduced: self.clock.reduced,
        };
        field.draw(&mut self.gpu, view, ms)?;
        let camera = clip::View::new(&self.gpu)?;
        if let Ok(visibility) = &mut field.visibility {
            visibility.draw(
                &self.gpu,
                &camera,
                self.geometry_tier,
                self.lod,
                field.groves.visible(camera.eye.x as f32),
            )?;
        }
        let seat = field.own.map(|id| field.fleet[id].pose);
        field
            .shutter
            .present(&mut self.gpu, &camera, seat, view, ms)?;
        self.record_presentation(camera.projection);
        Ok(())
    }
}
