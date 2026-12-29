//! The buildings of the rooms that are too far off to be drawn: the shape of each
//! (landmark.rs) where it stands, and its shadow.
use super::{
    grove::{around, picture, Room, PACE, REACH},
    *,
};
use crate::landmark::{Album, Shape, KINDS, SHEET};
use distributed_game_three::three_rs_wasm::material::MeshBasicMaterial;
use game_sim::mobpit::ruin;
use std::f64::consts::FRAC_PI_2;

pub(super) struct Landmarks {
    /// Until all of its pictures are painted.
    album: Option<Album>,
    climate: GpuBuffer,
    /// How the buildings are drawn, and their shadows.
    materials: [MeshBasicMaterial; 2],
    /// The same with the shape of each kind.
    kinds: Vec<(Arc<BufferGeometry>, [Arc<Material>; 2])>,
    root: Object3D,
    seed: u32,
    known: HashMap<Room, Vec<Object3D>>,
    /// Where one came down, with the seed.
    fallen: HashSet<(u32, Room)>,
}

/// The corners of a shape, with where each is once more in place of its normal.
fn mesh(shape: &Shape) -> Result<BufferGeometry, String> {
    let points = shape.positions.as_chunks::<3>().0;
    let points: Vec<_> = points.iter().flat_map(|&[x, up, y]| [x, up, -y]).collect();
    let mut mesh = BufferGeometry::default();
    for name in ["position", "normal"] {
        let data = BufferAttribute::new(points.clone(), 3, false).map_err(|e| e.to_string())?;
        mesh.set_attribute(name, Attribute::F32(data));
    }
    mesh.set_index(Some(shape.indices.clone()));
    Ok(mesh)
}

