//! Motion for submitted poses. Keep two compact pose tables, alternating
//! palette buffers so the GPU never needs to send us a transformed vertex.

use super::{
    error, from_three, geometry, GpuApp, GpuError, GpuNode, Matrix4, Renderer, Scene,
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
            // A whole-mesh registration supersedes any pending slices.
            pass.objects.parts.remove(&root);
            pass.objects.roots.insert(root);
        }
    }

    /// Schedule one moving part of an otherwise static mesh for the next
    /// presentation. Use disjoint triangle index ranges. Repeated requests
    /// before presentation coalesce. Omit the call once the part is at rest.
    ///
    /// A stationary part has no previous motion coverage. On the first change,
    /// reject what it used to cover, using its previous absolute Y-up bounds.
    /// Later frames use the actual previous pose and silhouette.
    pub fn track_motion_part(
        &mut self,
        mesh: GpuNode,
        range: Range<u32>,
        center: crate::Vec3,
        half: crate::Vec3,
    ) {
        let Some(pass) = &mut self.temporal else {
            return;
        };
        if range.is_empty() || pass.objects.roots.contains(&mesh) {
            return;
        }
        let parts = pass.objects.parts.entry(mesh).or_default();
        if parts.pending.contains(&range) {
            return;
        }
        let first = !parts.previous.contains(&range);
        parts.pending.push(range);
        if first {
            self.invalidate_temporal_region(center, half);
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
        self.register_displacement(programs, deform, None)
            .await
            .map(|_| ())
    }

    /// Like [`Self::register_motion_shader`], with a shared, immutable
    /// lookup table for meshes without position morphs. Bind a storage
    /// buffer from this device. WGSL reads its words as `deltas: array<u32>`.
    /// Both poses read the same table, so keep varying inputs in `u.custom`.
    /// Returns false without allocating when temporal sampling is off.
    ///
    /// # Errors
    ///
    /// Returns a validation error for an incompatible shader or binding.
    /// Registration is atomic so a failed optional shader keeps rigid motion.
    pub async fn register_motion_shader_with_table(
        &mut self,
        programs: &[&Arc<ShaderProgram>],
        deform: &str,
        table: &wgpu::Buffer,
    ) -> Result<bool, GpuError> {
        self.register_displacement(programs, deform, Some(table))
            .await
    }

    async fn register_displacement(
        &mut self,
        programs: &[&Arc<ShaderProgram>],
        deform: &str,
        table: Option<&wgpu::Buffer>,
    ) -> Result<bool, GpuError> {
        let Some(pass) = &mut self.temporal else {
            return Ok(false);
        };
        let objects = &mut pass.objects;
        let device = &self.renderer.device;
        let pipeline = objects.pipeline(device, deform).await?;
        let table = if let Some(buffer) = table {
            device.push_error_scope(wgpu::ErrorFilter::Validation);
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Motion lookup table"),
                layout: &objects.mesh_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                }],
            });
            if let Some(e) = device.pop_error_scope().await {
                return Err(GpuError(e.to_string()));
            }
            Some(group)
        } else {
            None
        };
        objects
            .programs
            .retain(|_, entry| entry.source.strong_count() > 0);
        for program in programs {
            objects.programs.insert(
                Arc::as_ptr(program),
                Displacement {
                    source: Arc::downgrade(program),
                    pipeline: pipeline.clone(),
                    table: table.clone(),
                },
            );
        }
        Ok(true)
    }

    /// Share an existing motion pipeline with a new material that uses
    /// identical vertex displacement and custom uniforms. Switching only
    /// fragment shading need not trigger a second pipeline compilation.
    pub fn reuse_motion_shader(
        &mut self,
        source: &Arc<ShaderProgram>,
        replacement: &Arc<ShaderProgram>,
    ) {
        let Some(pass) = &mut self.temporal else {
            return;
        };
        let programs = &mut pass.objects.programs;
        if let Some(entry) = programs.get(&Arc::as_ptr(source)) {
            programs.insert(
                Arc::as_ptr(replacement),
                Displacement {
                    source: Arc::downgrade(replacement),
                    pipeline: entry.pipeline.clone(),
                    table: entry.table.clone(),
                },
            );
        }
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
    instances: Range<u32>,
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

    /// True if a larger GPU buffer invalidated our cached bind groups.
    fn submit(&mut self, renderer: &Renderer) -> Result<bool, GpuError> {
        let bytes = bytemuck::cast_slice(&self.rows);
        let grew = bytes.len() > self.buffer.size() as usize;
        if grew {
            let size = (bytes.len() as u64).next_power_of_two();
            if size > u64::from(renderer.device.limits().max_storage_buffer_binding_size) {
                return Err(GpuError("Too many temporal pose rows".into()));
            }
            self.buffer = Self::allocate(&renderer.device, size);
        }
        if !bytes.is_empty() {
            renderer.queue.write_buffer(&self.buffer, 0, bytes);
        }
        Ok(grew)
    }
}

struct Frame {
    poses: HashMap<Key, Submitted>,
    palette: Stream<[f32; 4]>,
    bindings: Option<wgpu::BindGroup>,
}

impl Frame {
    fn new(device: &wgpu::Device) -> Self {
        Self {
            poses: HashMap::new(),
            palette: Stream::new(device),
            bindings: None,
        }
    }

    fn pack(
        &mut self,
        scene: &Scene,
        node: &Node,
        morphs: u32,
        stride: u32,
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
        // Do not visit an unused tail of facial morphs in both vertex poses.
        let weights = &node.morph_weights[..node.morph_weights.len().min(morphs as usize)];
        let morphs = weights
            .iter()
            .rposition(|&w| w != 0.)
            .map_or(0, |i| i as u32 + 1);
        for i in 0..morphs.div_ceil(4) as usize {
            rows.push(std::array::from_fn(|k| {
                node.morph_weights.get(i * 4 + k).copied().unwrap_or(0.) as f32
            }));
        }
        Ok([first, count, morphs, stride])
    }
}

