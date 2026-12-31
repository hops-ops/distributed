//! Dynamic hearths share one advected RG fuel volume per device. A bounded
//! pool of point lights follows the closest sources, independently of how
//! many distant rooms the client has streamed.
use super::*;
use distributed_game_three::cluster::LocalLight;
use distributed_game_world::combustion::{
    FireControls, FirePreset, FireSource, FuelField, PaletteId, Quality,
};
use distributed_game_world::variation;

const SLICES: usize = 12;
const LAMPS: usize = 4;
const SEED: u32 = 40913;
const RADIUS: f64 = 11.;
/// The same for a fire in a bowl, whose rim keeps its light off what is below
/// (`over_rim` in sunlight.wgsl, which knows it by this).
const REACH: f64 = 14.;
const UPDATE: f64 = 1. / 30.;

#[derive(Clone, Copy)]
pub(super) struct Emitter {
    pub id: u32,
    pub at: Vector3,
    pub distance: f64,
    pub intensity: f64,
    pub wind: f32,
    pub drive: Option<f32>,
    /// Color of a light that is not a flame.
    pub tint: Option<Color>,
    pub bowl: bool,
}

/// A steady light that borrows a lamp from the hearths' pool, in room
/// coordinates. The nearest lights can use native point slots.
pub(super) struct Beacon {
    pub at: [f32; 3],
    pub tint: Color,
    pub power: f64,
}

impl Beacon {
    pub fn hollow(
        ctx: &PitRoomContext,
        layout: &PitRoomLayout,
        terrain: &RoomTerrain,
    ) -> Option<Self> {
        let heart = &layout.obstacles[game_sim::mobpit::wonders::crystal_hollow(ctx, layout)?];
        let ground = terrain.surface(heart.x, heart.y).map_or(0., |p| p.0);
        Some(Self {
            at: [heart.x, ground + 5.6, heart.y],
            tint: palette(0x5fc8ff),
            // Underground it is the only light for most of the floor.
            power: if layout.pattern == game_sim::mobpit::CAVERN {
                44.
            } else {
                3.4
            },
        })
    }
}

/// The middle of what burns, by x, up and y, and how far it reaches.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct FireBowl {
    pub origin: [f32; 3],
    pub radius: f32,
    /// Whether it has a rim, and does not burn on a hearth or in a basket.
    pub rim: bool,
}

#[derive(Default)]
pub(super) struct Hearths {
    pub bowls: Vec<FireBowl>,
    pub flames: Option<Object3D>,
}

impl Hearths {
    pub fn kindled(
        gpu: &mut GpuApp,
        parent: Object3D,
        ctx: &PitRoomContext,
        bowls: Vec<FireBowl>,
        material: &Arc<Material>,
    ) -> Result<Self, String> {
        if bowls.is_empty() {
            return Ok(Self::default());
        }
        let geom = Arc::new(geometry(ctx, &bowls)?);
        let fire = gpu
            .spawn_with_material(parent, geom, Arc::clone(material), Default::default())
            .map_err(|e| e.to_string())?;
        let node = gpu.scene_mut().get_mut(fire).map_err(|e| e.to_string())?;
        node.render_order = 3;
        node.frustum_culled = false;
        Ok(Self {
            bowls,
            flames: Some(fire),
        })
    }
}

pub(super) struct Flames {
    pub material: Arc<Material>,
    pub source: FireSource,
    palette: Option<PaletteId>,
    params: GpuBuffer,
    fuel: FuelField,
    field: GpuBuffer,
    next: f64,
    lamps: [Object3D; LAMPS],
    pub emitters: Vec<Emitter>,
    candidates: Vec<Emitter>,
    /// Unculled and at full strength, for gathering indirect illumination.
    pub sources: Vec<LocalLight>,
    native: [f32; LAMPS],
}

fn key(ctx: &PitRoomContext, index: usize) -> u32 {
    game_sim::grid::mix(ctx.seed, 3601 + index as u32, ctx.x, ctx.y)
}

