//! The look of every tree, whose shader cuts the leaves out of flat sprays, and
//! the sunbeams that come down between those of an old wood.
use super::*;
use distributed_game_three::{
    three_rs_wasm::{material::MeshStandardMaterial, shadow::ShadowProgram},
    wgpu,
};
use game_sim::{
    grid::{mix, unit},
    mobpit::{wonders::wood, PitRoomContext},
};

/// A program for what hangs in the air. It ends in light that is encoded already.
pub(super) async fn air_program(
    gpu: &GpuApp,
    bindings: &[&GpuBuffer],
    shade: &str,
) -> Result<ShaderProgram, String> {
    let source = [
        include_str!("climate.wgsl"),
        include_str!("aurora.wgsl"),
        include_str!("water/optics.wgsl"),
        include_str!("wood/light.wgsl"),
        shade,
    ]
    .join("\n");
    ShaderProgram::new(gpu.renderer(), &source, bindings)
        .await
        .map_err(|e| e.to_string())
}

/// Cards of such a program at `anchors`, hidden at first. What it returns lies over the
/// picture as far as its alpha says, and adds to it. It judges depth by itself if it is
/// one card for the whole view.
pub(super) fn veil(
    gpu: &mut GpuApp,
    parent: Object3D,
    name: &str,
    program: ShaderProgram,
    anchors: Vec<[f32; 3]>,
    order: i32,
) -> Result<Object3D, String> {
    let mut mat = MeshBasicMaterial::default();
    let p = &mut mat.properties;
    p.transparent = true;
    p.vertex_colors = true;
    let over = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
        operation: wgpu::BlendOperation::Add,
    };
    p.blending = Some(wgpu::BlendState {
        color: over,
        alpha: over,
    });
    p.depth_write = false;
    p.depth_test = anchors.len() > 1;
    p.force_single_pass = true;
    p.side = Side::Double;
    p.fog = false;
    p.vertex_program = Some(Arc::new(program));
    let item = gpu
        .spawn_with_material(
            parent,
            Arc::new(environment::cards(anchors)?),
            Arc::new(Material::Basic(mat)),
            Default::default(),
        )
        .map_err(|e| e.to_string())?;
    let node = gpu.scene_mut().get_mut(item).map_err(|e| e.to_string())?;
    node.name = name.into();
    node.frustum_culled = false;
    node.receive_shadow = true;
    node.render_order = order;
    node.visible = false;
    Ok(item)
}

pub(super) struct Wood {
    /// For the geometry of `trees::tree` under `spray_uv`.
    pub tree: Arc<Material>,
    pub compact: bool,
    /// The mist, and what floats in it.
    pub(super) air: [Object3D; 2],
    /// The rooms around the hero's that are part of a wood, as `wooded` in
    /// climate.wgsl reads them: a bit each, five by five from the south-west.
    pub near: [f32; 4],
}

impl Wood {
    pub async fn prepare(
        gpu: &GpuApp,
        inputs: local_lights::Bindings<'_>,
        software: bool,
    ) -> Result<Attach<Self>, String> {
        let lighting = if software {
            include_str!("compact/tree.wgsl")
        } else {
            concat!(
                include_str!("stone.wgsl"),
                "\n",
                include_str!("sunlight.wgsl"),
                "\n",
                include_str!("leaflight.wgsl"),
                "\n",
                include_str!("wood/tree.wgsl")
            )
        };
        // Share the exact wind and cutout functions with the depth pass.
        let leaves = [
            include_str!("leaf.wgsl"),
            include_str!("wood/bough.wgsl"),
            if software {
                include_str!("compact/spray.wgsl")
            } else {
                include_str!("wood/spray.wgsl")
            },
        ]
        .join("\n");
        let source = [
            include_str!("climate.wgsl"),
            include_str!("sight.wgsl"),
            "const SHADOW_CUT = false;",
            &leaves,
            distributed_game_three::gpu::SHADOW_PAYLOAD_WGSL,
            lighting,
        ]
        .join("\n");
        let cut = [
            "const SHADOW_CUT = true;",
            &leaves,
            include_str!("wood/shadow.wgsl"),
        ]
        .join("\n");
        let surface = local_lights::surface(1, "");
        let (looks, mist, motes) = futures_util::try_join!(
            async {
                futures_util::try_join!(
                    ShaderProgram::with_surface(
                        gpu.renderer(),
                        &source,
                        if software {
                            distributed_game_three::three_rs_wasm::shader::DEFAULT_SURFACE
                        } else {
                            &surface
                        },
                        room_air(software),
                        &inputs,
                        &[],
                    ),
                    ShadowProgram::new(gpu.renderer(), &cut),
                )
                .map_err(|e| e.to_string())
            },
            air_program(gpu, &inputs[..1], include_str!("wood/air.wgsl")),
            air_program(gpu, &inputs[..1], include_str!("wood/motes.wgsl")),
        )?;
        let (program, shadow) = looks;
        let mut mat = MeshStandardMaterial::default();
        let p = &mut mat.properties;
        p.side = Side::Double;
        p.fog = false;
        // The edge of a leaf is finer than a pixel.
        p.alpha_to_coverage = true;
        p.vertex_program = Some(Arc::new(program));
        p.shadow_program = Some(Arc::new(shadow));

        Ok(Box::new(move |gpu| {
            let root = gpu.insert_group();
            let swarm = (0..160_i32)
                .map(|i| [1, 2, 3].map(|k| unit(mix(17591, k, i, 0))))
                .collect();
            let air = [
                veil(gpu, root, "Air of the wood", mist, vec![[0.; 3]], 16)?,
                veil(gpu, root, "Fireflies", motes, swarm, 17)?,
            ];
            Ok(Self {
                tree: Arc::new(Material::Standard(mat)),
                compact: software,
                air,
                near: [0.; 4],
            })
        }))
    }

    pub fn follow(&mut self, gpu: &mut GpuApp, ctx: &PitRoomContext) -> Result<(), String> {
        let bits = (0..25).fold(0_u32, |bits, i| {
            let room = (ctx.x + i % 5 - 2, ctx.y + i / 5 - 2);
            bits | u32::from(wood(ctx.seed, room)) << i
        });
        // Whole numbers that a float holds exactly.
        self.near = [(bits & 0x7fff) as f32, (bits >> 15) as f32, 0., 0.];
        for &item in &self.air {
            let node = gpu.scene_mut().get_mut(item).map_err(|e| e.to_string())?;
            node.visible = bits != 0;
        }
        Ok(())
    }
}
