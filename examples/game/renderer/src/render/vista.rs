//! Two instanced draws share a moving sheet of terrain outside the room
//! window. Both read the same border vertices, even when a detail page
//! is unavailable or a neighbour has a different screen error.
use super::*;
use crate::skyline::{
    pages::{Pages, Post, View},
    Land, Rims,
};
use distributed_game_three::visibility::GridMeshlet;
use game_sim::mobpit::upland::upland;

/// Rooms from the middle of the sheet to its rim.
const REACH: i32 = 16;
/// The sheet moves in steps of this many rooms.
const STEP: i32 = 4;
/// Rooms from the middle of the sheet that are sampled more closely. The hero is up to
/// half of a step from there.
const CLOSE: i32 = 8;

const FINE: i32 = 15;
const COARSE: i32 = 5;
const CELLS: usize = (2 * (CLOSE * FINE + (REACH - CLOSE) * COARSE)) as usize;
const CAPACITY: usize = (CELLS / GridMeshlet::EDGE).pow(2);
const RIM: f32 = 2.5 * ROOM_SIZE;
const _: () = assert!(
    CELLS.is_multiple_of(GridMeshlet::EDGE)
        && (((REACH - CLOSE) * COARSE) as usize).is_multiple_of(GridMeshlet::EDGE)
);

/// Where the sheet is sampled along a room, from its corner on.
fn samples(room: i32) -> impl Iterator<Item = f32> + Clone {
    let count = if (-CLOSE..CLOSE).contains(&room) {
        FINE
    } else {
        COARSE
    };
    let spacing = ROOM_SIZE / count as f32;
    // The sheet ends with the corner of the last one.
    (0..if room == REACH { 1 } else { count }).map(move |i| i as f32 * spacing - HALF)
}

type SheetKey = (u32, i32, i32);

struct Sheet {
    pages: Pages,
    land: Land,
    // Turning in place changes the projection but not the horizon.
    horizon: Option<([f32; 3], Rims)>,
}

pub(super) struct Vista {
    material: Arc<Material>,
    grid: GridMeshlet,
    base: GpuBuffer,
    detail: GpuBuffer,
    instances: GpuBuffer,
    nodes: Option<[Object3D; 2]>,
    last: [Vec<[u32; 2]>; 2],
    pub stats: [u32; 7],
    /// Seed and middle of the sheet, and unless all of it is level its land.
    drawn: Option<(SheetKey, Option<Sheet>)>,
    /// From the middle of the sheet to the hero's room.
    away: [f32; 2],
}

impl Vista {
    pub async fn new(gpu: &GpuApp, climate: &GpuBuffer) -> Result<Self, String> {
        let grid = GridMeshlet::new();
        let (base_posts, detail_posts) = grid.vertices();
        let buffer = |stride: usize| {
            GpuBuffer::zeroed(
                gpu.renderer(),
                (stride * CAPACITY) as u64,
                BufferAccess::Read,
            )
            .map_err(|e| e.to_string())
        };
        let base = buffer(base_posts.len() * std::mem::size_of::<Post>())?;
        let detail = buffer(detail_posts.len() * std::mem::size_of::<Post>())?;
        let instances = buffer(2 * std::mem::size_of::<[u32; 2]>())?;
        let source = format!(
            "const REACH={RIM:.1}; const BASE_POSTS={}u; const DETAIL_POSTS={}u;\n{}\n{}\n{}\n{}\n{}",
            base_posts.len(),
            detail_posts.len(),
            include_str!("climate.wgsl"),
            include_str!("stone.wgsl"),
            include_str!("country.wgsl"),
            include_str!("vista.wgsl"),
            include_str!("vista_far.wgsl"),
        );
        let program = ShaderProgram::with_projection(
            gpu.renderer(),
            &source,
            &[climate, &base, &detail, &instances],
            &[],
            include_str!("vista_project.wgsl"),
        )
        .await
        .map_err(|e| e.to_string())?;
        let mut mat = MeshBasicMaterial::default();
        mat.properties.fog = false;
        mat.properties.vertex_program = Some(Arc::new(program));
        Ok(Self {
            material: Arc::new(Material::Basic(mat)),
            grid,
            base,
            detail,
            instances,
            nodes: None,
            last: Default::default(),
            stats: [0; 7],
            drawn: None,
            away: [0.; 2],
        })
    }

    fn mount(&self, gpu: &mut GpuApp) -> Result<[Object3D; 2], String> {
        let parent = gpu.insert_group();
        let mut draw = |level: usize, indices: &[u32]| {
            let count = indices.iter().max().copied().unwrap_or(0) as usize + 1;
            let ids = (0..count)
                .flat_map(|i| [i as f32, (level * CAPACITY) as f32, 0.])
                .collect();
            let mut template = attribute_mesh(ids, vec![0.; count * 2], indices.to_vec())?;
            template.instance_count = Some(CAPACITY as u32);
            let id = gpu
                .spawn_with_material(
                    parent,
                    Arc::new(template),
                    Arc::clone(&self.material),
                    Default::default(),
                )
                .map_err(|e| e.to_string())?;
            let item = gpu.scene_mut().get_mut(id).map_err(|e| e.to_string())?;
            item.name = ["Vista", "Vista detail"][level].into();
            item.scale.z = -1.;
            item.frustum_culled = false;
            item.cast_shadow = false;
            item.visible = false;
            item.instance_count = Some(0);
            Ok::<_, String>(id)
        };
        Ok([draw(0, self.grid.coarse())?, draw(1, self.grid.fine())?])
    }