fn geometry(ctx: &PitRoomContext, hearths: &[FireBowl]) -> Result<BufferGeometry, String> {
    if hearths.len() > 16 {
        return Err("fire batch exceeds material weather slots".into());
    }
    // Back-to-front, so an opaque rim or log can occlude individual layers.
    // One halo and one particle quad surround each stack of volume slices, and the
    // embers lie below it.
    let mut anchors = Vec::with_capacity(hearths.len() * (SLICES + 3));
    let mut colors = Vec::with_capacity(anchors.capacity() * 12);
    for (
        i,
        &FireBowl {
            origin: center,
            radius,
            ..
        },
    ) in hearths.iter().enumerate()
    {
        let phase = game_sim::grid::unit(variation(key(ctx, i)));
        let mut layer = |depth: f32, part: f32| {
            anchors.push(center);
            for _ in 0..4 {
                colors.extend([
                    phase * 0.85 + part * 2. + 0.05,
                    depth,
                    (radius * 1.78 + 0.34).min(2.2),
                ]);
            }
        };
        layer(0., 0.);
        layer(0., 1.5);
        for k in 0..SLICES {
            layer((k as f32 + 0.5) / SLICES as f32, 0.5);
        }
        layer(1., 1.);
    }
    let mut mesh = environment::cards(anchors)?;
    let sites = (0..hearths.len())
        .flat_map(|i| std::iter::repeat_n([i as f32, 0.], (SLICES + 3) * 4))
        .flatten()
        .collect();
    mesh.set_attribute(
        "uv1",
        Attribute::F32(BufferAttribute::new(sites, 2, false).map_err(|e| e.to_string())?),
    );
    mesh.set_attribute(
        "normal",
        Attribute::F32(BufferAttribute::new(colors.clone(), 3, false).map_err(|e| e.to_string())?),
    );
    set_colors(&mut mesh, colors)?;
    Ok(mesh)
}

