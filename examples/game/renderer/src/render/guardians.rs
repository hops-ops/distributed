//! How the guardians are drawn, and what is left of one that fell.
use super::*;
use crate::guardian;
use crate::tumble::Tumble;
use distributed_game_three::three_rs_wasm::{
    deformation, material::MeshStandardMaterial, shadow::ShadowProgram,
};
use glam::Vec3;
use js_sys::{Array, Float32Array, Promise, Uint32Array};
use wasm_bindgen_futures::JsFuture;

/// For how long the stones of one lie there, and in what time the ground takes them
/// (s).
const LIES: f32 = 14.;
const SINKS: f32 = 2.5;

/// Their stone and their metal, by guardian.wgsl. `gait` moves them. The second opens
/// up where one stands in the way. It takes longer to draw, since behind a shader
/// that may discard the GPU can leave nothing out.
pub(super) async fn looks(
    gpu: &GpuApp,
    climate: local_lights::Bindings<'_>,
    gait: &str,
    software: bool,
) -> Result<[Arc<Material>; 2], String> {
    let limbs = [
        &gait.replace("fn deform(", "fn gait("),
        include_str!("limbs.wgsl"),
    ]
    .join("\n");
    let source = if software {
        [
            include_str!("climate.wgsl"),
            &limbs,
            include_str!("cutaway.wgsl"),
            include_str!("compact/guardian.wgsl"),
        ]
        .join("\n")
    } else {
        [
            include_str!("climate.wgsl"),
            include_str!("stone.wgsl"),
            include_str!("sight.wgsl"),
            include_str!("ruin/cut.wgsl"),
            include_str!("ruin/rooms.wgsl"),
            include_str!("sunlight.wgsl"),
            // A statue has all of this but its own shape and patterns.
            distributed_game_three::gpu::SHADOW_PAYLOAD_WGSL,
            "const FACADE:bool=false;",
            &include_str!("ruin/stones.wgsl")
                .replace("fn deform(", "fn laid(")
                .replace("fn shade(", "fn piece("),
            &limbs,
            include_str!("cutaway.wgsl"),
            include_str!("guardian.wgsl"),
        ]
        .join("\n")
    };
    let surface = local_lights::surface(1, "");
    let program = async |source: &str| {
        ShaderProgram::with_surface(
            gpu.renderer(),
            &graphics::guide_surface(source),
            if software { "" } else { &surface },
            &graphics::guide_output(room_air(software)),
            &climate,
            &[],
        )
        .await
    };
    let whole = source.replace("if in_the_way(s) {discard;}", "");
    let (whole, open) =
        futures_util::try_join!(program(&whole), program(&source)).map_err(|e| e.to_string())?;
    let depth = format!("{limbs}\nfn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{{return base;}}");
    let shadow = ShadowProgram::new(gpu.renderer(), &depth)
        .await
        .map_err(|e| e.to_string())?;
    let mut mat = MeshStandardMaterial::default();
    mat.properties.fog = false;
    mat.properties.vertex_colors = true;
    mat.properties.shadow_program = Some(Arc::new(shadow));
    Ok([whole, open].map(|program| {
        let mut mat = mat.clone();
        mat.properties.vertex_program = Some(Arc::new(program));
        Arc::new(Material::Standard(mat))
    }))
}

pub(super) struct Statue {
    pub shape: Arc<BufferGeometry>,
    /// The two ends of each of its stones.
    stones: Vec<[Vec3; 2]>,
}

const TIERS: u8 = 4;
const LEVELS: usize = 3;

/// Run on a worker while the page creates the device and materials. Send
/// the original vertex streams by transfer, keeping GPU objects on the page.
#[wasm_bindgen(js_name = carveGuardians)]
pub fn carve_guardians() -> Array {
    let all = Array::new();
    for tier in 1..=TIERS {
        for lod in 0..LEVELS {
            let guardian::Statue { skin, lumps } = guardian::build(tier, lod);
            let streams = Array::new();
            for data in [
                skin.positions,
                skin.normals,
                skin.uv,
                skin.uv1,
                skin.uv2,
                skin.colors,
            ] {
                streams.push(&Float32Array::from(data.as_slice()));
            }
            streams.push(&Uint32Array::from(skin.indices.as_slice()));
            let ends: Vec<_> = lumps
                .into_iter()
                .flatten()
                .flat_map(|p| p.to_array())
                .collect();
            streams.push(&Float32Array::from(ends.as_slice()));
            all.push(&streams);
        }
    }
    all
}

