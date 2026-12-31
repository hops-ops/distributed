//! The chart feeds two indirect draws. Reject terrain tiles outside the
//! view and compact the forest against a small depth map of the ridges.
//! The forest shadow atlas always uses the full source, including trees
//! outside the camera frustum.
use super::*;
use distributed_game_three::{
    gpu::visibility::{CullView, DepthPyramid, InstanceSelector},
    wgpu,
};
use scenery::ridges::Ridges;
use std::cell::Cell;

#[derive(Clone, Copy, PartialEq)]
struct Selection {
    clip: [f32; 16],
    size: [u32; 2],
    grove: [u32; 2],
    minimum: f32,
    enabled: bool,
    occlude: bool,
}

struct Land {
    ridges: Ridges,
    bindings: wgpu::BindGroup,
    vertices: u32,
}

impl Land {
    /// Cover all four near corners with a small margin for jitter and
    /// conversion of the final camera matrix to single precision.
    fn clear(&self, camera: &clip::View) -> bool {
        let inverse = camera.projection.inverse();
        let mut radius = 0_f64;
        for x in [-1.02, 1.02] {
            for y in [-1.02, 1.02] {
                let near = inverse.project_point3(V::new(x, y, 0.));
                if !near.is_finite() {
                    return false;
                }
                radius = radius.max(camera.eye.distance(near));
            }
        }
        self.ridges.clear(camera.eye.to_array(), radius + 0.04)
    }
}

pub(super) struct Visibility {
    pub ground: InstanceSelector,
    pub forest: InstanceSelector,
    camera: GpuBuffer,
    occluders: wgpu::RenderPipeline,
    land: Option<Land>,
    target: wgpu::TextureView,
    depth: DepthPyramid,
    last: Option<Selection>,
    sample: Sample,
}

