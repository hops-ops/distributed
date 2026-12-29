//! The mountains beyond the rooms that are resident: one coarse sheet of the
//! same elevation the rooms stand on.
use super::*;
use crate::skyline::{Land, Rims};
use game_sim::mobpit::upland::upland;

/// Rooms from the middle of the sheet to its rim.
const REACH: i32 = 16;
/// The sheet moves in steps of this many rooms.
const STEP: i32 = 4;
/// Rooms from the middle of the sheet that are sampled more closely. The hero is up to
/// half of a step from there.
const CLOSE: i32 = 8;

/// Where the sheet is sampled along a room, from its corner on.
fn samples(room: i32) -> impl Iterator<Item = f32> + Clone {
    let count = if (-CLOSE..CLOSE).contains(&room) {
        15
    } else {
        5
    };
    let spacing = ROOM_SIZE / count as f32;
    // The sheet ends with the corner of the last one.
    (0..if room == REACH { 1 } else { count }).map(move |i| i as f32 * spacing - HALF)
}

type SheetKey = (u32, i32, i32);

struct Sheet {
    node: Object3D,
    land: Land,
    // Turning in place changes the projection but not the horizon.
    horizon: Option<([f32; 3], Rims)>,
}

pub(super) struct Vista {
    material: Arc<Material>,
    /// Seed and middle of the sheet, and unless all of it is level its node and
    /// the land.
    drawn: Option<(SheetKey, Option<Sheet>)>,
    /// From the middle of the sheet to the hero's room.
    away: [f32; 2],
}

impl Vista {
    pub async fn new(gpu: &GpuApp, climate: &GpuBuffer) -> Result<Self, String> {
        let source = format!(
            "const REACH={:.1};\n{}\n{}\n{}\n{}\n{}",
            2.5 * ROOM_SIZE,
            include_str!("climate.wgsl"),
            include_str!("stone.wgsl"),
            include_str!("country.wgsl"),
            include_str!("vista.wgsl"),
            include_str!("vista_far.wgsl"),
        );
        let program = ShaderProgram::new(gpu.renderer(), &source, &[climate])
            .await
            .map_err(|e| e.to_string())?;
        let mut mat = MeshBasicMaterial::default();
        mat.properties.fog = false;
        mat.properties.vertex_program = Some(Arc::new(program));
        Ok(Self {
            material: Arc::new(Material::Basic(mat)),
            drawn: None,
            away: [0.; 2],
        })
    }

    /// Keep the sheet around the hero's room, which is the render origin.
    pub fn follow(&mut self, gpu: &mut GpuApp, ctx: &PitRoomContext) -> Result<(), String> {
        let middle = |v: i32| (v + STEP / 2).div_euclid(STEP) * STEP;
        let key = (ctx.seed, middle(ctx.x), middle(ctx.y));
        if self.drawn.as_ref().is_none_or(|(at, _)| *at != key) {
            if let Some((_, Some(old))) = self.drawn.take() {
                gpu.dispose(old.node).map_err(|e| e.to_string())?;
            }
            let node = match sheet(key)? {
                None => None,
                Some((mesh, land)) => {
                    let parent = gpu.insert_group();
                    let node = gpu
                        .spawn_with_material(
                            parent,
                            Arc::new(mesh),
                            Arc::clone(&self.material),
                            Default::default(),
                        )
                        .map_err(|e| e.to_string())?;
                    let item = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
                    item.name = "Vista".into();
                    item.scale.z = -1.;
                    item.frustum_culled = false;
                    item.cast_shadow = false;
                    Some(Sheet {
                        node,
                        land,
                        horizon: None,
                    })
                }
            };
            self.drawn = Some((key, node));
        }
        if let Some((_, Some(sheet))) = &self.drawn {
            self.away = [ctx.x - key.1, ctx.y - key.2].map(|v| v as f32 * ROOM_SIZE);
            let [x, y] = self.away.map(f64::from);
            let item = gpu
                .scene_mut()
                .get_mut(sheet.node)
                .map_err(|e| e.to_string())?;
            item.position = Vector3::new(-x, 0., y);
        }
        Ok(())
    }

    /// How steeply the eye looks up to the land around.
    pub fn rims(&mut self, eye: Vector3) -> Rims {
        let Some((_, Some(sheet))) = &mut self.drawn else {
            return [[-2.; 4]; _];
        };
        let [x, y] = self.away;
        let at = [x + eye.x as f32, y - eye.z as f32, eye.y as f32];
        if let Some((last, rims)) = &sheet.horizon {
            if *last == at {
                return *rims;
            }
        }
        let rims = sheet.land.rims([at[0], at[1]], at[2]);
        sheet.horizon = Some((at, rims));
        rims
    }
}

fn sheet((seed, x, y): SheetKey) -> Result<Option<(BufferGeometry, Land)>, String> {
    let ctx = PitRoomContext { seed, x, y };
    let place = |room: i32, local: f32| room as f32 * ROOM_SIZE + local;
    let axis: Vec<f32> = (-REACH..=REACH)
        .flat_map(|room| samples(room).map(move |local| place(room, local)))
        .collect();
    let (mut positions, mut phase, mut rock) = (Vec::new(), Vec::new(), Vec::new());
    for b in -REACH..=REACH {
        let row: Vec<_> = (-REACH..=REACH)
            .map(|a| (a, upland(seed, (x + a, y + b))))
            .collect();
        for v in samples(b) {
            for (a, upland) in &row {
                for u in samples(*a) {
                    let at = [place(*a, u), place(b, v)];
                    positions.extend([at[0], upland.mountain(u, v), at[1]]);
                    rock.extend(strata::code(upland.rock(u, v)));
                    phase.extend(crate::hydrology::phase(&ctx, at[0], at[1]));
                }
            }
        }
    }
    let side = axis.len();
    let mut indices = Vec::new();
    for j in 0..side - 1 {
        for i in 0..side - 1 {
            let at = (i + j * side) as u32;
            let next = at + side as u32;
            // Level country is left to the horizon.
            let corners = [at, at + 1, next, next + 1];
            if corners.iter().all(|&k| positions[k as usize * 3 + 1] == 0.) {
                continue;
            }
            indices.extend([at, next + 1, at + 1, at, next, next + 1]);
        }
    }
    if indices.is_empty() {
        return Ok(None);
    }
    let land = Land::new(axis, positions.iter().skip(1).step_by(3).copied().collect());
    let mut mesh = mesh_from(positions, rock, indices)?;
    mesh.set_attribute(
        "uv1",
        Attribute::F32(BufferAttribute::new(phase, 2, false).map_err(|e| e.to_string())?),
    );
    Ok(Some((mesh, land)))
}
