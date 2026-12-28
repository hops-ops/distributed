//! How the guardians are drawn, and what is left of one that fell.
use super::*;
use crate::guardian;
use crate::tumble::Tumble;
use distributed_game_three::three_rs_wasm::{
    deformation, material::MeshStandardMaterial, shadow::ShadowProgram,
};
use glam::Vec3;

/// For how long the stones of one lie there, and in what time the ground takes them
/// (s).
const LIES: f32 = 14.;
const SINKS: f32 = 2.5;

/// Their stone and their metal, by guardian.wgsl. `gait` moves them. The second opens
/// up where one stands in the way. It takes longer to draw, since behind a shader
/// that may discard the GPU can leave nothing out.
pub(super) async fn looks(
    gpu: &GpuApp,
    climate: &GpuBuffer,
    gait: &str,
) -> Result<[Arc<Material>; 2], String> {
    let limbs = [
        &gait.replace("fn deform(", "fn gait("),
        include_str!("limbs.wgsl"),
    ]
    .join("\n");
    let source = [
        include_str!("climate.wgsl"),
        include_str!("stone.wgsl"),
        include_str!("sight.wgsl"),
        include_str!("ruin/cut.wgsl"),
        include_str!("ruin/rooms.wgsl"),
        include_str!("sunlight.wgsl"),
        // A statue has all of this but its own shape and patterns.
        &include_str!("ruin/stones.wgsl")
            .replace("fn deform(", "fn laid(")
            .replace("fn shade(", "fn piece("),
        &limbs,
        include_str!("cutaway.wgsl"),
        include_str!("guardian.wgsl"),
    ]
    .join("\n");
    let climate = [climate];
    let program = |source| {
        ShaderProgram::with_surface(
            gpu.renderer(),
            source,
            include_str!("cavern.wgsl"),
            AIR,
            &climate,
            &[],
        )
    };
    let whole = source.replace("if in_the_way(s) {discard;}", "");
    let (whole, open) =
        futures_util::try_join!(program(&whole), program(&source)).map_err(|e| e.to_string())?;
    let depth = format!("{limbs}\nfn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{{return base;}}");
    let shadow = ShadowProgram::new(gpu.renderer(), &depth)
        .await
        .map_err(|e| e.to_string())?;
    let mut mat = MeshStandardMaterial::default();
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

impl Statue {
    pub fn new(tier: u8, lod: usize) -> Result<Self, String> {
        let guardian::Statue { skin, lumps } = guardian::build(tier, lod);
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
