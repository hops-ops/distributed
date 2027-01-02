//! The snow on the walls and buildings of a room, laid when it first snows and again
//! where something broke or was built.
use super::*;
use crate::architecture::{
    bank,
    blanket::{Blanket, Field, Top},
};
use distributed_game_three::three_rs_wasm::material::MeshStandardMaterial;
use game_sim::mobpit::earth::Excavation;

/// How much of the ground has to lie under snow for a blanket to show (blanket.wgsl).
const LEAST: f32 = 0.35;

pub(super) async fn material(
    gpu: &GpuApp,
    lit: local_lights::Bindings<'_>,
) -> Result<Arc<Material>, String> {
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
    let surface = local_lights::surface(
        1,
        "fn transform_surface(s:VertexOut,input:LitSurface)->LitSurface{
            var result=input;
            result.normal=face;
            return without_sky(s,snowed(s,result),.6);
        }",
    );
    let program = ShaderProgram::with_surface(gpu.renderer(), &source, &surface, AIR, &lit, &[])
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
    /// Where walls, gates and stems come out of the ground.
    feet: Vec<u32>,
    /// The past of the building and what of the ground was gone when it was laid.
    laid: Option<([Vec<u8>; 2], Excavation)>,
    /// Where it lies against something.
    banks: Vec<[f32; 2]>,
    node: Option<Object3D>,
}

fn past(ruin: Option<&ruin::Ruin>) -> [&[u8]; 2] {
    ruin.map_or([&[]; 2], ruin::Ruin::past)
}

impl Drifts {
    pub fn on(walls: Vec<Top>, feet: Vec<u32>) -> Self {
        Self {
            walls,
            feet,
            laid: None,
            banks: Vec::new(),
            node: None,
        }
    }

    /// Show it under so much snow. Returns whether it has to be laid first.
    pub fn show(
        &mut self,
        gpu: &mut GpuApp,
        ruin: Option<&ruin::Ruin>,
        cuts: &Excavation,
        cover: f32,
    ) -> Result<bool, String> {
        let lies = cover > LEAST;
        if let Some(node) = self.node {
            let node = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
            node.visible = lies;
        }
        let Some((stones, ground)) = &mut self.laid else {
            return Ok(lies);
        };
        // Holes away from the banks change nothing.
        let dug = |&[x, y]: &[f32; 2]| ground.around(x, y) != cuts.around(x, y);
        if ground != cuts && !self.banks.iter().any(dug) {
            *ground = cuts.clone();
        }
        Ok(lies && (*stones != past(ruin) || ground != cuts))
    }

    pub fn lay(
        &mut self,
        gpu: &mut GpuApp,
        parent: Object3D,
        material: &Arc<Material>,
        ruin: Option<&ruin::Ruin>,
        (ctx, terrain, cuts): (&PitRoomContext, &RoomTerrain, &Excavation),
    ) -> Result<(), String> {
        self.laid = Some((past(ruin).map(<[u8]>::to_vec), cuts.clone()));
        if let Some(old) = self.node.take() {
            gpu.dispose(old).map_err(|e| e.to_string())?;
        }
        let mut tops = self.walls.clone();
        let mut feet = self.feet.clone();
        if let Some(ruin) = ruin {
            tops.extend(ruin.faces().flat_map(Top::of_side));
            let halves = ruin.faces().flat_map(|[a, b, c, d]| [[a, b, c], [b, c, d]]);
            feet.extend(bank::feet(halves, |x, y| sample_height(terrain, x, y)));
        }
        // Floors that lie close to the ground. It dips from just before them, or what leans
        // on a wall would come up through the floor behind it.
        let decks: Vec<_> = ruin.iter().flat_map(|ruin| ruin.decks()).collect();
        let floored = |at: [f32; 2]| {
            let within = |[lo, hi]: &[[f32; 2]; 2]| {
                (0..2).all(|k| at[k] > lo[k] - 0.1 && at[k] < hi[k] + 0.1)
            };
            decks.iter().any(within)
        };
        let field = Field::new(&tops);
        let mut blanket = Blanket::over(&field);
        let bank = bank::against(&feet, &field, ctx, |[x, y]| {
            let (bed, _) = terrain.surface(x, y)?;
            // A tunnel may leave the road and its snow intact.
            let high = cuts
                .roof_at(&terrain.heights, [x, y])
                .map_or(bed, |r| r.top);
            if floored([x, y]) {
                return Some((high - 0.4, 0.));
            }
            let dry = (-crate::hydrology::water_depth(high) / 0.15).clamp(0., 1.);
            Some((high, if cuts.disturbed(x, y) { 0. } else { dry }))
        });
        let corners = bank.positions.as_chunks::<3>().0;
        self.banks = corners.iter().map(|&[x, _, y]| [x, y]).collect();
        blanket.append(bank);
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
