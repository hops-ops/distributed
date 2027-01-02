//! Reuse the deformation functions of the shadow and colour passes. Motion
//! needs both submitted poses, including wind, wheel and joint uniforms.
use super::*;

impl Inner {
    pub(super) fn frame_lens(&mut self, dt_ms: f64, camera: &clip::View, target: Vector3) {
        use distributed_game_three::{render::quality::Tier, temporal::Lens};
        let screen = self.gpu.shot().and_then(|shot| shot.film.tier);
        let lens = if self.gpu.cinematic()
            && matches!(screen, Some(Tier::High | Tier::Ultra))
            && !self.clock.reduced
            && !self.first_person
            && !self.flight_camera.active()
        {
            // A wall shortening the boom and the ordinary walk camera
            // are never focus cues. Intentional close-ups can use the lens.
            let (subject, portrait) = if self.pet_camera.is_some() {
                (target, 1.)
            } else if let Some(pair) = self.pair {
                (target, pair.amount)
            } else if let Some(face) = self
                .speaker
                .filter(|&p| project_point(&camera.projection, p).is_some())
            {
                (face, 1.)
            } else {
                (target, self.framing.portrait_zoom(self.distance))
            };
            Lens {
                // Five milliseconds at most. Keep at least 65% of each
                // frame sharp at high refresh rates and skip stalls.
                shutter: if dt_ms > 0. && dt_ms <= 80. {
                    (5. / dt_ms).min(0.35) as f32
                } else {
                    0.
                },
                focus: (subject - camera.eye).dot(camera.ahead) as f32,
                aperture: (5. * portrait) as f32,
            }
        } else {
            Lens::default()
        };
        self.gpu.set_temporal_lens(lens);
    }
}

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
    closeups: Option<&closeup::Closeups>,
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
    if let Some(closeups) = closeups {
        gpu.register_motion_shader(
            &[&closeups.programs.color],
            concat!(
                include_str!("avatar/deform.wgsl"),
                include_str!("avatar/grown.wgsl"),
                include_str!("avatar/moving.wgsl")
            ),
        )
        .await
        .map_err(|e| e.to_string())?;
    }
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
