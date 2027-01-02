//! Pooled fire effects. Use ordinary scene geometry so both the main
//! camera and the telescopic sight see the same cloud, impacts and cover.
use super::*;
use distributed_game_three::wgpu;

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
#[repr(u8)]
pub(super) enum Kind {
    Cloud = 1,
    Blast,
    Flash,
    Mark,
    Water,
    Fragments,
    Canister,
    Bolt,
    /// It flies along its normal.
    Rocket,
    /// Its smoke. The age is in seconds since the launch, `speed` in metres a second.
    Trail,
}

#[derive(Deserialize)]
pub(super) struct Look {
    pub kind: Kind,
    // Clouds, fragments and trails use seconds. All other effects run from 0 to 1.
    #[serde(default)]
    pub(super) age: f32,
    #[serde(default)]
    sparks: u8,
    #[serde(default)]
    speed: [f32; 2],
    #[serde(default, rename = "sparkLife")]
    spark_life: [f32; 2],
    #[serde(default)]
    chips: Chips,
    clearance: Option<f32>,
    ceiling: Option<f32>,
}

// Mirror the chips in the client's impact table. Sparks and chips share
// one batch but need independent speeds and lifetimes.
#[derive(Default, Deserialize)]
struct Chips {
    count: u8,
    colour: [f32; 4],
    colour2: [f32; 4],
    power: [f32; 2],
    size: [f32; 2],
    life: [f32; 2],
    gravity: f32,
}

pub(super) struct Particles {
    program: Arc<ShaderProgram>,
    light: Arc<ShaderProgram>,
    pub ribbon: Arc<BufferGeometry>,
    pub fragments: Arc<BufferGeometry>,
    pub volume: Arc<BufferGeometry>,
    pub canister: Arc<BufferGeometry>,
    pub rocket: Arc<BufferGeometry>,
}

/// Laid over the colour only: the alpha of an opaque piece says how it reflects
/// (`graphics::guide_output`), and a mixed one shows up as patches of sky.
const VEIL: wgpu::BlendState = wgpu::BlendState {
    color: wgpu::BlendState::ALPHA_BLENDING.color,
    alpha: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::Zero,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    },
};

impl Particles {
    pub async fn new(gpu: &GpuApp) -> Result<Self, String> {
        let (program, light) = futures_util::try_join!(
            palette_shader(gpu, include_str!("particles.wgsl"), &[]),
            palette_shader(gpu, include_str!("bolt.wgsl"), &[]),
        )
        .map_err(|e| e.to_string())?;
        Ok(Self {
            program: Arc::new(program),
            light: Arc::new(light),
            ribbon: Arc::new(ribbon()?),
            fragments: Arc::new(fragments()?),
            volume: sphere_geometry(32)?,
            canister: Arc::new(prop(|shape| shape.canister(false))?),
            rocket: Arc::new(prop(|shape| {
                // Its length along y, about its middle.
                let turn = glam::Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
                shape.rotate([0.; 3], turn, |s| s.rocket(0., -110., true));
            })?),
        })
    }

    pub(super) fn surface(&self, kind: Kind) -> MeshBasicMaterial {
        let mut m = MeshBasicMaterial::default();
        let p = &mut m.properties;
        p.vertex_program = Some(self.program.clone());
        p.side = Side::Double;
        p.fog = false;
        p.transparent = !matches!(kind, Kind::Canister | Kind::Rocket);
        p.depth_write = !p.transparent;
        p.blending = p.transparent.then_some(VEIL);
        m
    }

    pub fn material(&self, row: &EffectRow, look: &Look) -> Arc<Material> {
        if look.kind == Kind::Bolt {
            return self.bolt(row.color, row.radius);
        }
        let mut m = self.surface(look.kind);
        let p = &mut m.properties;
        p.color = palette(row.color);
        // Salt each birth, without hashing frame time in the shader.
        let seed = row
            .id
            .bytes()
            .fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(b.into()))
            % 997;
        let u = &mut p.vertex_uniforms;
        u[0] = [look.kind as u8 as f32, look.age, seed as f32, 0.];
        u[6][0] = look.ceiling.unwrap_or(0.);
        if look.kind == Kind::Fragments {
            let sparks = look.sparks.min(COUNT as u8);
            let c = &look.chips;
            let chips = c.count.min(COUNT as u8 - sparks);
            u[0][3] = c.gravity;
            u[1] = [
                f32::from(sparks),
                f32::from(chips),
                look.speed[0],
                look.speed[1],
            ];
            u[2] = [c.power[0], c.power[1], c.size[0], c.size[1]];
            u[3] = [look.spark_life[0], look.spark_life[1], c.life[0], c.life[1]];
            u[4] = c.colour;
            u[5] = c.colour2;
        }
        if look.kind == Kind::Trail {
            u[1] = [row.radius as f32, 0., 1., look.speed[0]];
        }
        Arc::new(Material::Basic(m))
    }

    /// A shot of light, for a ribbon that is as long as its way.
    pub fn bolt(&self, color: u32, radius: f64) -> Arc<Material> {
        let mut m = MeshBasicMaterial::default();
        let p = &mut m.properties;
        p.vertex_program = Some(self.light.clone());
        p.side = Side::Double;
        p.fog = false;
        p.transparent = true;
        p.depth_write = false;
        p.blending = Some(super::ruin::over());
        p.color = palette(color);
        p.vertex_uniforms[1][0] = radius as f32;
        Arc::new(Material::Basic(m))
    }
}

