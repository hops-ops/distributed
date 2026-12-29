//! One shared-API character in habitats: the Khronos Fox, loaded through
//! `distributed_game_three` so a second game can reuse the same path.
use super::*;
use distributed_game_three::gpu::Character;
use distributed_game_three::{FOX_GLB, FOX_METRE_SCALE};

pub(super) struct Guest {
    fox: Character,
    elapsed: f64,
}

impl Guest {
    pub fn spawn(gpu: &mut GpuApp, parent: Object3D) -> Result<Self, String> {
        let mut fox = gpu
            .spawn_character(
                parent,
                FOX_GLB,
                distributed_game_three::gpu::Pose {
                    position: distributed_game_three::Vec3::ZERO,
                    scale: distributed_game_three::Vec3::new(
                        FOX_METRE_SCALE,
                        FOX_METRE_SCALE,
                        FOX_METRE_SCALE,
                    ),
                    yaw: 0.0,
                },
                true,
            )
            .map_err(|e| e.to_string())?;
        fox.play("Walk").map_err(|e| e.to_string())?;
        Ok(Self { fox, elapsed: 0.0 })
    }

    pub fn tick(
        &mut self,
        gpu: &mut GpuApp,
        follow: Vector3,
        dt: f64,
        reduced: bool,
    ) -> Result<(), String> {
        let step = if reduced { 0.0 } else { dt.max(0.0) };
        self.elapsed += step;
        {
            let node = gpu
                .scene_mut()
                .get_mut(self.fox.root())
                .map_err(|e| e.to_string())?;
            node.position = Vector3::new(follow.x + 2.4, follow.y, follow.z + 1.6);
            node.quaternion = Quaternion::from_rotation_y(self.elapsed * 0.35);
        }
        let cycle = (self.elapsed * 0.35).sin() * 0.5 + 0.5;
        self.fox
            .crossfade("Walk", "Run", cycle)
            .map_err(|e| e.to_string())?;
        self.fox.update(gpu, step).map_err(|e| e.to_string())?;
        Ok(())
    }
}
