//! Pooled fire effects. Use ordinary scene geometry so both the main
//! camera and the telescopic sight see the same cloud, impacts and cover.
use super::*;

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
}

#[derive(Deserialize)]
pub(super) struct Look {
    pub kind: Kind,
    // Age in seconds for a server cloud, otherwise the local fraction
    // through the effect. The muzzle and dust have different lifetimes.
    #[serde(default)]
    age: f32,
    #[serde(default)]
    sparks: u8,
    #[serde(default)]
    chips: u8,
    #[serde(default)]
    dust: u32,
    #[serde(default)]
    speed: [f32; 2],
    #[serde(default)]
    gravity: f32,
}

pub(super) struct Particles {
    program: Arc<ShaderProgram>,
    pub fragments: Arc<BufferGeometry>,
    pub volume: Arc<BufferGeometry>,
}

impl Particles {
    pub async fn new(gpu: &GpuApp) -> Result<Self, String> {
        let shader = ShaderProgram::new(gpu.renderer(), include_str!("particles.wgsl"), &[])
            .await
            .map_err(|e| e.to_string())?;
        Ok(Self {
            program: Arc::new(shader),
            fragments: Arc::new(fragments()?),
            volume: sphere_geometry(32)?,
        })
    }

    pub fn material(&self, row: &EffectRow, look: &Look) -> Arc<Material> {
        let mut m = MeshBasicMaterial::default();
        let p = &mut m.properties;
        p.vertex_program = Some(self.program.clone());
        p.side = Side::Double;
        p.fog = false;
        p.transparent = true;
        p.depth_write = false;
        p.color = palette(row.color);
        // Salt each birth, without hashing frame time in the shader.
        let seed = row
            .id
            .bytes()
            .fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(b.into()))
            % 997;
        let u = &mut p.vertex_uniforms;
        u[0] = [look.kind as u8 as f32, look.age, seed as f32, 0.];
        let sparks = look.sparks.min(COUNT as u8);
        let chips = look.chips.min(COUNT as u8 - sparks);
        u[1] = [
            f32::from(sparks),
            f32::from(chips),
            look.speed[0],
            look.speed[1],
        ];
        u[2] = [
            (look.dust >> 16) as f32 / 255.,
            ((look.dust >> 8) & 255) as f32 / 255.,
            (look.dust & 255) as f32 / 255.,
            look.gravity,
        ];
        Arc::new(Material::Basic(m))
    }
}

impl Look {
    pub fn update(
        &self,
        node: &mut distributed_game_three::three_rs_wasm::scene::Node,
        radius: f64,
    ) {
        if self.kind == Kind::Cloud {
            node.scale = Vector3::splat(radius * 2.0);
        }
        if let NodeKind::Mesh(mesh) = &mut node.kind {
            Arc::make_mut(&mut mesh.materials[0])
                .properties_mut()
                .vertex_uniforms[0][1] = self.age;
        }
    }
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
