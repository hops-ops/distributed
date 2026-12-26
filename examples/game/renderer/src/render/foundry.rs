//! Resident smithy visual. The workshop phase, heat and liquid fraction
//! come from the room authority. Static meshes are uploaded once; all
//! tools, flame layers, particles and launched hardware move by transforms.
use super::*;
use distributed_game_three::three_rs_wasm::material::MeshStandardMaterial;
use distributed_game_world::{
    architecture::{
        foundry::{self, Casting, ANVIL, CRUCIBLE, FURNACE_MOUTH, MOLD, ROCKET},
        Mesh as WorldMesh, Region,
    },
    combustion::{hammer_beat, sample_thermal_color, ThermalMaterial},
};
use game_sim::mobpit::living::Workshop;

const STREAM_SEGMENTS: usize = 8;
const SPARKS: usize = 14;
const SMOKE: usize = 9;

pub(super) struct Foundry {
    pub(super) foundation: Object3D,
    crucible: Object3D,
    liquid: Object3D,
    billet: Object3D,
    hammer: Object3D,
    electrode: Object3D,
    rocket: Object3D,
    fins: Object3D,
    seam: Object3D,
    furnace: Object3D,
    stream: Vec<Object3D>,
    plume: Object3D,
    sparks: Vec<Object3D>,
    smoke: Vec<Object3D>,
    lamp: Object3D,
    thermal: Vec<Arc<Material>>,
    seed: u32,
    stage: u8,
    elapsed: f64,
    heat: f64,
    liquid_fraction: f64,
}

fn vector(p: [f32; 3]) -> Vector3 {
    Vector3::new(f64::from(p[0]), f64::from(p[1]), f64::from(p[2]))
}

fn region(biome: u8) -> Region {
    match biome {
        0 => Region::Highlands,
        1 => Region::Steppe,
        2 => Region::Forest,
        _ => Region::Meadow,
    }
}

fn lit(roughness: f64, metalness: f64) -> Arc<Material> {
    let mut mat = MeshStandardMaterial::default();
    mat.properties.vertex_colors = true;
    mat.properties.side = Side::Double;
    mat.roughness = roughness;
    mat.metalness = metalness;
    mat.energy_conservation = true;
    Arc::new(Material::Standard(mat))
}

fn glow(opacity: f64) -> Arc<Material> {
    let mut mat = MeshBasicMaterial::default();
    mat.properties.vertex_colors = true;
    mat.properties.side = Side::Double;
    mat.properties.transparent = opacity < 1.;
    mat.properties.opacity = opacity;
    mat.properties.depth_write = opacity >= 1.;
    mat.properties.force_single_pass = true;
    Arc::new(Material::Basic(mat))
}

fn thermal_palette() -> Vec<Arc<Material>> {
    (0..=12)
        .map(|i| {
            let heat = i as f64 / 12.;
            let [r, g, b] =
                sample_thermal_color(ThermalMaterial::Steel, heat, 0.).unwrap_or([0.5; 3]);
            let color = Color::linear(r, g, b);
            let mut mat = MeshStandardMaterial::default();
            mat.properties.color = color;
            mat.properties.side = Side::Double;
            mat.roughness = 0.48;
            mat.metalness = 0.64;
            mat.emissive = Color::linear(
                r * heat.powi(3) * 1.2,
                g * heat.powi(3) * 0.7,
                b * heat.powi(3) * 0.5,
            );
            Arc::new(Material::Standard(mat))
        })
        .collect()
}

pub(super) fn geometry(mesh: WorldMesh) -> Result<Arc<BufferGeometry>, String> {
    let uv = crate::architecture::facade_uv(&mesh);
    let mut g = mesh_from(mesh.positions, uv, mesh.indices)?;
    set_colors(&mut g, mesh.colors)?;
    Ok(Arc::new(g))
}

fn structure_geometry(mesh: WorldMesh, biome: u8) -> Result<Arc<BufferGeometry>, String> {
    let uv = crate::architecture::facade_uv(&mesh);
    let tags = crate::architecture::finish_codes(&mesh, biome, &[]);
    let n = mesh.materials.len();
    let mut g = mesh_from(mesh.positions, uv, mesh.indices)?;
    set_layer_colors(&mut g, &mesh.colors, tags)?;
    for attribute in ["uv1", "uv2"] {
        g.set_attribute(
            attribute,
            Attribute::F32(
                BufferAttribute::new(vec![0.; n * 2], 2, false).map_err(|e| e.to_string())?,
            ),
        );
    }
    Ok(Arc::new(g))
}