impl Landmarks {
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
{}
{}
{shade}",
                SHEET[0] * KINDS.len() / SHEET[1],
                KINDS.len(),
                include_str!("climate.wgsl"),
                include_str!("landmark/shape.wgsl"),
            )
        };
        let [building, shadow] = [
            source(include_str!("landmark/building.wgsl")),
            source(include_str!("landmark/shadow.wgsl")),
        ];
        let (buffers, textures) = ([climate], [(&blank.view, &blank.sampler)]);
        let program =
            |source| ShaderProgram::with_textures(gpu.renderer(), source, &buffers, &textures);
        let (building, shadow) = futures_util::try_join!(program(&building), program(&shadow))
            .map_err(|e| e.to_string())?;
        // One is seen through another part of itself nowhere, for it is drawn with its depth.
        let materials = [building, shadow].map(|program| {
            let mut mat = MeshBasicMaterial::default();
            mat.properties.fog = false;
            mat.properties.side = Side::Double;
            mat.properties.transparent = true;
            mat.properties.vertex_program = Some(Arc::new(program));
            mat
        });
        let climate = GpuBuffer {
            buffer: climate.buffer.clone(),
            access: climate.access,
        };
        Ok(Box::new(move |gpu| {
            Ok(Self {
                album: Some(Album::default()),
                climate,
                materials,
                kinds: Vec::new(),
                root: gpu.insert_group(),
                seed: 0,
                known: HashMap::new(),
                fallen: HashSet::new(),
            })
        }))
    }

    /// Paint one more building, and put all of them on the graphics card after the last one.
    fn paint(&mut self, gpu: &GpuApp) -> Result<(), String> {
        let Some(album) = &mut self.album else {
            return Ok(());
        };
        if album.paint() {
            return Ok(());
        }
        let pixels = std::mem::take(&mut album.pixels);
        let shapes = std::mem::take(&mut album.shapes);
        self.album = None;
        let picture = picture(SHEET, pixels)?;
        let picture = gpu
            .renderer()
            .upload_texture(&picture)
            .map_err(|e| e.to_string())?;
        for mat in &mut self.materials {
            let program = mat.properties.vertex_program.as_mut();
            program
                .and_then(Arc::get_mut)
                .ok_or("the buildings are drawn before they are painted")?
                .rebind(
                    gpu.renderer(),
                    &[&self.climate],
                    &[(&picture.view, &picture.sampler)],
                )
                .map_err(|e| e.to_string())?;
        }
        for (row, shape) in shapes.iter().enumerate() {
            let looks = self.materials.each_ref().map(|mat| {
                let mut mat = mat.clone();
                mat.properties.vertex_uniforms[0] = [row as f32, shape.reach, shape.tall, 0.];
                Arc::new(Material::Basic(mat))
            });
            self.kinds.push((Arc::new(mesh(shape)?), looks));
        }
        Ok(())
    }

    /// So much is left of the building of a room. Once most of it came down it is not shown
    /// from afar either.
    pub fn heed(
        &mut self,
        gpu: &mut GpuApp,
        ctx: &PitRoomContext,
        left: f32,
    ) -> Result<(), String> {
        let room = (ctx.x, ctx.y);
        let news = if left < 0.5 {
            self.fallen.insert((ctx.seed, room))
        } else {
            self.fallen.remove(&(ctx.seed, room))
        };
        if news && ctx.seed == self.seed {
            for item in self.known.remove(&room).into_iter().flatten() {
                gpu.dispose(item).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    /// Keep the buildings around the hero's room, where the axes begin.
    pub fn follow(&mut self, gpu: &mut GpuApp, ctx: &PitRoomContext) -> Result<(), String> {
        self.paint(gpu)?;
        if self.album.is_some() {
            return Ok(());
        }
        let here = (ctx.x, ctx.y);
        let far = |&(x, y): &Room| {
            let (x, y) = (x - here.0, y - here.1);
            x.abs().max(y.abs()) > REACH + 4
        };
        let old = self.seed != ctx.seed;
        self.seed = ctx.seed;
        self.fallen
            .retain(|(seed, room)| *seed == ctx.seed && !far(room));
        for (_, items) in self.known.extract_if(|room, _| old || far(room)) {
            for item in items {
                gpu.dispose(item).map_err(|e| e.to_string())?;
            }
        }
        let missing: Vec<_> = around(here)
            .filter(|room| !self.known.contains_key(room))
            .take(PACE)
            .collect();
        for room in missing {
            let items = self.build(gpu, room)?;
            self.known.insert(room, items);
        }
        let scene = gpu.scene_mut();
        let root = scene.get_mut(self.root).map_err(|e| e.to_string())?;
        root.position = Vector3::new(-f64::from(here.0), 0., f64::from(here.1)) * ROOM;
        Ok(())
    }

    fn build(&self, gpu: &mut GpuApp, room: Room) -> Result<Vec<Object3D>, String> {
        if self.fallen.contains(&(self.seed, room)) {
            return Ok(Vec::new());
        }
        let Some(site) = ruin::building(self.seed, room) else {
            return Ok(Vec::new());
        };
        let Some(kind) = KINDS.iter().position(|&kind| kind == site.what) else {
            return Ok(Vec::new());
        };
        let (shape, looks) = &self.kinds[kind];
        let spawn = |(look, name): (&Arc<Material>, &str)| {
            let (shape, look) = (Arc::clone(shape), Arc::clone(look));
            let item = gpu
                .spawn_with_material(self.root, shape, look, Default::default())
                .map_err(|e| e.to_string())?;
            let node = gpu.scene_mut().get_mut(item).map_err(|e| e.to_string())?;
            node.name = name.into();
            let [x, y] = site.at.map(f64::from);
            node.position = Vector3::new(
                f64::from(room.0) * ROOM + x,
                0.,
                -f64::from(room.1) * ROOM - y,
            );
            node.quaternion = Quaternion::from_rotation_y(f64::from(site.turn) * FRAC_PI_2);
            node.cast_shadow = false;
            node.receive_shadow = false;
            Ok(item)
        };
        looks
            .iter()
            .zip(["Far building", "Its shadow"])
            .map(spawn)
            .collect()
    }
}

const ROOM: f64 = ROOM_SIZE as f64;
