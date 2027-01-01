//! The buildings of the rooms that are too far off to be drawn: the shape of each
//! (landmark.rs) where it stands, the blocks of a town (architecture/city/far.rs), and their
//! shadows.
use super::{
    grove::{around, picture, Room, PACE, REACH},
    *,
};
use crate::architecture::city::far;
use crate::landmark::{tints, Album, Shape, DOORS, KINDS, SHEET};
use distributed_game_three::three_rs_wasm::material::MeshBasicMaterial;
use distributed_game_world::masonry::{Building, House};
use game_sim::mobpit::{city::Damage, ruin};
use std::f64::consts::FRAC_PI_2;

pub(super) struct Landmarks {
    /// Until all of its pictures are painted.
    album: Option<Album>,
    climate: GpuBuffer,
    /// How shadows are drawn, buildings that stand alone, and blocks of a town.
    materials: [MeshBasicMaterial; 3],
    /// The shape of each kind, how it is drawn, and its shadow.
    kinds: Vec<(Arc<BufferGeometry>, Looks)>,
    block: Option<Looks>,
    root: Object3D,
    seed: u32,
    known: HashMap<Room, Vec<Object3D>>,
    /// Where one came down that was seen, with the seed.
    fallen: HashSet<(u32, Room)>,
    /// What is damaged in the towns, in the same way.
    streets: HashMap<(u32, Room), Damage>,
}

type Looks = [Arc<Material>; 2];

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

fn block_mesh(block: far::Far) -> Result<BufferGeometry, String> {
    let north = |points: Vec<f32>| -> Vec<f32> {
        let points = points.as_chunks::<3>().0;
        points.iter().flat_map(|&[x, up, y]| [x, up, -y]).collect()
    };
    let mut mesh = BufferGeometry::default();
    for (name, data, wide) in [
        ("position", north(block.positions), 3),
        ("normal", north(block.normals), 3),
        ("uv", block.uv, 2),
        ("uv1", block.panes, 2),
        ("color", block.colors, 3),
    ] {
        let data = BufferAttribute::new(data, wide, false).map_err(|e| e.to_string())?;
        mesh.set_attribute(name, Attribute::F32(data));
    }
    mesh.set_index(Some(block.indices));
    Ok(mesh)
}

/// The look of something that reaches so far from its middle (m), and that of its shadow.
fn looks([shadow, own]: [&MeshBasicMaterial; 2], row: f32, reach: f32, tall: f32) -> Looks {
    [own, shadow].map(|mat| {
        let mut mat = mat.clone();
        let [r, g, b] = DOORS;
        mat.properties.vertex_uniforms[..4].copy_from_slice(&[
            [row, reach, tall, 0.],
            [1.; 4],
            [1.; 4],
            [r, g, b, 1.],
        ]);
        Arc::new(Material::Basic(mat))
    })
}

/// The same in the colours of a house.
fn painted(looks: &Looks, house: &House) -> Looks {
    let [own, shadow] = looks;
    let mut own = Material::clone(own);
    if let Material::Basic(mat) = &mut own {
        for (to, [r, g, b]) in mat.properties.vertex_uniforms[1..]
            .iter_mut()
            .zip(tints(house))
        {
            *to = [r, g, b, 1.];
        }
    }
    [Arc::new(own), Arc::clone(shadow)]
}

/// The house in the pictures that stands for this one: with its fence and its storeys.
fn like(house: &House) -> House {
    let plain = if house.lift() > 0 {
        House::PLAIN.higher()
    } else {
        House::PLAIN
    };
    House {
        fenced: house.fenced,
        ..plain
    }
}

