//! The glow of a town's lamps in rain and fog.
use super::*;

pub(super) struct Lantern {
    pub air: Object3D,
}

impl Lantern {
    pub async fn prepare(gpu: &GpuApp, climate: &GpuBuffer) -> Result<Attach<Self>, String> {
        let program = wood::air_program(gpu, climate, include_str!("lantern.wgsl")).await?;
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