fn unpack(streams: JsValue) -> Option<guardian::Statue> {
    let streams = streams.dyn_into::<Array>().ok()?;
    let floats = |i| Some(streams.get(i).dyn_into::<Float32Array>().ok()?.to_vec());
    let skin = crate::architecture::stones::Skin {
        positions: floats(0)?,
        normals: floats(1)?,
        uv: floats(2)?,
        uv1: floats(3)?,
        uv2: floats(4)?,
        colors: floats(5)?,
        indices: streams.get(6).dyn_into::<Uint32Array>().ok()?.to_vec(),
    };
    let ends = floats(7)?;
    let vertices = skin.positions.len() / 3;
    if vertices == 0
        || skin.positions.len() != vertices * 3
        || skin.normals.len() != vertices * 3
        || [&skin.uv, &skin.uv1, &skin.uv2]
            .iter()
            .any(|uv| uv.len() != vertices * 2)
        || skin.colors.len() != vertices * 4
        || skin.indices.is_empty()
        || !skin.indices.len().is_multiple_of(3)
        || ends.is_empty()
        || !ends.len().is_multiple_of(6)
    {
        return None;
    }
    let lumps = ends
        .as_chunks::<6>()
        .0
        .iter()
        .map(|v| [Vec3::from_slice(v), Vec3::from_slice(&v[3..])])
        .collect();
    Some(guardian::Statue { skin, lumps })
}

pub(super) async fn load(job: Option<Promise>, software: bool) -> Result<Vec<Vec<Statue>>, String> {
    // Older glue, blocked workers and failed transfers can all use the
    // same carving code locally. Never postpone carving until a fight.
    let ready = match job {
        Some(job) => JsFuture::from(job)
            .await
            .ok()
            .and_then(|v| v.dyn_into::<Array>().ok()),
        None => None,
    };
    let mut tiers = Vec::with_capacity(TIERS.into());
    for tier in 1..=TIERS {
        let mut variants = Vec::with_capacity(LEVELS);
        for lod in 0..LEVELS {
            let i = usize::from(tier - 1) * LEVELS + lod;
            let mut statue = ready
                .as_ref()
                .and_then(|v| unpack(v.get(i as u32)))
                .unwrap_or_else(|| guardian::build(tier, lod));
            if software {
                let skin = &mut statue.skin;
                for (uv, color) in skin
                    .uv
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .zip(skin.colors.as_chunks_mut::<4>().0)
                {
                    let pigment = guardian::paint(tier, uv[1].round() as usize % 8);
                    let light = 0.3 + 0.7 * color[0];
                    color[..3].copy_from_slice(&pigment.map(|c| c * light));
                    color[3] = 1.;
                }
            }
            variants.push(Statue::new(statue)?);
        }
        tiers.push(variants);
    }
    Ok(tiers)
}

impl Statue {
    fn new(guardian::Statue { skin, lumps }: guardian::Statue) -> Result<Self, String> {
        // Each stone has a joint, for when it falls.
        let joint: Vec<_> = skin.uv2.chunks(2).map(|c| [c[1], 0., 0., 0.]).collect();
        let weight = vec![[1., 0., 0., 0.]; joint.len()];
        Ok(Self {
            shape: ruin::mesh(skin, &[("skinIndex", joint), ("skinWeight", weight)])?,
            stones: lumps,
        })
    }
}

/// How one stood when it fell, in its room: x, up and -y.
pub(super) struct Last {
    pub at: Vector3,
    pub turn: Quaternion,
    /// What the blow gave it (m/s).
    pub push: Vec3,
    pub pose: crate::pose::Uniforms,
}

/// Where a stone falls into water, and how strongly, as the water takes it.
pub(super) struct Splash {
    pub at: [f32; 3],
    pub strength: f32,
}

/// The stones of one that fell.
pub(super) struct Rubble {
    root: Object3D,
    node: Object3D,
    joints: Vec<Object3D>,
    fall: Tumble,
    tier: u8,
    /// How much the blow and its own anger lit it up.
    lit: [f32; 2],
    age: f32,
}