/// Where on the whole way of a bolt or a trail one leg begins, and how much of it that is.
pub(super) fn lay(bolt: &mut Arc<Material>, [begin, part]: [f64; 2]) {
    let shape = &mut Arc::make_mut(bolt).properties_mut().vertex_uniforms[1];
    (shape[1], shape[2]) = (begin as f32, part as f32);
}

impl Look {
    // One roll of flame expands rapidly at detonation. The remaining
    // smoke continues rising long after the pressure front has passed.
    fn rise(&self, radius: f64) -> f64 {
        let t = f64::from(self.age).clamp(0., 1.);
        let height = radius * (0.09 + t * (1.08 + 0.33 * t) + 0.17 * (1. - (1. - t).powi(17)));
        self.ceiling
            .map_or(height, |h| height.min(0.55 * f64::from(h)))
    }

    /// A short-lived source for the ground and nearby objects. Evaluate
    /// on the same presentation clock as the volume, even on slow frames.
    pub fn light(&self, at: Vector3, radius: f64) -> Option<[[f32; 4]; 2]> {
        if self.kind != Kind::Blast || self.age >= 0.45 {
            return None;
        }
        let age = self.age.clamp(0., 1.);
        let strength = (1. - age / 0.45).powi(3);
        let y = at.y as f32;
        Some([
            [
                at.x as f32,
                y + self.rise(radius) as f32,
                at.z as f32,
                strength,
            ],
            [radius as f32, y + self.ceiling.unwrap_or(12.), y, age],
        ])
    }

    pub fn update(
        &self,
        node: &mut distributed_game_three::three_rs_wasm::scene::Node,
        radius: f64,
    ) {
        if self.kind == Kind::Cloud {
            node.scale = Vector3::splat(radius * 2.0);
        } else if self.kind == Kind::Blast {
            // Move the volume itself so both cameras integrate the same
            // rising column and frustum tests use its actual extent.
            let t = f64::from(self.age).clamp(0., 1.);
            node.position.y = self.rise(radius);
            node.scale = Vector3::splat(radius * 2.0 * (1.24 - 0.68 * (1. - t).powi(13)));
        } else if self.kind == Kind::Canister {
            let age = f64::from(self.age);
            node.quaternion =
                Quaternion::from_rotation_z(age * 6.) * Quaternion::from_rotation_x(age * 15.);
        }
        if let NodeKind::Mesh(mesh) = &mut node.kind {
            let params = &mut Arc::make_mut(&mut mesh.materials[0])
                .properties_mut()
                .vertex_uniforms;
            params[0][1] = self.age;
            if self.kind == Kind::Blast {
                params[6][1] = node.position.y as f32;
                params[0][3] = self
                    .clearance
                    .map_or(-1., |gap| gap + node.position.y as f32);
            }
        }
    }
}

// Convert a hand prop once. Its local millimetres become metres
// under the instance scale, with the finish id in the first UV channel.
fn prop(build: impl FnOnce(&mut crate::firearms::Shape)) -> Result<BufferGeometry, String> {
    let mut shape = crate::firearms::Shape::new(0, crate::firearms::Detail::Replica);
    build(&mut shape);
    let mut xyz = Vec::with_capacity(shape.vertices.len() * 3);
    let mut uv = Vec::with_capacity(shape.vertices.len() * 2);
    for v in shape.vertices {
        xyz.extend(v.position.map(|n| n * 0.01));
        uv.extend([v.finish, v.detail[0]]);
    }
    mesh_from(xyz, uv, shape.indices)
}

// One metre along y, and as wide as its shader makes it. It is cut finer near
// its start, which may be next to the eye.
fn ribbon() -> Result<BufferGeometry, String> {
    const CUTS: u32 = 12;
    let (mut xyz, mut uv, mut indices) = (vec![], vec![], vec![]);
    for i in 0..=CUTS {
        let y = (i as f32 / CUTS as f32).powi(3);
        for side in [-1., 1.] {
            xyz.extend([side, y - 0.5, 0.]);
            uv.extend([side, y]);
        }
    }
    for i in (0..CUTS).map(|i| 2 * i) {
        indices.extend([0, 1, 2, 2, 1, 3].map(|j| i + j));
    }
    attribute_mesh(xyz, uv, indices)
}

// Each four-faced dart travels on its own arc, along the collision
// normal's hemisphere. Its UV stores the fragment number and tip flag.
// A single bounded geometry covers both sparks and chips in one draw.
const COUNT: u32 = 24;
fn fragments() -> Result<BufferGeometry, String> {
    let mut xyz = vec![];
    let mut uv = vec![];
    let mut indices = vec![];
    for i in 0..COUNT {
        for p in [
            [1., 0., 0.],
            [-0.5, 0., 0.866],
            [-0.5, 0., -0.866],
            [0., 1., 0.],
        ] {
            xyz.extend(p);
            uv.extend([i as f32, p[1]]);
        }
        indices.extend([0, 1, 2, 0, 3, 1, 1, 3, 2, 2, 3, 0].map(|j| 4 * i + j));
    }
    mesh_from(xyz, uv, indices)
}
