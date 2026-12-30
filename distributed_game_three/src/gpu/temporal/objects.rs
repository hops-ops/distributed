//! Motion for submitted poses. Keep two compact pose tables, alternating
//! palette buffers so the GPU never needs to send us a transformed vertex.

use super::{
    error, from_three, geometry, photo, GpuApp, GpuError, GpuNode, Matrix4, Renderer, Scene,
    TemporalStats, Vector3,
};
use crate::temporal::history::teleported;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::{Arc, Weak};
use three_rs_wasm::geometry::BufferGeometry;
use three_rs_wasm::material::Material;
use three_rs_wasm::math::Frustum;
use three_rs_wasm::scene::{Node, NodeKind};
use three_rs_wasm::shader::ShaderProgram;

type MaterialKey = *const ShaderProgram;
type MeshKey = *const BufferGeometry;
type Key = (GpuNode, usize);

impl GpuApp {
    /// Include a moving subtree in object velocity. Removed handles expire
    /// automatically. Insert a new root for an entity with a new identity.
    /// The pass follows opaque, depth-writing triangle meshes. Leave static
    /// rooms to depth reprojection and register the player or vehicle roots.
    pub fn track_motion(&mut self, root: GpuNode) {
        if let Some(pass) = &mut self.temporal {
            pass.objects.roots.insert(root);
        }
    }

    /// Reuse a material's displacement in the motion pass. Supply the WGSL
    /// `deform(position, normal, uv)` used for shadow depth, including its
    /// helpers. It may access the sixteen per-material `u.custom` rows.
    /// The renderer runs it once for each pose, after skeletal animation.
    ///
    /// # Errors
    ///
    /// Returns a device validation error for incompatible WGSL.
    pub async fn register_motion_shader(
        &mut self,
        programs: &[&Arc<ShaderProgram>],
        deform: &str,
    ) -> Result<(), GpuError> {
        if let Some(pass) = &mut self.temporal {
            let objects = &mut pass.objects;
            let pipeline = objects.pipeline(&self.renderer.device, deform).await?;
            objects
                .programs
                .retain(|_, (program, _)| program.strong_count() > 0);
            for program in programs {
                objects.programs.insert(
                    Arc::as_ptr(program),
                    (Arc::downgrade(program), pipeline.clone()),
                );
            }
        }
        Ok(())
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Pose {
    clip: [f32; 16],
    custom: [[f32; 4]; 16],
    palette: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Pair {
    now: Pose,
    old: Pose,
    valid: [u32; 4],
}

struct Submitted {
    mesh: MeshKey,
    program: MaterialKey,
    position: Vector3,
    pose: Pose,
}

struct Draw {
    mesh: MeshKey,
    program: MaterialKey,
    range: Range<u32>,
}

struct Stream<T> {
    buffer: wgpu::Buffer,
    rows: Vec<T>,
}

impl<T: bytemuck::Pod> Stream<T> {
    fn allocate(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Temporal pose storage"),
            size,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn new(device: &wgpu::Device) -> Self {
        Self {
            buffer: Self::allocate(device, size_of::<T>() as u64),
            rows: Vec::new(),
        }
    }

    fn submit(&mut self, renderer: &Renderer) -> Result<(), GpuError> {
        let bytes = bytemuck::cast_slice(&self.rows);
        if bytes.len() > self.buffer.size() as usize {
            let size = (bytes.len() as u64).next_power_of_two();
            if size > u64::from(renderer.device.limits().max_storage_buffer_binding_size) {
                return Err(GpuError("Too many temporal pose rows".into()));
            }
            self.buffer = Self::allocate(&renderer.device, size);
        }
        if !bytes.is_empty() {
            renderer.queue.write_buffer(&self.buffer, 0, bytes);
        }
        Ok(())
    }
}

struct Frame {
    poses: HashMap<Key, Submitted>,
    palette: Stream<[f32; 4]>,
}

impl Frame {
    fn new(device: &wgpu::Device) -> Self {
        Self {
            poses: HashMap::new(),
            palette: Stream::new(device),
        }
    }

    fn pack(
        &mut self,
        scene: &Scene,
        node: &Node,
        morphs: u32,
        vertices: usize,
    ) -> Result<[u32; 4], GpuError> {
        let rows = &mut self.palette.rows;
        let first = rows.len() as u32;
        if let Some(skin) = &node.skin {
            let inverse = node.matrix_world.inverse();
            for (&joint, bind) in skin.joints.iter().zip(&skin.inverse_bind_matrices) {
                let matrix = inverse * scene.get(joint).map_err(error)?.matrix_world * *bind;
                rows.extend(matrix.as_mat4().to_cols_array_2d());
            }
        }
        let count = (rows.len() as u32 - first) / 4;
        for i in 0..morphs.div_ceil(4) as usize {
            rows.push(std::array::from_fn(|k| {
                node.morph_weights.get(i * 4 + k).copied().unwrap_or(0.) as f32
            }));
        }
        Ok([first, count, morphs, vertices as u32])
    }
}

pub(super) struct Objects {
    roots: HashSet<GpuNode>,
    stack: Vec<GpuNode>,
    geometry: HashMap<MeshKey, geometry::Geometry>,
    programs: HashMap<MaterialKey, (Weak<ShaderProgram>, wgpu::RenderPipeline)>,
    previous: Frame,
    current: Frame,
    poses: Stream<Pair>,
    draws: Vec<Draw>,
    mesh_layout: wgpu::BindGroupLayout,
    pose_layout: wgpu::BindGroupLayout,
    layout: wgpu::PipelineLayout,
    rigid: wgpu::RenderPipeline,
}

fn storage_layout(device: &wgpu::Device, count: u32) -> wgpu::BindGroupLayout {
    let entries = (0..count)
        .map(|binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        })
        .collect::<Vec<_>>();
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("Temporal pose inputs"),
        entries: &entries,
    })
}

async fn pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    deform: &str,
) -> Result<wgpu::RenderPipeline, GpuError> {
    device.push_error_scope(wgpu::ErrorFilter::Validation);
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Temporal object motion"),
        source: wgpu::ShaderSource::Wgsl(
            [
                include_str!("../temporal.wgsl"),
                include_str!("objects.wgsl"),
                deform,
            ]
            .join("\n")
            .into(),
        ),
    });
    let result = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Temporal object motion"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("moving"),
            compilation_options: Default::default(),
            buffers: &[geometry::layout()],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("object_motion"),
            compilation_options: Default::default(),
            targets: &[Some(photo::FORMAT.into())],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview: None,
        cache: None,
    });
    if let Some(e) = device.pop_error_scope().await {
        return Err(GpuError(e.to_string()));
    }
    Ok(result)
}

