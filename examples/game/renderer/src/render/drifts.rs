//! The snow on the walls and buildings of a room, laid when it first snows and again
//! where something broke.
use super::*;
use crate::architecture::blanket::{Blanket, Top};
use distributed_game_three::three_rs_wasm::material::MeshStandardMaterial;

/// How much of the ground has to lie under snow for a blanket to show (blanket.wgsl).
const LEAST: f32 = 0.35;

pub(super) async fn material(gpu: &GpuApp, climate: &GpuBuffer) -> Result<Arc<Material>, String> {
    let source = [
        include_str!("climate.wgsl"),
        include_str!("stone.wgsl"),
        include_str!("sight.wgsl"),
        include_str!("ruin/rooms.wgsl"),
        include_str!("sunlight.wgsl"),
        include_str!("snow.wgsl"),
        include_str!("blanket.wgsl"),
    ]
    .join("\n");
    let surface = concat!(
        include_str!("cavern.wgsl"),
        "fn transform_surface(s:VertexOut,input:LitSurface)->LitSurface{
            var result=input;
            result.normal=face;
            return without_sky(s,snowed(s,result),.6);
        }"
    );
    let program =
        ShaderProgram::with_surface(gpu.renderer(), &source, surface, AIR, &[climate], &[])
            .await
            .map_err(|e| e.to_string())?;
    let mut mat = MeshStandardMaterial::default();
    mat.properties.fog = false;
    mat.properties.vertex_program = Some(Arc::new(program));
    Ok(Arc::new(Material::Standard(mat)))
}

/// The snow of one room.
pub(super) struct Drifts {
    /// What of its walls and gates it may lie on.
    walls: Vec<Top>,
    /// With what of the building gone it was laid.
    laid: Option<Vec<u8>>,
    node: Option<Object3D>,
}

fn gone(ruin: Option<&ruin::Ruin>) -> &[u8] {
    ruin.map_or(&[], |ruin| &ruin.damage)
}

impl Drifts {
    pub fn on(walls: Vec<Top>) -> Self {
        Self {
            walls,
            laid: None,
            node: None,
        }
    }

    /// Show it under so much snow. Returns whether it has to be laid first.
    pub fn show(
        &self,
        gpu: &mut GpuApp,
        ruin: Option<&ruin::Ruin>,
        cover: f32,
    ) -> Result<bool, String> {
        let lies = cover > LEAST;
        if let Some(node) = self.node {
            let node = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
            node.visible = lies;
        }
        Ok(lies && self.laid.as_deref() != Some(gone(ruin)))
    }

    pub fn lay(
        &mut self,
        gpu: &mut GpuApp,
        parent: Object3D,
        material: &Arc<Material>,
        ruin: Option<&ruin::Ruin>,
    ) -> Result<(), String> {
        self.laid = Some(gone(ruin).to_vec());
        if let Some(old) = self.node.take() {
            gpu.dispose(old).map_err(|e| e.to_string())?;
        }
        let mut tops = self.walls.clone();
        let sides = ruin.into_iter().flat_map(ruin::Ruin::faces);
        tops.extend(sides.flat_map(Top::of_side));
        let blanket = Blanket::over(&tops);
        if blanket.indices.is_empty() {
            return Ok(());
        }
        let mut mesh = attribute_mesh(blanket.positions, blanket.uv, blanket.indices)?;
        let normals = BufferAttribute::new(blanket.normals, 3, false).map_err(|e| e.to_string())?;
        mesh.set_attribute("normal", Attribute::F32(normals));
        let node = gpu
            .spawn_with_material(
                parent,
                Arc::new(mesh),
                Arc::clone(material),
                Default::default(),
            )
            .map_err(|e| e.to_string())?;
        let item = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
        item.name = "Snow on walls".into();
        item.receive_shadow = true;
        self.node = Some(node);
        Ok(())
    }
}
