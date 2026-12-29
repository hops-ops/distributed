//! The trees of the rooms that are too far off to be drawn: a picture of one
//! (forest.rs) where each stands, and its shadow.
use super::*;
use crate::forest::{self, Album, Tree};
use distributed_game_three::three_rs_wasm::material::{Filter, MeshBasicMaterial};

/// Trees stand as far off as the map shows the ground under them.
pub(super) use crate::country::REACH;
const ROOMS: i32 = 2 * REACH + 1;
/// So many rooms are looked up in one frame.
pub(super) const PACE: usize = 12;

pub(super) type Room = (i32, i32);

pub(super) struct Grove {
    /// Until all of its pictures are painted.
    album: Option<Album>,
    half: [[f32; forest::LOOKS]; forest::KINDS.len()],
    climate: GpuBuffer,
    /// How the trees are drawn, and their shadows.
    materials: [MeshBasicMaterial; 2],
    root: Object3D,
    items: Vec<Object3D>,
    seed: u32,
    known: HashMap<Room, Vec<Tree>>,
    /// The room in the middle of those that are drawn.
    middle: Option<Room>,
}

/// The rooms around one, from the closest on.
pub(super) fn around(middle: Room) -> impl Iterator<Item = Room> {
    (0..=REACH).flat_map(move |ring| {
        (-ring..=ring).flat_map(move |y| {
            // Only the first and the last row of a ring are whole.
            let step = if y.abs() == ring { 1 } else { 2 * ring.max(1) };
            (-ring..=ring)
                .step_by(step as usize)
                .map(move |x| (middle.0 + x, middle.1 + y))
        })
    })
}

pub(super) fn picture([wide, high]: [usize; 2], pixels: Vec<u8>) -> Result<Arc<Texture>, String> {
    let texture = Texture::from_rgba(wide as u32, high as u32, pixels, false);
    let mut texture = texture.map_err(|e| e.to_string())?;
    texture.min_filter = Some(Filter::Linear);
    texture.mipmap_filter = Some(Filter::Linear);
    Ok(Arc::new(texture))
}

/// Four corners for each tree, at its root as seen from the middle room.
fn cards(
    trees: impl Iterator<Item = (Room, Tree)>,
    half: &[[f32; forest::LOOKS]],
) -> Result<BufferGeometry, String> {
    let [mut at, mut size, mut corner, mut cell, mut color] = [(); 5].map(|()| Vec::new());
    let mut indices = Vec::new();
    for ((x, y), tree) in trees {
        let start = (at.len() / 3) as u32;
        let [u, up, v] = tree.root;
        let half = tree.tall * half[tree.row][tree.look];
        let room = (x + REACH + ROOMS * (y + REACH)) as f32;
        for [s, t] in [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]] {
            at.extend([x as f32 * ROOM_SIZE + u, up, -(y as f32 * ROOM_SIZE + v)]);
            size.extend([half, tree.tall, room + tree.key.clamp(0.02, 0.98)]);
            corner.extend([s, t]);
            cell.extend([tree.look as f32, tree.row as f32]);
            color.extend(tree.leaves);
        }
        indices.extend([0, 1, 2, 0, 2, 3].map(|k| start + k));
    }
    let mut mesh = BufferGeometry::default();
    for (name, data, wide) in [
        ("position", at, 3),
        ("normal", size, 3),
        ("uv", corner, 2),
        ("uv1", cell, 2),
        ("color", color, 3),
    ] {
        let data = BufferAttribute::new(data, wide, false).map_err(|e| e.to_string())?;
        mesh.set_attribute(name, Attribute::F32(data));
    }
    mesh.set_index(Some(indices));
    Ok(mesh)
}

impl Grove {
    pub async fn prepare(gpu: &GpuApp, climate: &GpuBuffer) -> Result<Attach<Self>, String> {
        let blank = picture([1, 1], vec![0; 4])?;
        let blank = gpu
            .renderer()
            .upload_texture(&blank)
            .map_err(|e| e.to_string())?;
        let source = |shade: &str| {
            format!(
                "@group(1) @binding(1) var album:texture_2d<f32>;
@group(1) @binding(2) var album_sampler:sampler;
const ALBUM=vec2<f32>({}.,{}.);
const VIEWS={}.;
const ROOMS={ROOMS};
{}
{}
{shade}",
                forest::LOOKS * forest::VIEWS.len(),
                forest::KINDS.len(),
                forest::VIEWS.len(),
                include_str!("climate.wgsl"),
                include_str!("grove/card.wgsl"),
            )
        };
        let [tree, shadow] = [
            source(include_str!("grove/tree.wgsl")),
            source(include_str!("grove/shadow.wgsl")),
        ];
        let (buffers, textures) = ([climate], [(&blank.view, &blank.sampler)]);
        let program =
            |source| ShaderProgram::with_textures(gpu.renderer(), source, &buffers, &textures);
        let (tree, shadow) =
            futures_util::try_join!(program(&tree), program(&shadow)).map_err(|e| e.to_string())?;
        let materials = [tree, shadow].map(|program| {
            let mut mat = MeshBasicMaterial::default();
            mat.properties.vertex_colors = true;
            mat.properties.fog = false;
            mat.properties.side = Side::Double;
            mat.properties.vertex_program = Some(Arc::new(program));
            mat
        });
        let climate = GpuBuffer {
            buffer: climate.buffer.clone(),
            access: climate.access,
        };
        Ok(Box::new(move |gpu| {
            let [mut tree, mut shadow] = materials;
            tree.properties.alpha_to_coverage = true;
            shadow.properties.transparent = true;
            shadow.properties.depth_write = false;
            Ok(Self {
                album: Some(Album::default()),
                half: [[0.; forest::LOOKS]; _],
                climate,
                materials: [tree, shadow],
                root: gpu.insert_group(),
                items: Vec::new(),
                seed: 0,
                known: HashMap::new(),
                middle: None,
            })
        }))
    }