    /// Keep the sheet around the hero's room, which is the render origin.
    pub fn follow(
        &mut self,
        gpu: &mut GpuApp,
        ctx: &PitRoomContext,
        camera: &clip::View,
        tier: Option<u8>,
    ) -> Result<(), String> {
        let middle = |v: i32| (v + STEP / 2).div_euclid(STEP) * STEP;
        let key = (ctx.seed, middle(ctx.x), middle(ctx.y));
        if self.drawn.as_ref().is_none_or(|(at, _)| *at != key) {
            let sheet = match sheet(key, &self.grid) {
                Some((sheet, base)) => {
                    self.base
                        .write(gpu.renderer(), 0, bytemuck::cast_slice(&base))
                        .map_err(|e| e.to_string())?;
                    if self.nodes.is_none() {
                        self.nodes = Some(self.mount(gpu)?);
                    }
                    Some(sheet)
                }
                None => None,
            };
            // A new seed or sheet origin invalidates all detail mappings.
            self.drawn = Some((key, sheet));
        }
        let Some(nodes) = self.nodes else {
            return Ok(());
        };
        let Some((_, Some(sheet))) = &mut self.drawn else {
            for id in nodes {
                let item = gpu.scene_mut().get_mut(id).map_err(|e| e.to_string())?;
                item.visible = false;
                item.instance_count = Some(0);
            }
            self.stats = [0; 7];
            return Ok(());
        };

        self.away = [ctx.x - key.1, ctx.y - key.2].map(|v| v as f32 * ROOM_SIZE);
        let [x, y] = self.away.map(f64::from);
        let root = Vector3::new(-x, 0., y);
        let view = View {
            origin: [x, -y],
            eye: (camera.eye - root).to_array(),
            forward: camera.ahead.to_array(),
            focal_pixels: camera.focal_pixels(gpu),
            rim: f64::from(RIM - 1.),
            tier,
        };
        self.stats = sheet.pages.select(
            view,
            |b| {
                let min = Vector3::from_array(b.min) + root;
                let max = Vector3::from_array(b.max) + root;
                let extent = min.abs().max(max.abs());
                extent.x.max(extent.z) >= f64::from(RIM - 8.)
                    && camera.frustum.intersects_box(Box3 { min, max })
            },
            |offset, posts| {
                self.detail
                    .write(gpu.renderer(), offset as u64, bytemuck::cast_slice(posts))
                    .map_err(|e| e.to_string())
            },
        )?;
        for (level, id) in nodes.into_iter().enumerate() {
            let batch = &sheet.pages.draws[level];
            if !batch.is_empty() && batch != &self.last[level] {
                let offset = level * CAPACITY * std::mem::size_of::<[u32; 2]>();
                self.instances
                    .write(gpu.renderer(), offset as u64, bytemuck::cast_slice(batch))
                    .map_err(|e| e.to_string())?;
                self.last[level].clone_from(batch);
            }
            let item = gpu.scene_mut().get_mut(id).map_err(|e| e.to_string())?;
            item.visible = !batch.is_empty();
            item.instance_count = Some(batch.len() as u32);
            item.position = root;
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

fn sheet((seed, x, y): SheetKey, grid: &GridMeshlet) -> Option<(Sheet, Vec<Post>)> {
    let ctx = PitRoomContext { seed, x, y };
    let place = |room: i32, local: f32| room as f32 * ROOM_SIZE + local;
    let axis: Vec<f32> = (-REACH..=REACH)
        .flat_map(|room| samples(room).map(move |local| place(room, local)))
        .collect();
    let mut posts = Vec::with_capacity(axis.len() * axis.len());
    for b in -REACH..=REACH {
        let row: Vec<_> = (-REACH..=REACH)
            .map(|a| (a, upland(seed, (x + a, y + b))))
            .collect();
        for v in samples(b) {
            for (a, upland) in &row {
                for u in samples(*a) {
                    let at = [place(*a, u), place(b, v)];
                    posts.push(Post {
                        point: [at[0], upland.mountain(u, v), at[1]],
                        rock: strata::code(upland.rock(u, v)),
                        phase: crate::hydrology::phase(&ctx, at[0], at[1]),
                        normal: [0.; 3],
                    });
                }
            }
        }
    }
    let (pages, base) = Pages::pack(grid, axis.len(), &mut posts);
    if base.is_empty() {
        return None;
    }
    let land = Land::new(axis, posts.iter().map(|v| v.point[1]).collect());
    Some((
        Sheet {
            pages,
            land,
            horizon: None,
        },
        base,
    ))
}
