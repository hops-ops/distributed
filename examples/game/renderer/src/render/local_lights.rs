//! All receivers in the world use the one grid attached to this view.
//! The room origin is resolved before selection, including on a handoff.
use super::*;
use distributed_game_three::cluster::{self, gpu::LightGrid, Frame, LocalLight, Mode, Shape};

/// Climate uniforms at 0 and read-only cells at 1. The two terrain materials
/// have other buffers between them and pass their own binding to `surface`.
pub(super) type Bindings<'a> = [&'a GpuBuffer; 2];

/// Matching bits in local_lights.wgsl. A room admits fire and combat light
/// but has a separate indoor solution for the glow of the windows.
const TOWN: u32 = 1;
const DYNAMIC: u32 = 2;
const BOWL: u32 = 4;

pub(super) fn surface(binding: u32, material: &str) -> String {
    profile(binding, &[include_str!("cavern.wgsl"), material].join("\n"))
}

pub(super) fn profile(binding: u32, material: &str) -> String {
    let mut source = cluster::surface_with(binding, include_str!("local_lights.wgsl"));
    source.push('\n');
    source.push_str(material);
    source
}

/// The town keeps the same shade of each lantern after changing the origin
/// by a multiple of 40 metres. The lenses of a vehicle have a fixed colour.
fn street(lamp: Lamp) -> LocalLight {
    if lamp.half[1].is_sign_negative() {
        return crate::traffic::headlights::spot(lamp, TOWN);
    }
    let Lamp {
        at: [x, y, z],
        out: [u, v],
        half,
        power,
    } = lamp;
    let direction = [u, 0., v];
    let (shape, range) = if u * u + v * v > 0.5 && half[1] >= 0.1 {
        // A window's inverse square intensity reaches 1/64 at this
        // distance. Keep the nearer highlights on the opposite pavement
        // and the full eight metres of participating air.
        let reach = (8. * power.max(0.).sqrt()).clamp(10., 16.);
        (
            Shape::Rectangle {
                normal: direction,
                half,
            },
            reach,
        )
    } else {
        (Shape::Point, 16.)
    };
    // A modulo on centimetres avoids a tiny rounding change jumping
    // from one end of the colour ramp to the other on a handoff.
    let [a, b, c] = [x, y, z].map(|v| (v * 100.).round() as i32);
    let tint = (17 * a + 33 * b + 23 * c).rem_euclid(1000) as f32 * 0.001;
    let color = [1., 0.50 + tint * 0.26, 0.19 + tint * 0.29];
    LocalLight {
        position: [x, y, z],
        power: color.map(|c| c * power),
        range,
        air_range: 8.,
        layers: TOWN,
        shape,
        custom: half,
    }
}

pub(super) fn glow(at: Vector3, color: Color, power: f64, range: f64, bowl: bool) -> LocalLight {
    let rgb = (color.0 * power).as_vec3().to_array();
    LocalLight {
        layers: DYNAMIC | if bowl { BOWL } else { 0 },
        ..LocalLight::point(at.as_vec3().to_array(), range as f32, rgb)
    }
}

/// Keep the analytic light in lockstep with the visible flash. Static marks
/// and smoke are not emitters. The birth location is relative to the room.
pub(super) fn burst(row: &EffectRow, at: Vector3) -> Option<LocalLight> {
    use particles::Kind;
    let look = row.look.as_ref()?;
    let age = f64::from(look.age).clamp(0., 1.);
    let radius = row.radius.clamp(0.5, 5.);
    let (power, reach, rise) = match look.kind {
        Kind::Blast => (
            38. * radius * (1. - age).powi(4),
            5. + radius,
            radius * (0.35 + age),
        ),
        Kind::Flash => (8. * (1. - age).powi(2), 5., 0.),
        Kind::Bolt => (2.5 * (1. - age), 3., 0.),
        _ => return None,
    };
    let power = power * row.opacity.clamp(0., 1.);
    (power > 0.01).then(|| {
        glow(
            at + Vector3::Y * rise,
            palette(row.color),
            power,
            reach,
            false,
        )
    })
}

pub(super) struct Lights {
    grid: LightGrid,
    frame: Frame,
    pub mode: Mode,
    pub budget: usize,
    pub town: bool,
    pub evening: f32,
}

impl Lights {
    pub async fn new(gpu: &GpuApp) -> Result<Self, String> {
        Ok(Self {
            grid: LightGrid::new(gpu.renderer())
                .await
                .map_err(|e| e.to_string())?,
            frame: Frame::with_budget_fade(),
            mode: Mode::Clustered,
            budget: 0,
            town: false,
            evening: 0.,
        })
    }