impl Rubble {
    pub fn new(
        gpu: &mut GpuApp,
        room: Object3D,
        look: &Arc<Material>,
        statue: &Statue,
        last: Last,
    ) -> Result<Self, String> {
        let (at, turn) = (last.at.as_vec3(), last.turn.as_quat());
        // Two that fall in one place still fall in their own ways.
        let seed = last.pose[2][2].to_bits();
        let fall = Tumble::new(&statue.stones, at, turn, last.push, seed);
        let mut look = Arc::clone(look);
        let uniforms = &mut Arc::make_mut(&mut look).properties_mut().vertex_uniforms;
        uniforms[..last.pose.len()].copy_from_slice(&last.pose);
        // It is in nobody's way.
        uniforms[3][3] = 0.;
        // The way of y is turned around in a room.
        let root = gpu.insert_group();
        let scene = gpu.scene_mut();
        scene.get_mut(root).map_err(|e| e.to_string())?.scale.z = -1.;
        scene.add(room, root).map_err(|e| e.to_string())?;
        let joints: Vec<_> = statue.stones.iter().map(|_| gpu.insert_group()).collect();
        for &joint in &joints {
            let scene = gpu.scene_mut();
            scene.add(root, joint).map_err(|e| e.to_string())?;
        }
        let shape = Arc::clone(&statue.shape);
        let node = gpu
            .spawn_with_material(root, shape, look, Default::default())
            .map_err(|e| e.to_string())?;
        // After death the stones belong to the room, outside the living
        // guardian's tracked subtree. Follow their own joint palette.
        gpu.track_motion(node);
        let item = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
        item.name = "Rubble".into();
        item.position = last.at;
        item.quaternion = last.turn;
        item.cast_shadow = true;
        item.receive_shadow = true;
        // Its bounds are those of the statue.
        item.frustum_culled = false;
        let middle = |[lo, hi]: &[Vec3; 2]| (-0.5 * (*lo + *hi)).as_dvec3();
        item.skin = Some(deformation::Skin {
            joints: joints.clone(),
            inverse_bind_matrices: (statue.stones.iter())
                .map(|ends| Matrix4::from_translation(middle(ends)))
                .collect(),
        });
        Ok(Self {
            root,
            node,
            joints,
            fall,
            tier: last.pose[1][1] as u8,
            lit: [last.pose[3][0], last.pose[1][3]],
            age: 0.,
        })
    }

    /// Whether the ground has them all.
    pub fn gone(&self) -> bool {
        self.joints.is_empty()
    }

    /// Makes room for others.
    pub fn yields(&mut self) {
        self.age = self.age.max(LIES);
    }

    /// Goes on for `dt` seconds. Returns where stones hit the ground, and where they
    /// fell into water.
    pub fn advance(
        &mut self,
        gpu: &mut GpuApp,
        dt: f32,
        ground: impl Fn(f32, f32) -> f32,
        water: impl Fn(f32, f32) -> f32,
    ) -> Result<(Vec<ruin::Blow>, Vec<Splash>), String> {
        self.age += dt;
        let sunk = (self.age - LIES) / SINKS;
        let scene = gpu.scene_mut();
        if sunk > 1. {
            self.joints.clear();
            scene.dispose(self.root).map_err(|e| e.to_string())?;
            return Ok(Default::default());
        }
        let knocks = (self.fall).advance(dt, |x, z| ground(x, -z), |x, z| water(x, -z));
        for (&joint, stone) in self.joints.iter().zip(&self.fall.stones) {
            let joint = scene.get_mut(joint).map_err(|e| e.to_string())?;
            let deep = sunk.max(0.) * 2. * stone.half.length();
            joint.position = (stone.at - deep * Vec3::Y).as_dvec3();
            joint.quaternion = stone.turn.as_dquat();
        }
        let node = scene.get_mut(self.node).map_err(|e| e.to_string())?;
        if let NodeKind::Mesh(mesh) = &mut node.kind {
            let uniforms = &mut Arc::make_mut(&mut mesh.materials[0])
                .properties_mut()
                .vertex_uniforms;
            [uniforms[3][0], uniforms[1][3]] = self.lit.map(|l| l * (-self.age * 9.).exp());
            uniforms[6][0] = (self.age * 6.).min(1.);
        }
        let (mut dust, mut splashes) = (Vec::new(), Vec::new());
        for knock in knocks {
            let at = [knock.at.x, -knock.at.z, knock.at.y];
            match knock.splash {
                Some(size) => splashes.push(Splash {
                    at,
                    strength: 4. * size * knock.speed,
                }),
                None => dust.push(ruin::Blow {
                    at,
                    size: 0.08 + 0.06 * knock.speed,
                    normal: [0., 0., 1.],
                    of: ruin::Hit::Guardian(self.tier),
                    blade: false,
                    after: 0.,
                    weight: 0.,
                }),
            }
        }
        Ok((dust, splashes))
    }
}
