//! The crystals of a room that stand under the open sky. Those in a cave are in
//! `grotto.rs`.
use super::*;
use crate::architecture::cavity::Skin;
use distributed_game_three::three_rs_wasm::{
    material::MeshStandardMaterial, shadow::ShadowProgram,
};
use distributed_game_world::architecture::Shard;

pub(super) async fn material(gpu: &GpuApp, climate: &GpuBuffer) -> Result<Arc<Material>, String> {
    let source = [
        include_str!("climate.wgsl"),
        include_str!("sight.wgsl"),
        include_str!("sunlight.wgsl"),
        include_str!("shard.wgsl"),
        include_str!("shard-day.wgsl"),
    ]
    .join("\n");
    let surface = concat!(
        include_str!("cavern.wgsl"),
        "fn transform_surface(s:VertexOut,input:LitSurface)->LitSurface{
            var result=input;
            result.normal=normalize((u.view*vec4(inward(facet),0.)).xyz);
            result.roughness=etched;
            result.emissive=bright;
            return without_sky(s,result,.24);
        }"
    );
    let program = ShaderProgram::with_surface(
        gpu.renderer(),
        &source,
        surface,
        "fn transform_output(c:vec4<f32>)->vec4<f32>{return cave_air(c);}",
        &[climate],
        &[],
    )
    .await
    .map_err(|e| e.to_string())?;
    let shadow = ShadowProgram::new(
        gpu.renderer(),
        "fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{return p;}
        fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{return base;}",
    )
    .await
    .map_err(|e| e.to_string())?;
    let mut mat = MeshStandardMaterial::default();
    mat.properties.vertex_colors = true;
    mat.properties.vertex_program = Some(Arc::new(program));
    mat.properties.shadow_program = Some(Arc::new(shadow));
    Ok(Arc::new(Material::Standard(mat)))
}

pub(super) fn put(
    gpu: &mut GpuApp,
    parent: Object3D,
    material: &Arc<Material>,
    shards: &[Shard],
) -> Result<(), String> {
    if shards.is_empty() {
        return Ok(());
    }
    let mut skin = Skin::default();
    for shard in shards {
        skin.shard(shard);
    }
    let node = gpu
        .spawn_with_material(
            parent,
            grotto::skin(skin)?,
            Arc::clone(material),
            Default::default(),
        )
        .map_err(|e| e.to_string())?;
    let node = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
    node.name = "Crystals".into();
    node.cast_shadow = true;
    node.receive_shadow = true;
    Ok(())
}