    /// Paint one more picture, and put all of them on the graphics card after the last one.
    fn paint(&mut self, gpu: &GpuApp) -> Result<(), String> {
        let Some(album) = &mut self.album else {
            return Ok(());
        };
        if album.paint() {
            return Ok(());
        }
        self.half = album.half;
        let pixels = std::mem::take(&mut album.pixels);
        self.album = None;
        let picture = picture(forest::SHEET, pixels)?;
        let picture = gpu
            .renderer()
            .upload_texture(&picture)
            .map_err(|e| e.to_string())?;
        for mat in &mut self.materials {
            let program = mat.properties.vertex_program.as_mut();
            program
                .and_then(Arc::get_mut)
                .ok_or("the trees are drawn before they are painted")?
                .rebind(
                    gpu.renderer(),
                    &[&self.climate],
                    &[(&picture.view, &picture.sampler)],
                )
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Keep the trees around the hero's room, where the axes begin. The seasons are counted
    /// from spring.
    pub fn follow(
        &mut self,
        gpu: &mut GpuApp,
        ctx: &PitRoomContext,
        season: u8,
    ) -> Result<(), String> {
        self.paint(gpu)?;
        let here = (ctx.x, ctx.y);
        if self.seed != ctx.seed {
            self.seed = ctx.seed;
            self.known.clear();
            self.middle = None;
            for old in self.items.drain(..) {
                gpu.dispose(old).map_err(|e| e.to_string())?;
            }
        }
        let missing: Vec<_> = around(here)
            .filter(|room| !self.known.contains_key(room))
            .take(PACE)
            .collect();
        for &(x, y) in &missing {
            let seed = ctx.seed;
            let trees = forest::trees(&PitRoomContext { seed, x, y });
            self.known.insert((x, y), trees);
        }
        if missing.is_empty() && self.album.is_none() && self.middle != Some(here) {
            self.plant(gpu, here)?;
        }
        let Some(middle) = self.middle else {
            return Ok(());
        };
        let away = [middle.0 - here.0, here.1 - middle.1].map(|v| f64::from(v) * ROOM_SIZE as f64);
        for &item in &self.items {
            let node = gpu.scene_mut().get_mut(item).map_err(|e| e.to_string())?;
            node.position = Vector3::new(away[0], 0., away[1]);
            if let NodeKind::Mesh(mesh) = &mut node.kind {
                let mat = Arc::make_mut(&mut mesh.materials[0]);
                mat.properties_mut().vertex_uniforms[0][0] = f32::from(season);
            }
        }
        Ok(())
    }

    fn plant(&mut self, gpu: &mut GpuApp, middle: Room) -> Result<(), String> {
        for old in self.items.drain(..) {
            gpu.dispose(old).map_err(|e| e.to_string())?;
        }
        self.middle = Some(middle);
        let off = |room: Room| (room.0 - middle.0, room.1 - middle.1);
        self.known.retain(|&room, _| {
            let (x, y) = off(room);
            x.abs().max(y.abs()) <= REACH + 4
        });
        let trees = around(middle)
            .filter_map(|room| Some((off(room), self.known.get(&room)?)))
            .flat_map(|(room, trees)| trees.iter().map(move |&tree| (room, tree)));
        let mesh = Arc::new(cards(trees, &self.half)?);
        for (mat, name) in self.materials.iter().zip(["Far trees", "Their shadows"]) {
            let (mesh, mat) = (Arc::clone(&mesh), Arc::new(Material::Basic(mat.clone())));
            let item = gpu
                .spawn_with_material(self.root, mesh, mat, Default::default())
                .map_err(|e| e.to_string())?;
            let node = gpu.scene_mut().get_mut(item).map_err(|e| e.to_string())?;
            node.name = name.into();
            node.frustum_culled = false;
            node.cast_shadow = false;
            node.receive_shadow = false;
            self.items.push(item);
        }
        Ok(())
    }
}