    pub fn buffer(&self) -> &GpuBuffer {
        self.grid.buffer()
    }

    /// The world, sky and lens have settled for this frame. Build from the
    /// local room meshes independently of which rooms hold authority.
    pub fn update(
        &mut self,
        gpu: &GpuApp,
        camera: &clip::View,
        lamps: impl Iterator<Item = LocalLight>,
        dynamic: impl Iterator<Item = LocalLight>,
    ) -> Result<bool, String> {
        let town = (self.evening > 0.).then_some(lamps).into_iter().flatten();
        self.frame.prepare(
            camera.projection.as_mat4().to_cols_array(),
            camera.eye.as_vec3().to_array(),
            town.chain(dynamic),
            self.budget,
            self.mode,
        );
        self.grid
            .update(gpu.renderer(), &self.frame)
            .map_err(|e| e.to_string())?;
        Ok(self.frame.has_air())
    }

    /// The quality controller only needs the upload count, not a cluster census.
    pub fn active(&self) -> usize {
        self.frame.len()
    }

    pub fn stats(&self) -> [u32; 12] {
        let s = self.frame.stats();
        [
            s.sources,
            s.active,
            s.rejected,
            s.surface.lit,
            s.surface.peak,
            s.surface.overflows,
            s.air.lit,
            s.air.peak,
            s.air.overflows,
            s.upload_bytes,
            cluster::STORAGE_BYTES as u32,
            self.mode as u32,
        ]
    }
}

/// Shape, colour and cutoff only change when the building is replaced.
/// Work in render axes before computing tint. A whole room is a multiple
/// of the tint period, so a focus change only translates the position.
pub(super) fn fixture(mut lamp: Lamp) -> LocalLight {
    lamp.at[2] = -lamp.at[2];
    lamp.out[1] = -lamp.out[1];
    street(lamp)
}

pub(super) fn lamps<'a>(
    rooms: &'a HashMap<(i32, i32), RoomChunk>,
    origin: Option<(u32, i32, i32)>,
    beams: &'a [Lamp],
) -> impl Iterator<Item = LocalLight> + 'a {
    let (_, rx, ry) = origin.unwrap_or_default();
    let fixed = rooms.iter().flat_map(move |(&(x, y), room)| {
        let away = [x - rx, ry - y].map(|v| v as f32 * ROOM_SIZE);
        let lamps = room.structure.iter().flat_map(|m| &m.lamps);
        lamps.copied().map(move |mut lamp| {
            lamp.position[0] += away[0];
            lamp.position[2] += away[1];
            lamp
        })
    });
    // Headlights already use render axes and can change with each pose.
    fixed.chain(beams.iter().copied().map(street))
}

impl Inner {
    /// A camera handoff can precede the next effect or vehicle sync.
    pub(super) fn rebase_lights(&mut self, offset: Vector3) -> Result<(), String> {
        let delta = offset.as_vec3();
        for effect in self.effects.values_mut() {
            self.gpu
                .scene_mut()
                .get_mut(effect.slot.root)
                .map_err(|e| e.to_string())?
                .position += offset;
            if let Some(light) = &mut effect.lamp {
                light.position = (glam::Vec3::from_array(light.position) + delta).to_array();
            }
        }
        for lamp in &mut self.street.headlights {
            lamp.at += offset;
        }
        Ok(())
    }
}

#[wasm_bindgen]
impl PitRenderer {
    /// Maximum visible local lights. Zero restores the full device budget.
    #[wasm_bindgen(js_name = setLightBudget)]
    pub fn set_light_budget(&self, limit: u32) {
        if let Some(env) = &mut self.inner.borrow_mut().environment {
            env.local.budget = limit as usize;
        }
    }

    /// 0 clustered, 1 exhaustive, 2 force overflow with one index per bin.
    #[wasm_bindgen(js_name = setLightMode)]
    pub fn set_light_mode(&self, mode: u8) {
        if let Some(env) = &mut self.inner.borrow_mut().environment {
            env.local.mode = match mode {
                1 => Mode::Exhaustive,
                2 => Mode::ForceOverflow,
                _ => Mode::Clustered,
            };
        }
    }

    /// Source, active and budget-rejected lights. Nonempty, peak and overflow
    /// for surface clusters then air tiles. Uploaded and resident bytes, mode.
    #[wasm_bindgen(js_name = localLightStats)]
    pub fn local_light_stats(&self) -> Vec<u32> {
        self.inner
            .borrow()
            .environment
            .as_ref()
            .map_or([0; 12], |env| env.local.stats())
            .to_vec()
    }
}