impl Visibility {
    pub async fn new(
        gpu: &GpuApp,
        chart: &chart::Chart,
        forest: &GpuBuffer,
        patch: &[u32],
        fir: &[u32],
    ) -> Result<Self, String> {
        let renderer = gpu.renderer();
        let device = &renderer.device;
        let camera = GpuBuffer::zeroed(renderer, 64, BufferAccess::Uniform).map_err(error)?;
        let ground = InstanceSelector::new(renderer, &chart.patches, 1, patch.len() as u32, None)
            .await
            .map_err(error)?;
        let extent = [512, 288];
        let target = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("Island occluders"),
                size: wgpu::Extent3d {
                    width: extent[0],
                    height: extent[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Depth32Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        // Four levels cover distant trees with one dispatch. Very close
        // crowns spanning more than two cells per axis stay visible.
        let depth = DepthPyramid::with_max_levels(device, &target, extent, 4)
            .await
            .map_err(error)?;
        let forest = InstanceSelector::new(renderer, forest, 4, fir.len() as u32, Some(&depth))
            .await
            .map_err(error)?;

        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Island occluders"),
            source: wgpu::ShaderSource::Wgsl(include_str!("occluders.wgsl").into()),
        });
        let occluders = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Island occluders"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::Less,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            fragment: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        if let Some(err) = device.pop_error_scope().await {
            return Err(format!("Island occluders: {err}"));
        }
        Ok(Self {
            ground,
            forest,
            camera,
            occluders,
            land: None,
            target,
            depth,
            last: None,
            sample: Sample::new(device),
        })
    }

    pub fn bake(&mut self, gpu: &GpuApp, survey: &scenery::Survey) -> Result<(), String> {
        self.ground
            .set_bounds(gpu.renderer(), survey.patch_bounds())
            .map_err(error)?;
        self.forest
            .set_bounds(gpu.renderer(), survey.tree_bounds())
            .map_err(error)?;
        self.land = self.build_land(gpu, survey)?;
        self.last = None;
        self.sample = Sample::new(&gpu.renderer().device);
        Ok(())
    }

    fn build_land(&self, gpu: &GpuApp, survey: &scenery::Survey) -> Result<Option<Land>, String> {
        let (ridges, cells) = Ridges::build(survey);
        if cells.is_empty() {
            return Ok(None);
        }
        let renderer = gpu.renderer();
        let buffer = GpuBuffer::new(renderer, bytemuck::cast_slice(&cells), BufferAccess::Read)
            .map_err(error)?;
        let buffers = [&self.camera, &buffer];
        let bindings = renderer
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Island occluders"),
                layout: &self.occluders.get_bind_group_layout(0),
                entries: &std::array::from_fn::<_, 2, _>(|i| wgpu::BindGroupEntry {
                    binding: i as u32,
                    resource: buffers[i].buffer.as_entire_binding(),
                }),
            });
        Ok(Some(Land {
            ridges,
            bindings,
            vertices: cells.len() as u32 * 6,
        }))
    }

    pub fn stats(&self) -> [u32; 6] {
        self.sample.values.get()
    }

    pub fn draw(
        &mut self,
        gpu: &GpuApp,
        camera: &clip::View,
        tier: u8,
        lod: bool,
        grove: std::ops::Range<u32>,
    ) -> Result<(), String> {
        let renderer = gpu.renderer();
        let size = gpu.size();
        let selection = Selection {
            clip: camera.projection.to_cols_array().map(|v| v as f32),
            size: [size.0, size.1],
            grove: [grove.start, grove.end],
            minimum: [0.8, 0.4, 0., 0.][tier as usize],
            enabled: lod,
            occlude: lod && self.land.as_ref().is_some_and(|land| land.clear(camera)),
        };
        // Terrain is immutable until bake(), and tree bounds include the
        // entire wind envelope. Reuse compacted records only for an exact
        // camera match. Never test a new view against an earlier depth map.
        let changed = self.last != Some(selection);
        let frame = gpu.frames().wrapping_add(1);
        let sample = self.sample.request(frame);
        if !changed && !sample {
            return Ok(());
        }
        let mut encoder = renderer.device.create_command_encoder(&Default::default());
        if changed {
            self.select(gpu, &mut encoder, selection)?;
        }
        if sample {
            for (offset, batch) in [(0, &self.ground), (32, &self.forest)] {
                encoder.copy_buffer_to_buffer(batch.command(), 0, &self.sample.buffer, offset, 32);
            }
        }
        renderer.queue.submit([encoder.finish()]);
        self.last = Some(selection);
        if sample {
            self.sample.read(frame);
        }
        Ok(())
    }

    fn select(
        &self,
        gpu: &GpuApp,
        encoder: &mut wgpu::CommandEncoder,
        selection: Selection,
    ) -> Result<(), String> {
        let renderer = gpu.renderer();
        let lod = selection.enabled;
        let view = CullView {
            clip: selection.clip,
            size: selection.size,
            margin: 2.,
            minimum: 0.,
            depth_bias: None,
        };
        self.ground.encode(renderer, encoder, lod.then_some(view));
        if let Some(land) = self.land.as_ref().filter(|_| selection.occlude) {
            self.camera
                .write(renderer, 0, bytemuck::cast_slice(&view.clip))
                .map_err(error)?;
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Island occluders"),
                    color_attachments: &[],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &self.target,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.),
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                pass.set_pipeline(&self.occluders);
                pass.set_bind_group(0, &land.bindings, &[]);
                pass.draw(0..land.vertices, 0..1);
            }
            self.depth.encode(encoder);
        }
        let trees = CullView {
            minimum: selection.minimum,
            depth_bias: selection.occlude.then_some(0.0000003),
            ..view
        };
        let [start, end] = selection.grove;
        self.forest
            .encode_range(renderer, encoder, start..end, lod.then_some(trees));
        Ok(())
    }
}

// One outstanding map at most. Statistics may be old, but a slow readback
// can never block the scene or keep several frames of resources alive.
struct Sample {
    buffer: wgpu::Buffer,
    pending: Rc<Cell<bool>>,
    values: Rc<Cell<[u32; 6]>>,
}

impl Sample {
    fn new(device: &wgpu::Device) -> Self {
        Self {
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Island visibility statistics"),
                size: 64,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            }),
            pending: Rc::default(),
            values: Rc::default(),
        }
    }

    fn request(&self, frame: u32) -> bool {
        !self.pending.get() && (self.values.get()[5] == 0 || frame.is_multiple_of(15))
    }

    fn read(&self, frame: u32) {
        self.pending.set(true);
        let buffer = self.buffer.clone();
        let values = self.values.clone();
        let pending = self.pending.clone();
        self.buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                if result.is_ok() {
                    {
                        let data = buffer.slice(..).get_mapped_range();
                        let words = data.as_chunks::<4>().0;
                        let word = |i: usize| u32::from_le_bytes(words[i]);
                        values.set([word(6), word(1), word(14), word(9), word(13), frame]);
                    }
                    buffer.unmap();
                }
                pending.set(false);
            });
    }
}