impl Objects {
    pub async fn new(
        device: &wgpu::Device,
        view_layout: &wgpu::BindGroupLayout,
    ) -> Result<Self, GpuError> {
        let pose_layout = storage_layout(device, 3);
        let mesh_layout = storage_layout(device, 1);
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Temporal object motion"),
            bind_group_layouts: &[view_layout, &pose_layout, &mesh_layout],
            push_constant_ranges: &[],
        });
        let rigid = pipeline(
            device,
            &layout,
            "fn deform(p:vec3f, n:vec3f, uv:vec2f)->vec3f{return p;}",
        )
        .await?;
        Ok(Self {
            roots: HashSet::new(),
            stack: Vec::new(),
            geometry: HashMap::new(),
            programs: HashMap::new(),
            previous: Frame::new(device),
            current: Frame::new(device),
            poses: Stream::new(device),
            draws: Vec::new(),
            mesh_layout,
            pose_layout,
            layout,
            rigid,
        })
    }

    async fn pipeline(
        &self,
        device: &wgpu::Device,
        deform: &str,
    ) -> Result<wgpu::RenderPipeline, GpuError> {
        pipeline(device, &self.layout, deform).await
    }

    pub fn prepare(
        &mut self,
        renderer: &Renderer,
        source: (&Scene, GpuNode),
        clip: Matrix4,
        origin: Vector3,
        restart: bool,
        stats: &mut TemporalStats,
    ) -> Result<(), GpuError> {
        let (scene, camera) = source;
        let layers = scene.get(camera).map_err(error)?.layers;
        let frustum = Frustum::from_projection(clip);
        self.current.poses.clear();
        self.current.palette.rows.clear();
        self.draws.clear();
        self.poses.rows.clear();
        self.geometry.retain(|_, geo| geo.source.strong_count() > 0);
        self.roots.retain(|&root| scene.get(root).is_ok());
        self.stack.clear();
        self.stack.extend(self.roots.iter().copied());
        while let Some(id) = self.stack.pop() {
            let node = scene.get(id).map_err(error)?;
            if !node.visible {
                continue;
            }
            self.stack.extend_from_slice(node.children());
            let NodeKind::Mesh(mesh) = &node.kind else {
                continue;
            };
            if !node.layers.test(layers)
                || mesh.materials.len() != 1
                || mesh.geometry.gpu_indirect.is_some()
                || mesh.geometry.indirect.is_some()
            {
                continue;
            }
            let material = &*mesh.materials[0];
            let p = material.properties();
            if !p.visible || !p.depth_write || !p.depth_test || p.transparent || p.wireframe {
                continue;
            }
            let (program, custom) = match material {
                Material::Shader(mat) => (Some(&mat.program), mat.uniforms),
                _ => (p.vertex_program.as_ref(), p.vertex_uniforms),
            };
            let program = program.map_or(std::ptr::null(), Arc::as_ptr);
            let moving = self.programs.contains_key(&program);
            let count = node
                .instance_count
                .map_or(node.instances.len().max(1), |n| n as usize);
            let range = geometry::range(&mesh.geometry, node.draw_range);
            if range.is_empty() {
                continue;
            }
            let key = Arc::as_ptr(&mesh.geometry);
            let mut palette = None;
            for i in 0..count {
                let model = node.instances.get(i).map_or(node.matrix_world, |instance| {
                    node.matrix_world * instance.matrix
                });
                if node.frustum_culled
                    && !moving
                    && node.skin.is_none()
                    && mesh
                        .geometry
                        .bounding_sphere
                        .is_some_and(|sphere| !frustum.intersects_sphere(sphere.transformed(model)))
                {
                    continue;
                }
                if self.current.poses.contains_key(&(id, i)) {
                    continue;
                }
                if let std::collections::hash_map::Entry::Vacant(entry) = self.geometry.entry(key) {
                    entry.insert(geometry::Geometry::new(
                        &renderer.device,
                        &self.mesh_layout,
                        &mesh.geometry,
                    )?);
                }
                let morphs = self.geometry[&key].morphs;
                let data = if let Some(data) = palette {
                    data
                } else {
                    let data =
                        self.current
                            .pack(scene, node, morphs, mesh.geometry.vertex_count())?;
                    palette = Some(data);
                    data
                };
                let position = origin + model.w_axis.truncate();
                let now = Pose {
                    clip: (clip * model).as_mat4().to_cols_array(),
                    custom,
                    palette: data,
                };
                let old = self.previous.poses.get(&(id, i)).filter(|prev| {
                    !restart
                        && prev.mesh == key
                        && prev.program == program
                        && !teleported(from_three(position), from_three(prev.position))
                });
                self.poses.rows.push(Pair {
                    now,
                    old: old.map_or(now, |prev| prev.pose),
                    valid: [u32::from(old.is_some()), 0, 0, 0],
                });
                self.current.poses.insert(
                    (id, i),
                    Submitted {
                        mesh: key,
                        program,
                        position,
                        pose: now,
                    },
                );
                self.draws.push(Draw {
                    mesh: key,
                    program,
                    range: range.clone(),
                });
                stats.matches += u32::from(old.is_some());
                stats.deformed += u32::from(moving || data[1] > 0 || morphs > 0);
            }
        }
        stats.draws = self.draws.len() as u32;
        self.poses.submit(renderer)?;
        self.current.palette.submit(renderer)
    }

    pub fn draw(&self, renderer: &Renderer, pass: &mut wgpu::RenderPass<'_>) {
        if self.draws.is_empty() {
            return;
        }
        let buffers = [
            &self.poses.buffer,
            &self.current.palette.buffer,
            &self.previous.palette.buffer,
        ];
        let group = renderer
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Temporal pose pair"),
                layout: &self.pose_layout,
                entries: &std::array::from_fn::<_, 3, _>(|i| wgpu::BindGroupEntry {
                    binding: i as u32,
                    resource: buffers[i].as_entire_binding(),
                }),
            });
        pass.set_bind_group(1, &group, &[]);
        for (i, draw) in self.draws.iter().enumerate() {
            let pipeline = self
                .programs
                .get(&draw.program)
                .map_or(&self.rigid, |(_, p)| p);
            pass.set_pipeline(pipeline);
            self.geometry[&draw.mesh].draw(pass, draw.range.clone(), i as u32);
        }
    }

    pub fn presented(&mut self) {
        std::mem::swap(&mut self.previous, &mut self.current);
    }
}