/// Wrap the local density field in a small closed proxy whose visible
/// fragment integrates the volume behind its entry point.
pub(super) fn volume_proxy(low: [f32; 3], high: [f32; 3]) -> Result<Arc<BufferGeometry>, String> {
    let mut mesh = WorldMesh::default();
    let ring = |y| {
        [
            [high[0], y, high[2]],
            [low[0], y, high[2]],
            [low[0], y, low[2]],
            [high[0], y, low[2]],
        ]
    };
    let bottom = ring(low[1]);
    let top = ring(high[1]);
    mesh.join(&bottom, &top, [1.; 3]);
    mesh.top(&top, [1.; 3]);
    mesh.face(&bottom, [1.; 3]);
    geometry(mesh)
}

/// One optical program per device. The plume and smoke integrate a
/// local-space density field on the GPU, independent of camera direction.
pub(super) struct FoundryFx {
    flame: Arc<Material>,
    plume: Arc<Material>,
    smoke: Arc<Material>,
}
impl FoundryFx {
    pub async fn new(gpu: &GpuApp) -> Result<Self, String> {
        let shader = Arc::new(
            ShaderProgram::new(gpu.renderer(), include_str!("foundry-volume.wgsl"), &[])
                .await
                .map_err(|e| e.to_string())?,
        );
        let volume = |mode: f32| {
            let mut mat = MeshBasicMaterial::default();
            mat.properties.side = Side::Double;
            mat.properties.force_single_pass = true;
            mat.properties.transparent = true;
            mat.properties.depth_write = false;
            mat.properties.vertex_program = Some(Arc::clone(&shader));
            mat.properties.vertex_uniforms[0][0] = mode;
            Arc::new(Material::Basic(mat))
        };
        Ok(Self {
            flame: volume(2.),
            plume: volume(0.),
            smoke: volume(1.),
        })
    }
}

fn spawn(
    gpu: &mut GpuApp,
    parent: Object3D,
    mesh: Arc<BufferGeometry>,
    mat: Arc<Material>,
    visible: bool,
    shadow: bool,
    order: i32,
) -> Result<Object3D, String> {
    let node = gpu
        .spawn_with_material(parent, mesh, mat, Default::default())
        .map_err(|e| e.to_string())?;
    let item = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
    item.visible = visible;
    item.cast_shadow = shadow;
    item.receive_shadow = shadow;
    item.render_order = order;
    Ok(node)
}

fn group(gpu: &mut GpuApp, parent: Object3D, p: Vector3) -> Result<Object3D, String> {
    let node = gpu.insert_group();
    gpu.scene_mut()
        .add(parent, node)
        .map_err(|e| e.to_string())?;
    gpu.scene_mut()
        .get_mut(node)
        .map_err(|e| e.to_string())?
        .position = p;
    Ok(node)
}

fn pose(
    gpu: &mut GpuApp,
    node: Object3D,
    p: Vector3,
    scale: Vector3,
    rotation: Quaternion,
    visible: bool,
) -> Result<(), String> {
    let item = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
    item.position = p;
    item.scale = scale;
    item.quaternion = rotation;
    item.visible = visible;
    Ok(())
}

fn simple(
    gpu: &mut GpuApp,
    node: Object3D,
    p: Vector3,
    scale: Vector3,
    visible: bool,
) -> Result<(), String> {
    pose(gpu, node, p, scale, Quaternion::IDENTITY, visible)
}

