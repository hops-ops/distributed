//! The glow of a town's lamps in rain and fog.
use super::*;

pub(super) struct Lantern {
    pub air: Object3D,
}

impl Lantern {
    pub async fn prepare(
        gpu: &GpuApp,
        inputs: local_lights::Bindings<'_>,
    ) -> Result<Attach<Self>, String> {
        let source = [
            distributed_game_three::cluster::shader(1).as_str(),
            include_str!("lantern.wgsl"),
        ]
        .join("\n");
        let program = wood::air_program(gpu, &inputs, &source).await?;
        Ok(Box::new(move |gpu| {
            let root = gpu.insert_group();
            let air = wood::veil(gpu, root, "Lamps in wet air", program, vec![[0.; 3]], 15)?;
            Ok(Self { air })
        }))
    }

    pub fn show(&self, gpu: &mut GpuApp, lit: bool) -> Result<(), String> {
        let node = gpu
            .scene_mut()
            .get_mut(self.air)
            .map_err(|e| e.to_string())?;
        node.visible = lit;
        Ok(())
    }
}
