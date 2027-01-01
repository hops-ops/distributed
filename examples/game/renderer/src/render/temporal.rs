//! Reuse the deformation functions of the shadow and colour passes. Motion
//! needs both submitted poses, including wind, wheel and joint uniforms.
use super::*;

fn program(material: &Material) -> Result<&Arc<ShaderProgram>, String> {
    material
        .properties()
        .vertex_program
        .as_ref()
        .ok_or_else(|| "Missing vertex program for motion".into())
}

pub(super) async fn motion_shaders(
    gpu: &mut GpuApp,
    avatar: &avatar::Programs,
    flock: &raptor::Flock,
    herd: &quadruped::Herd,
    environment: Option<&Environment>,
) -> Result<(), String> {
    gpu.register_motion_shader(
        &[&avatar.color],
        concat!(
            include_str!("avatar/deform.wgsl"),
            include_str!("avatar/gameplay.wgsl")
        ),
    )
    .await
    .map_err(|e| e.to_string())?;
    gpu.register_motion_shader(
        &[program(&flock.material)?],
        concat!(include_str!("charm.wgsl"), include_str!("raptor.wgsl")),
    )
    .await
    .map_err(|e| e.to_string())?;
    gpu.register_motion_shader(&[program(&herd.material)?], &crate::quadruped::skin())
        .await
        .map_err(|e| e.to_string())?;
    if let Some(env) = environment {
        gpu.register_motion_shader(&[program(&env.traffic)?], include_str!("traffic.wgsl"))
            .await
            .map_err(|e| e.to_string())?;
        let gait = include_str!("gait.wgsl");
        gpu.register_motion_shader(&[program(&env.armor)?], gait)
            .await
            .map_err(|e| e.to_string())?;
        let limbs = [
            &gait.replace("fn deform(", "fn gait("),
            include_str!("limbs.wgsl"),
        ]
        .join("\n");
        gpu.register_motion_shader(&[program(&env.idols[0])?, program(&env.idols[1])?], &limbs)
            .await
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}