impl Flames {
    /// The native point slots light even basic materials. The grid carries
    /// the balance, including emitters fading out of those slots.
    pub fn spill(&self) -> impl Iterator<Item = LocalLight> + '_ {
        self.sources
            .iter()
            .copied()
            .enumerate()
            .filter_map(|(i, mut light)| {
                let native = self.native.get(i).copied().unwrap_or(0.);
                if native >= 1. {
                    return None;
                }
                light.power = light.power.map(|p| p * (1. - native));
                Some(light)
            })
    }

    pub async fn prepare(gpu: &GpuApp, climate: &GpuBuffer) -> Result<Attach<Self>, String> {
        let preset = FirePreset::Brazier;
        let fuel = FuelField::new(SEED, preset, Quality::Balanced, 1);
        let field = GpuBuffer::zeroed(gpu.renderer(), fuel.bytes.len() as u64, BufferAccess::Read)
            .map_err(|e| e.to_string())?;
        let params = GpuBuffer::zeroed(gpu.renderer(), 96, BufferAccess::Uniform)
            .map_err(|e| e.to_string())?;
        let shader = format!(
            "{}\n{}\n{}",
            include_str!("climate.wgsl"),
            include_str!("sight.wgsl"),
            include_str!("flame.wgsl")
        );
        let flow = GpuBuffer::new(
            gpu.renderer(),
            &distributed_game_world::combustion::flow_texture(),
            BufferAccess::Read,
        )
        .map_err(|e| e.to_string())?;
        let program = ShaderProgram::with_surface(
            gpu.renderer(),
            &shader,
            "fn transform_surface(s:VertexOut,l:LitSurface)->LitSurface{return l;}",
            super::ruin::CLEARED,
            &[climate, &params, &field, &flow],
            &[],
        )
        .await
        .map_err(|e| e.to_string())?;
        let mut mat = MeshBasicMaterial::default();
        let p = &mut mat.properties;
        p.transparent = true;
        p.depth_write = false;
        p.vertex_colors = true;
        p.fog = false;
        p.force_single_pass = true;
        p.blending = Some(super::ruin::over());
        p.side = Side::Double;
        p.vertex_program = Some(Arc::new(program));
        Ok(Box::new(move |gpu| {
            let lamps = std::array::from_fn(|_| {
                gpu.scene_mut().insert(NodeKind::Light(Light::Point {
                    color: Color::BLACK,
                    intensity: 0.,
                    distance: RADIUS,
                    decay: 2.,
                }))
            });
            Ok(Self {
                material: Arc::new(Material::Basic(mat)),
                source: FireSource::new(preset, SEED),
                palette: None,
                params,
                fuel,
                field,
                next: 0.,
                lamps,
                emitters: Vec::with_capacity(40),
                candidates: Vec::with_capacity(40),
                sources: Vec::with_capacity(40),
                native: [0.; LAMPS],
            })
        }))
    }

    pub fn set(&mut self, preset: FirePreset, palette: Option<PaletteId>, lit: bool) {
        if self.source.preset != preset {
            self.source = FireSource::new(preset, SEED);
            self.fuel = FuelField::new(SEED, preset, Quality::Balanced, 1);
            self.next = 0.;
        }
        self.palette = palette;
        if self.source.state.lit != lit {
            let t = self.source.state.time;
            if lit {
                self.source.ignite(t)
            } else {
                self.source.extinguish(t)
            }
        }
    }

    pub fn advance(
        &mut self,
        gpu: &mut GpuApp,
        rooms: &HashMap<(i32, i32), RoomChunk>,
        listener: Vector3,
        sky: &atmosphere::SkyCycle,
        exposure: crate::exposure::Source,
        wildfire: &wildfire::Wildfire,
    ) -> Result<(), String> {
        let weather = &sky.weather;
        let t = weather.elapsed;
        let wind = weather.wind() * 0.082;
        let profile = self.source.preset.info();
        let mut controls = FireControls::new(self.source.preset);
        controls.wind = wind.to_array();
        // Each chamber applies its own quench and directional shear below.
        controls.intensity = 1.;
        controls.palette = self.palette.unwrap_or(profile.palette);
        self.source.set(controls).map_err(str::to_owned)?;
        let state = self.source.update(t).map_err(str::to_owned)?;
        let lut = state.palette.info();
        // The fuel volume is sampled only by resident hearth meshes.
        // It is a function of absolute time, so it can resume at the
        // current instant. The source clock, beacons and wildfire still run.
        if rooms
            .values()
            .filter_map(|room| room.ruin.as_ref())
            .any(|ruin| ruin.hearths.flames.is_some())
        {
            if t >= self.next {
                self.fuel.update(t * profile.speed);
                self.field
                    .write(gpu.renderer(), 0, &self.fuel.bytes)
                    .map_err(|e| e.to_string())?;
                self.next = t + UPDATE - (t - self.next).min(UPDATE * 0.6);
            }
            let vector = |v: [f64; 3], w: f64| [v[0] as f32, v[1] as f32, v[2] as f32, w as f32];
            let [nx, ny, nz] = self.fuel.dimensions;
            let rows = [
                [nx as f32, ny as f32, nz as f32, SLICES as f32],
                [
                    state.aloft[0] as f32,
                    state.aloft[1] as f32,
                    state.power as f32,
                    profile.speed as f32,
                ],
                vector(lut.edge, state.soot),
                vector(lut.body, state.ash),
                vector(lut.core, self.fuel.radiance),
                [
                    profile.width.clamp(0.48, 1.45) as f32,
                    profile.height.clamp(0.68, 1.89) as f32,
                    state.radiance as f32,
                    profile.kind as u8 as f32,
                ],
            ];
            let mut bytes = [0; 96];
            for (v, out) in rows.iter().flatten().zip(bytes.as_chunks_mut::<4>().0) {
                out.copy_from_slice(&v.to_le_bytes());
            }
            self.params
                .write(gpu.renderer(), 0, &bytes)
                .map_err(|e| e.to_string())?;
        }
        self.emitters.clear();
        self.emitters.extend_from_slice(&wildfire.emitters);
        self.candidates.clear();
        self.candidates.extend_from_slice(&wildfire.lights);
        let power = (state.light * 0.75 + state.power * 0.7) * self.fuel.radiance;
        for room in rooms.values() {
            let forge = room.foundry.as_ref().map(|foundry| &foundry.lamp);
            let forge = forge.filter(|lamp| lamp.power > 0.);
            let root = gpu
                .scene()
                .get(room.root)
                .map_err(|e| e.to_string())?
                .position;
            let steady = room.beacons.iter().chain(forge);
            for (i, beacon) in steady.enumerate() {
                let [x, up, z] = beacon.at.map(f64::from);
                let at = root + Vector3::new(x, up, -z);
                self.candidates.push(Emitter {
                    id: key(&room.context, 16 + i),
                    at,
                    distance: at.distance(listener),
                    intensity: beacon.power,
                    wind: 0.,
                    drive: None,
                    tint: Some(beacon.tint),
                    bowl: false,
                });
            }
            if let Some((ruin, handle)) =
                (room.ruin.as_ref()).and_then(|r| Some((r, r.hearths.flames?)))
            {
                let node = gpu.scene_mut().get_mut(handle).map_err(|e| e.to_string())?;
                let NodeKind::Mesh(mesh) = &mut node.kind else {
                    continue;
                };
                let slots = &mut Arc::make_mut(&mut mesh.materials[0])
                    .properties_mut()
                    .vertex_uniforms;
                for (
                    slot,
                    &FireBowl {
                        origin: [x, up, z],
                        radius,
                        rim,
                    },
                ) in ruin.hearths.bowls.iter().enumerate()
                {
                    // No wind blows and no rain falls on one in a room, and the eye is
                    // used to it there by day and by night.
                    let (sample, seen) = if ruin.shelters([x, z, up]) {
                        (crate::exposure::Sample::CALM, 1.2 - 0.6 * sky.sun.night)
                    } else {
                        let seen = 0.25 + 0.75 * sky.sun.night;
                        (exposure.at(&room.context, [x, z]), seen)
                    };
                    let [wx, wz] = sample.advection;
                    let strength = sample.strength();
                    slots[slot] = [wx, wz, strength, sample.rain];
                    let at = root
                        + Vector3::new(
                            f64::from(x),
                            f64::from(up + radius * 0.83 + 0.04),
                            -f64::from(z),
                        );
                    let distance = at.distance(listener);
                    // Use the same slot as the visible flame geometry. All
                    // bowls now belong to the room's destructible pieces.
                    let id = key(&room.context, slot);
                    let phase = game_sim::grid::unit(variation(id)) as f64 * 7.1;
                    let flicker = 1.
                        + 0.08 * (t * 11.3 + phase).sin()
                        + 0.065 * (t * 17.6 + phase * 3.).cos();
                    let emitter = Emitter {
                        id,
                        at,
                        distance,
                        intensity: power
                            * seen
                            * flicker
                            * f64::from(strength * (radius * 1.6).clamp(0.2, 1.2)),
                        wind: (wx.hypot(wz) / (14. * 0.082 * 0.45)).min(1.),
                        drive: None,
                        tint: None,
                        bowl: rim,
                    };
                    // Audio remains local. A distant hearth can still light the
                    // wall behind it or contribute to an indirect light probe.
                    if distance <= 23. {
                        self.emitters.push(emitter);
                    }
                    self.candidates.push(emitter);
                }
            }
        }
        self.emitters
            .sort_unstable_by(|a, b| a.distance.total_cmp(&b.distance).then(a.id.cmp(&b.id)));
        self.candidates
            .sort_unstable_by(|a, b| a.distance.total_cmp(&b.distance).then(a.id.cmp(&b.id)));
        let last = self.candidates.get(LAMPS).map_or(20., |s| s.distance);
        let tint = palette(lut.light).0;
        let warm = Color(tint);
        self.sources.clear();
        let mut slots = [(Vector3::ZERO, warm, 0., RADIUS); LAMPS];
        for (i, lamp) in self.candidates.iter().enumerate() {
            let native = if i < LAMPS {
                ((last.min(20.) - lamp.distance) * 0.42).clamp(0., 1.)
            } else {
                0.
            };
            let night = sky.sun.night;
            let flame = lamp.tint.is_none() && lamp.drive.is_none();
            let power = lamp.intensity
                * if flame {
                    9. + 30. * night
                } else {
                    9.7 + 3. * night
                };
            let reach = if lamp.bowl { REACH } else { RADIUS };
            let tint = lamp.tint.unwrap_or(warm);
            if let Some(slot) = slots.get_mut(i) {
                *slot = (lamp.at, tint, power * native, reach);
                self.native[i] = native as f32;
            }
            self.sources
                .push(local_lights::glow(lamp.at, tint, power, reach, lamp.bowl));
        }
        for (&handle, (at, tint, glow, reach)) in self.lamps.iter().zip(slots) {
            let n = gpu.scene_mut().get_mut(handle).map_err(|e| e.to_string())?;
            n.position = at;
            if let NodeKind::Light(Light::Point {
                color,
                intensity,
                distance,
                ..
            }) = &mut n.kind
            {
                *intensity = glow;
                *color = tint;
                *distance = reach;
            }
        }
        Ok(())
    }
}