/// How much larger a house is than the one in the pictures. One that is built the other way
/// round is its mirror image.
fn scale(house: &House) -> Vector3 {
    let [own, plain] = [house, &like(house)].map(|h| {
        let [long, deep] = h.size();
        [long, h.tall(), deep].map(f64::from)
    });
    let [x, up, y] = std::array::from_fn(|k| own[k] / plain[k]);
    Vector3::new(if house.mirrored { -x } else { x }, up, y)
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
        let [shadow, building, block] = [
            source(concat!(
                include_str!("country.wgsl"),
                include_str!("landmark/shadow.wgsl")
            )),
            source(include_str!("landmark/building.wgsl")),
            source(include_str!("landmark/block.wgsl")),
        ];
        let (buffers, textures) = ([climate], [(&blank.view, &blank.sampler)]);
        let program =
            |source| ShaderProgram::with_textures(gpu.renderer(), source, &buffers, &textures);
        let (shadow, building, block) =
            futures_util::try_join!(program(&shadow), program(&building), program(&block))
                .map_err(|e| e.to_string())?;
        // One is seen through another part of itself nowhere, for it is drawn with its depth.
        let mut materials = [shadow, building, block].map(|program| {
            let mut mat = MeshBasicMaterial::default();
            mat.properties.fog = false;
            mat.properties.side = Side::Double;
            mat.properties.transparent = true;
            mat.properties.vertex_program = Some(Arc::new(program));
            mat
        });
        materials[2].properties.vertex_colors = true;
        // Parts of a shadow that lie on each other cover the same share of a pixel, once.
        materials[0].properties.transparent = false;
        materials[0].properties.alpha_to_coverage = true;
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
                block: None,
                root: gpu.insert_group(),
                seed: 0,
                known: HashMap::new(),
                fallen: HashSet::new(),
                streets: HashMap::new(),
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
        let [shadow, building, block] = &self.materials;
        for (row, shape) in shapes.iter().enumerate() {
            let looks = looks([shadow, building], row as f32, shape.reach, shape.tall);
            self.kinds.push((Arc::new(mesh(shape)?), looks));
        }
        self.block = Some(looks([shadow, block], 0., 0.5 * ROOM_SIZE, 0.));
        Ok(())
    }

    fn forget(&mut self, gpu: &mut GpuApp, ctx: &PitRoomContext) -> Result<(), String> {
        if ctx.seed == self.seed {
            for item in self.known.remove(&(ctx.x, ctx.y)).into_iter().flatten() {
                gpu.dispose(item).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    /// This is damaged in a block of a town.
    pub fn heed_street(
        &mut self,
        gpu: &mut GpuApp,
        ctx: &PitRoomContext,
        damage: &Damage,
    ) -> Result<(), String> {
        let old = self.streets.entry((ctx.seed, (ctx.x, ctx.y))).or_default();
        if old.same_structure(damage) {
            return Ok(());
        }
        old.clone_from(damage);
        self.forget(gpu, ctx)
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
        if news {
            self.forget(gpu, ctx)?;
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
        // One may come back to what is out of sight now.
        self.fallen.retain(|(seed, _)| *seed == ctx.seed);
        self.streets.retain(|(seed, _), _| *seed == ctx.seed);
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
        let mut items = Vec::new();
        let damage = self.streets.get(&(self.seed, room));
        let block = far::block(self.seed, room, damage.unwrap_or(&Damage::default()));
        if let (Some(block), Some(looks)) = (block, &self.block) {
            let block = Arc::new(block_mesh(block)?);
            let still = Vector3::new(1., 1., 1.);
            items.extend(self.place(gpu, room, ([0.; 2], 0, still), &block, looks)?);
        }
        let site = ruin::building(self.seed, room);
        let site = site.filter(|_| !self.fallen.contains(&(self.seed, room)));
        if let Some(site) = site {
            let house = match site.what {
                Building::House(house) => Some(house),
                _ => None,
            };
            let what = house.map_or(site.what, |house| Building::House(like(&house)));
            let kind = KINDS.iter().position(|&kind| kind == what);
            if let Some((shape, looks)) = kind.map(|kind| &self.kinds[kind]) {
                let own = house.map(|house| painted(looks, &house));
                let scale = house.map_or(Vector3::new(1., 1., 1.), |house| scale(&house));
                let looks = own.as_ref().unwrap_or(looks);
                items.extend(self.place(gpu, room, (site.at, site.turn, scale), shape, looks)?);
            }
        }
        Ok(items)
    }

    /// Put something with its shadow into a room, turned by so many quarters.
    fn place(
        &self,
        gpu: &mut GpuApp,
        room: Room,
        ([x, y], turn, scale): ([f32; 2], u8, Vector3),
        shape: &Arc<BufferGeometry>,
        looks: &Looks,
    ) -> Result<[Object3D; 2], String> {
        let mut items = [self.root; 2];
        for (item, look) in items.iter_mut().zip(looks) {
            let (shape, look) = (Arc::clone(shape), Arc::clone(look));
            *item = gpu
                .spawn_with_material(self.root, shape, look, Default::default())
                .map_err(|e| e.to_string())?;
            let node = gpu.scene_mut().get_mut(*item).map_err(|e| e.to_string())?;
            node.name = "Far building".into();
            node.position = Vector3::new(
                f64::from(room.0) * ROOM + f64::from(x),
                0.,
                -f64::from(room.1) * ROOM - f64::from(y),
            );
            node.quaternion = Quaternion::from_rotation_y(f64::from(turn) * FRAC_PI_2);
            node.scale = scale;
            node.cast_shadow = false;
            node.receive_shadow = false;
        }
        Ok(items)
    }
}

const ROOM: f64 = ROOM_SIZE as f64;