#[derive(Default)]
struct Parts {
    previous: Vec<Range<u32>>,
    pending: Vec<Range<u32>>,
}

struct Displacement {
    source: Weak<ShaderProgram>,
    pipeline: wgpu::RenderPipeline,
    table: Option<wgpu::BindGroup>,
}

pub(super) struct Objects {
    roots: HashSet<GpuNode>,
    parts: HashMap<GpuNode, Parts>,
    stack: Vec<GpuNode>,
    geometry: HashMap<MeshKey, geometry::Geometry>,
    programs: HashMap<MaterialKey, Displacement>,
    previous: Frame,
    current: Frame,
    poses: Stream<Pair>,
    draws: Vec<Draw>,
    mesh_layout: wgpu::BindGroupLayout,
    no_morphs: wgpu::BindGroup,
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
            targets: &super::motion_formats(),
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
            parts: HashMap::new(),
            stack: Vec::new(),
            geometry: HashMap::new(),
            programs: HashMap::new(),
            previous: Frame::new(device),
            current: Frame::new(device),
            poses: Stream::new(device),
            draws: Vec::new(),
            no_morphs: geometry::morph_group(device, &mesh_layout, &[0; 4]),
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
        self.stack.clear();
        // A tracked mesh may live in a room currently hidden by streaming.
        let mut queue = |root| {
            let Ok(node) = scene.get(root) else {
                return false;
            };
            let mut parent = node.parent();
            while let Some(id) = parent {
                let Ok(node) = scene.get(id) else {
                    return false;
                };
                if !node.visible {
                    return true;
                }
                parent = node.parent();
            }
            self.stack.push(root);
            true
        };
        self.roots.retain(|&root| queue(root));
        self.parts
            .retain(|&node, parts| !parts.pending.is_empty() && queue(node));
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
            let displacement = self.programs.get(&program);
            let moving = displacement.is_some();
            if displacement.is_some_and(|entry| entry.table.is_some())
                && mesh.geometry.morph_attributes.contains_key("position")
            {
                return Err(GpuError(
                    "Position morphs and a motion lookup table share one binding".into(),
                ));
            }
            // Instance attributes supplied only by a custom shader have no
            // scene transform to match. Keep their depth-derived velocity.
            if node.instances.is_empty() && mesh.geometry.instance_count.is_some() {
                continue;
            }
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
                let geometry = &self.geometry[&key];
                let morphs = geometry.morphs;
                let data = if let Some(data) = palette {
                    data
                } else {
                    let data = self.current.pack(scene, node, morphs, geometry.stride)?;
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
                let instance = self.poses.rows.len() as u32;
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
                // Each pose occupies one storage row. Submit adjacent uses
                // of the same immutable mesh with a single instanced draw.
                let ranges = self
                    .parts
                    .get(&id)
                    .map_or(std::slice::from_ref(&range), |p| p.pending.as_slice());
                for part in ranges {
                    let range = part.start.max(range.start)..part.end.min(range.end);
                    if range.is_empty() {
                        continue;
                    }
                    if let Some(last) = self.draws.last_mut().filter(|last| {
                        last.mesh == key
                            && last.program == program
                            && last.range == range
                            && last.instances.end == instance
                    }) {
                        last.instances.end += 1;
                    } else {
                        self.draws.push(Draw {
                            mesh: key,
                            program,
                            range,
                            instances: instance..instance + 1,
                        });
                    }
                }
                stats.matches += u32::from(old.is_some());
                stats.custom += u32::from(moving);
                stats.deformed += u32::from(moving || data[1] > 0 || morphs > 0);
            }
        }
        stats.draws = self.poses.rows.len() as u32;
        stats.commands = self.draws.len() as u32;
        stats.geometry_bytes = self.geometry.values().map(|mesh| mesh.bytes).sum();
        if self.draws.is_empty() {
            return Ok(());
        }
        let poses_grew = self.poses.submit(renderer)?;
        let palette_grew = self.current.palette.submit(renderer)?;
        if poses_grew || palette_grew {
            self.current.bindings = None;
            self.previous.bindings = None;
        }
        // Alternating current and previous palettes need only two groups.
        if self.current.bindings.is_some() {
            return Ok(());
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
        self.current.bindings = Some(group);
        Ok(())
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        let Some(group) = &self.current.bindings else {
            return;
        };
        let mut active = None;
        let mut morphs = None;
        for draw in &self.draws {
            let displacement = self.programs.get(&draw.program);
            let pipeline = displacement.map_or(&self.rigid, |entry| &entry.pipeline);
            if active != Some(pipeline) {
                pass.set_pipeline(pipeline);
                if active.is_none() {
                    pass.set_bind_group(1, group, &[]);
                }
                active = Some(pipeline);
            }
            let mesh = &self.geometry[&draw.mesh];
            let deltas = displacement
                .and_then(|entry| entry.table.as_ref())
                .or(mesh.deltas.as_ref())
                .unwrap_or(&self.no_morphs);
            if morphs != Some(deltas) {
                pass.set_bind_group(2, deltas, &[]);
                morphs = Some(deltas);
            }
            mesh.draw(pass, draw.range.clone(), draw.instances.clone());
        }
    }

    pub fn presented(&mut self) {
        std::mem::swap(&mut self.previous, &mut self.current);
        for parts in self.parts.values_mut() {
            std::mem::swap(&mut parts.previous, &mut parts.pending);
            parts.pending.clear();
        }
    }
}