fn smooth(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn rocket_position(t: f64) -> Vector3 {
    let flight = (t - 0.62).max(0.);
    vector(ROCKET)
        + Vector3::new(
            0.045 * flight * flight,
            0.82 * flight + 1.15 * flight * flight,
            0.09 * flight * flight,
        )
}

impl Foundry {
    pub fn new(
        gpu: &mut GpuApp,
        parent: Object3D,
        room: &RoomChunk,
        masonry: Arc<Material>,
        fx: &FoundryFx,
    ) -> Result<Option<Self>, String> {
        let Some([x, z]) = room.living.sites.smithy else {
            return Ok(None);
        };
        let ctx = &room.context;
        let layout = &room.layout;
        let terrain = &room.terrain;
        let height = terrain.surface(x, z).map_or(0., |p| p.0);
        let seed = game_sim::grid::mix(ctx.seed, 14004, ctx.x, ctx.y);
        let root = group(
            gpu,
            parent,
            Vector3::new(f64::from(x), f64::from(height), f64::from(z)),
        )?;
        let item = gpu.scene_mut().get_mut(root).map_err(|e| e.to_string())?;
        item.name = "Surveyed smithy".into();
        item.quaternion = Quaternion::from_rotation_y(
            f64::from(-x).atan2(f64::from(-z)) + f64::from(game_sim::grid::unit(seed) - 0.5) * 0.35,
        );
        let assets = foundry::foundry_assets(region(layout.biome), seed);
        let metal = lit(0.46, 0.38);
        let light = glow(1.);
        let thermal = thermal_palette();
        let foundation = spawn(
            gpu,
            root,
            structure_geometry(assets.foundation, layout.biome)?,
            masonry,
            true,
            true,
            0,
        )?;
        let crucible = group(gpu, root, vector(CRUCIBLE))?;
        spawn(
            gpu,
            crucible,
            geometry(assets.crucible)?,
            Arc::clone(&metal),
            true,
            true,
            0,
        )?;
        let liquid = spawn(
            gpu,
            crucible,
            geometry(assets.liquid)?,
            Arc::clone(&light),
            false,
            false,
            4,
        )?;
        let billet = spawn(
            gpu,
            root,
            geometry(assets.billet)?,
            Arc::clone(&thermal[0]),
            false,
            true,
            0,
        )?;
        let hammer = spawn(
            gpu,
            root,
            geometry(assets.hammer)?,
            Arc::clone(&metal),
            true,
            true,
            0,
        )?;
        let electrode = spawn(
            gpu,
            root,
            geometry(assets.electrode)?,
            Arc::clone(&metal),
            false,
            true,
            0,
        )?;
        let rocket = group(gpu, root, vector(ROCKET))?;
        spawn(
            gpu,
            rocket,
            geometry(assets.rocket)?,
            Arc::clone(&metal),
            true,
            true,
            0,
        )?;
        let fins = spawn(
            gpu,
            rocket,
            geometry(assets.fins)?,
            Arc::clone(&metal),
            false,
            true,
            0,
        )?;
        let seam = spawn(
            gpu,
            rocket,
            geometry(assets.seam)?,
            Arc::clone(&light),
            false,
            false,
            4,
        )?;
        let furnace = spawn(
            gpu,
            root,
            volume_proxy([-0.20, -0.02, -0.20], [0.20, 0.52, 0.20])?,
            Arc::clone(&fx.flame),
            false,
            false,
            4,
        )?;
        let stream_geometry = geometry(assets.stream)?;
        let mut stream = Vec::with_capacity(STREAM_SEGMENTS);
        for _ in 0..STREAM_SEGMENTS {
            stream.push(spawn(
                gpu,
                root,
                Arc::clone(&stream_geometry),
                Arc::clone(&light),
                false,
                false,
                4,
            )?);
        }
        let plume = spawn(
            gpu,
            rocket,
            volume_proxy([-0.36, -2.20, -0.36], [0.36, 0.035, 0.36])?,
            Arc::clone(&fx.plume),
            false,
            false,
            4,
        )?;
        let spark_geometry = geometry(assets.spark)?;
        let mut sparks = Vec::with_capacity(SPARKS);
        for _ in 0..SPARKS {
            sparks.push(spawn(
                gpu,
                root,
                Arc::clone(&spark_geometry),
                Arc::clone(&light),
                false,
                false,
                5,
            )?);
        }
        let smoke_geometry = volume_proxy([-0.39; 3], [0.39; 3])?;
        let mut smoke = Vec::with_capacity(SMOKE);
        for _ in 0..SMOKE {
            smoke.push(spawn(
                gpu,
                root,
                Arc::clone(&smoke_geometry),
                Arc::clone(&fx.smoke),
                false,
                false,
                3,
            )?);
        }
        let lamp = gpu.scene_mut().insert(NodeKind::Light(Light::Point {
            color: palette(0xffa33c),
            intensity: 0.,
            distance: 3.5,
            decay: 2.,
        }));
        gpu.scene_mut().add(root, lamp).map_err(|e| e.to_string())?;
        let mut foundry = Self {
            foundation,
            crucible,
            liquid,
            billet,
            hammer,
            electrode,
            rocket,
            fins,
            seam,
            furnace,
            stream,
            plume,
            sparks,
            smoke,
            lamp,
            thermal,
            seed,
            stage: u8::MAX,
            elapsed: 0.,
            heat: 0.,
            liquid_fraction: 0.,
        };
        foundry.update(gpu, Workshop::default(), 0.)?;
        Ok(Some(foundry))
    }

    /// The acoustic frame observes the same smoothed authority clock as
    /// the visible hammer and rocket. No extra work in the render loop.
    pub(super) fn sound_state(&self) -> (Workshop, f32) {
        (
            Workshop {
                stage: self.stage,
                elapsed: self.elapsed as f32,
                heat: self.heat as f32,
                liquid: self.liquid_fraction as f32,
            },
            if self.stage == 5 {
                rocket_position(self.elapsed).y as f32
            } else {
                0.82
            },
        )
    }

    /// Smooth the authority's quantized phase clock over ordinary snapshots.
    /// The visible phase never runs ahead of the server by more than one
    /// short interpolation interval.
    pub fn update(&mut self, gpu: &mut GpuApp, workshop: Workshop, dt: f32) -> Result<(), String> {
        let stage = workshop.stage.min(5);
        if stage == 0 && self.stage == 0 {
            return Ok(());
        }
        let dt = f64::from(dt.clamp(0., 0.1));
        let time = f64::from(workshop.elapsed.max(0.));
        if stage != self.stage {
            self.stage = stage;
            self.elapsed = time;
        } else {
            self.elapsed = (self.elapsed + dt).max(time).min(time + 0.65);
        }
        let t = self.elapsed;
        let heat = f64::from(workshop.heat.clamp(0., 1.));
        let liquid = f64::from(workshop.liquid.clamp(0., 1.));
        if stage == 0 {
            self.heat = 0.;
            self.liquid_fraction = 0.;
        } else {
            self.heat += (heat - self.heat) * (dt * 6.).clamp(0., 1.);
            self.liquid_fraction += (liquid - self.liquid_fraction) * (dt * 6.).clamp(0., 1.);
        }
        let active = stage > 0 && stage < 5;
        let cast = Casting::at(
            if stage == 2 { t } else { 0. },
            f64::from(Workshop::POUR_SECONDS),
        );
        // Set the lip short of the mold's near edge at maximum tilt. It
        // lowers with the crucible while gravity carries the stream forward.
        let crucible = Vector3::from_array(cast.crucible());
        let tilt = Quaternion::from_rotation_x(cast.tilt);
        pose(gpu, self.crucible, crucible, Vector3::ONE, tilt, true)?;
        let (pool_radius, pool_height) = cast.pool();
        let index = (self.heat * 12.).round() as usize;
        let pool_visible = (stage == 1 || stage == 2) && cast.retained > 0.015;
        let liquid_motion = self.liquid_fraction * (11. * t).sin() * 0.035;
        pose(
            gpu,
            self.liquid,
            Vector3::new(
                0.,
                pool_height,
                0.06 * cast.tilt.sin() * (1. - cast.retained),
            ),
            Vector3::new(
                pool_radius,
                0.55 + 0.28 * self.liquid_fraction + liquid_motion,
                pool_radius,
            ),
            tilt.inverse(),
            pool_visible,
        )?;
        if pool_visible {
            // The ingot starts cold and dark, becomes incandescent as it
            // melts, then drains independently of the thermal liquid fraction.
            if let NodeKind::Mesh(mesh) = &mut gpu
                .scene_mut()
                .get_mut(self.liquid)
                .map_err(|e| e.to_string())?
                .kind
            {
                mesh.materials[0] = Arc::clone(&self.thermal[index.min(12)]);
            }
        }
        let fill = if stage == 2 { cast.delivered } else { 1. };
        let forging = stage == 3 && t < f64::from(Workshop::FORGE_SECONDS);
        let beat = hammer_beat(t.min(f64::from(Workshop::FORGE_SECONDS)));
        let flatten = if stage == 3 {
            0.32 * (1. - (-beat.hits.max(0) as f64 * 0.4).exp())
        } else {
            0.
        };
        let billet = if stage == 3 {
            vector(ANVIL) + Vector3::new(0., 0.01, 0.)
        } else {
            vector(MOLD) + Vector3::new(0., 0.016, 0.)
        };
        simple(
            gpu,
            self.billet,
            billet,
            Vector3::new(
                if stage == 2 { 0.98 } else { 1. + flatten * 0.5 },
                if stage == 2 { fill } else { 1. - flatten },
                if stage == 2 { 0.98 } else { 1. },
            ),
            (stage == 2 && fill > 0.02) || stage == 3,
        )?;
        if let NodeKind::Mesh(mesh) = &mut gpu
            .scene_mut()
            .get_mut(self.billet)
            .map_err(|e| e.to_string())?
            .kind
        {
            mesh.materials[0] = Arc::clone(&self.thermal[index.min(12)]);
        }
        let hammer = vector(ANVIL)
            + Vector3::new(
                if forging { beat.x } else { 0.02 },
                if forging { 0.072 + beat.height } else { 0.035 },
                0.,
            );
        pose(
            gpu,
            self.hammer,
            hammer,
            Vector3::ONE,
            Quaternion::from_rotation_z(if forging { beat.lean * 0.46 } else { 0. }),
            stage <= 3,
        )?;

        let welding = stage == 4;
        let weld_progress = (t / f64::from(Workshop::WELD_SECONDS)).clamp(0., 1.);
        let welding_active = welding && weld_progress < 1.;
        let contact = vector(ROCKET) + Vector3::new(0., 0.48 + weld_progress * 0.47, 0.159);
        pose(
            gpu,
            self.electrode,
            contact,
            Vector3::ONE,
            Quaternion::from_rotation_arc(Vector3::Y, Vector3::new(0.28, 0.72, 0.64).normalize()),
            welding_active,
        )?;
        simple(
            gpu,
            self.seam,
            Vector3::new(0., 0.48, 0.155),
            Vector3::new(
                1.,
                if stage == 5 {
                    1.
                } else {
                    weld_progress.max(0.03)
                },
                1.,
            ),
            stage == 5 || (welding && weld_progress > 0.02),
        )?;
        simple(gpu, self.fins, Vector3::ZERO, Vector3::ONE, stage >= 4)?;

        let launching = stage == 5;
        let rocket = if launching {
            rocket_position(t)
        } else {
            vector(ROCKET)
        };
        pose(
            gpu,
            self.rocket,
            rocket,
            Vector3::ONE,
            Quaternion::from_rotation_z(if launching { -0.025 * t.min(5.) } else { 0. }),
            !launching || t < 8.5,
        )?;
        let flutter = (t * 42.).sin();
        let width = 1. + flutter * 0.12;
        let length = (0.30 + smooth(0., 0.70, t) * 1.08) * (1.12 + flutter * 0.10);
        pose(
            gpu,
            self.plume,
            Vector3::new(0., 0.018, 0.),
            Vector3::new(width, length, width),
            Quaternion::from_rotation_y(t * 2.),
            launching && t < 8.0,
        )?;
        // A persistent 3D exhaust trail, positioned at historical nozzle
        // locations instead of billboarding a cloud onto the current rocket.
        for (i, &node) in self.smoke.iter().enumerate() {
            let age = (t + i as f64 * 0.173).rem_euclid(1.8);
            let emit = t - age;
            let angle = i as f64 * 2.399;
            let p = rocket_position(emit.max(0.))
                + Vector3::new(
                    angle.cos() * age * 0.48,
                    (-0.6 - age * 0.75).max(-rocket_position(emit.max(0.)).y + 0.16),
                    angle.sin() * age * 0.45,
                );
            let scale = 0.56 + age * 0.93;
            simple(
                gpu,
                node,
                p,
                Vector3::splat(scale),
                launching && emit > 0. && emit < 7.8,
            )?;
        }

        let flicker = 0.87 + 0.13 * (t * 20.).sin() + 0.07 * (t * 43.).sin();
        let fire_scale = (0.48 + self.heat * 0.78) * flicker;
        simple(
            gpu,
            self.furnace,
            vector(FURNACE_MOUTH),
            Vector3::new(0.9, fire_scale, 0.9),
            active,
        )?;
        let stream_start = Vector3::from_array(cast.spout());
        let stream_end = Vector3::from_array(cast.mold_contact());
        let flowing = stage == 2 && cast.flow > 0.014;
        for (i, &node) in self.stream.iter().enumerate() {
            if !flowing {
                gpu.scene_mut()
                    .get_mut(node)
                    .map_err(|e| e.to_string())?
                    .visible = false;
                continue;
            }
            let u0 = i as f64 / STREAM_SEGMENTS as f64;
            let u1 = (i + 1) as f64 / STREAM_SEGMENTS as f64;
            let start = Vector3::from_array(Casting::arc(
                stream_start.to_array(),
                stream_end.to_array(),
                u0,
            ));
            let end = Vector3::from_array(Casting::arc(
                stream_start.to_array(),
                stream_end.to_array(),
                u1,
            ));
            let delta = end - start;
            let ripple = 1. + 0.11 * (t * 25. - u0 * 7.).sin();
            let width = (cast.flow.sqrt() * (1. - 0.27 * u0) * ripple).max(0.11);
            pose(
                gpu,
                node,
                start,
                Vector3::new(
                    width,
                    delta.length() * if i + 1 == STREAM_SEGMENTS { 1. } else { 1.055 },
                    width,
                ),
                Quaternion::from_rotation_arc(Vector3::Y, delta.normalize_or_zero()),
                true,
            )?;
        }

        let age = (t - beat.time).max(0.);
        let forge = forging;
        let spark_origin = if forge {
            vector(ANVIL) + Vector3::new(beat.contact, 0.065, 0.)
        } else if flowing {
            stream_end
        } else {
            contact
        };
        for (i, &node) in self.sparks.iter().enumerate() {
            let key = game_sim::grid::hash32(self.seed ^ (i as u32).wrapping_mul(0x9e37_79b9));
            let angle = std::f64::consts::TAU * f64::from(game_sim::grid::unit(key));
            let random = f64::from(game_sim::grid::unit(game_sim::grid::hash32(key)));
            let speed = if flowing {
                0.12 + random * 0.54
            } else {
                0.5 + random * 1.8
            };
            let age = if forge {
                age
            } else {
                (t + i as f64 * 0.031).rem_euclid(0.36)
            };
            let vy = if flowing {
                0.44 + speed * 0.52
            } else {
                1.2 + speed * 0.45
            };
            let velocity = Vector3::new(angle.cos() * speed, vy - 4.6 * age, angle.sin() * speed);
            let p = spark_origin
                + Vector3::new(
                    velocity.x * age,
                    vy * age - 2.3 * age * age,
                    velocity.z * age,
                );
            pose(
                gpu,
                node,
                p,
                Vector3::new(0.72, 0.14 + speed * 0.085, 0.72) * if flowing { 0.54 } else { 1. },
                Quaternion::from_rotation_arc(Vector3::Y, velocity.normalize_or_zero()),
                ((forge || welding) && age < 0.42 && (!welding || weld_progress < 1.))
                    || (flowing && age < vy / 2.3 && random < 0.28 + 0.55 * cast.flow),
            )?;
        }

        let lamp = gpu
            .scene_mut()
            .get_mut(self.lamp)
            .map_err(|e| e.to_string())?;
        let (position, color, intensity) = if launching {
            (rocket, palette(0xffa74e), if t < 3.5 { 4. } else { 0. })
        } else if welding_active {
            (contact, palette(0xb9e9ff), 1.6 * flicker)
        } else if flowing {
            (
                stream_end,
                palette(0xffba56),
                (0.4 + cast.flow * 1.8) * flicker,
            )
        } else {
            (
                vector(FURNACE_MOUTH),
                palette(0xff9b36),
                if active { 0.36 + 1.8 * self.heat } else { 0. },
            )
        };
        lamp.position = position;
        lamp.visible = intensity > 0.;
        lamp.kind = NodeKind::Light(Light::Point {
            color,
            intensity,
            distance: 4.4,
            decay: 2.,
        });
        Ok(())
    }
}
