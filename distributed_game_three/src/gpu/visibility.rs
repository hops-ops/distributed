//! GPU-driven drawing for repeated opaque geometry. Feed an
//! [`InstanceSelector`] the application's packed records and a parallel list
//! of [`Bounds`]. Its compute pass writes a compact storage buffer and one
//! indexed indirect draw. The source remains intact for shadows and peers.
//!
//! An optional [`DepthPyramid`] is built from opaque occluders in the same
//! view *before* selection. Never reuse depth from an earlier camera pose.

use super::GpuError;
use crate::visibility::Bounds;
use three_rs_wasm::compute::{BufferAccess, GpuBuffer};
use three_rs_wasm::renderer::Renderer;
use wgpu::{
    BindGroup, BindGroupDescriptor, BindGroupEntry, BindingResource, Buffer, CommandEncoder,
    ComputePassDescriptor, ComputePipeline, ComputePipelineDescriptor, Device, ShaderModule,
    ShaderModuleDescriptor, ShaderSource, TextureDescriptor, TextureFormat, TextureUsages,
    TextureView, TextureViewDescriptor,
};

fn pipeline(device: &Device, module: &ShaderModule, entry: &str) -> ComputePipeline {
    device.create_compute_pipeline(&ComputePipelineDescriptor {
        label: Some(entry),
        layout: None,
        module,
        entry_point: Some(entry),
        compilation_options: Default::default(),
        cache: None,
    })
}

struct Reduction {
    bindings: BindGroup,
    groups: [u32; 2],
}

/// A pyramid of the maximum conventional WebGPU depth per cell. The base
/// level has half the source dimensions rounded down and clamped to 1.
/// Neighbour cells overlap at odd reductions so uncovered pixels survive.
pub struct DepthPyramid {
    first: ComputePipeline,
    reduce: Option<ComputePipeline>,
    steps: Vec<Reduction>,
    view: TextureView,
}

impl DepthPyramid {
    /// Bind a single-sampled depth attachment with 0 near, 1 far and 1 for
    /// empty pixels. Rebuild when the source view changes.
    ///
    /// # Errors
    ///
    /// Returns a GPU error for invalid dimensions or an incompatible view.
    pub async fn new(
        device: &Device,
        depth: &TextureView,
        extent: [u32; 2],
    ) -> Result<Self, GpuError> {
        Self::with_max_levels(device, depth, extent, u32::MAX).await
    }

    /// Build at most `max_levels` mips for a batch of small instances.
    /// If the last mip cannot cover an entire projected box in four
    /// samples, [`InstanceSelector`] keeps that instance visible.
    ///
    /// # Errors
    ///
    /// Rejects zero levels and the same invalid inputs as [`Self::new`].
    pub async fn with_max_levels(
        device: &Device,
        depth: &TextureView,
        extent: [u32; 2],
        max_levels: u32,
    ) -> Result<Self, GpuError> {
        let limits = device.limits();
        if max_levels == 0
            || extent
                .iter()
                .any(|&n| n == 0 || n > limits.max_texture_dimension_2d)
        {
            return Err(GpuError("Invalid depth pyramid size".into()));
        }
        let [width, height] = extent.map(|n| (n / 2).max(1));
        let count = (width.max(height).ilog2() + 1).min(max_levels);
        // Only complete 16×16 source tiles reduce independently. A view
        // can start at any mip, so use the general kernel whenever its
        // actual dimensions cannot be proven from the parent texture.
        let attachment = depth.texture();
        let fused = count >= 4
            && limits.max_storage_textures_per_shader_stage >= 4
            && attachment.mip_level_count() == 1
            && extent == [attachment.width(), attachment.height()]
            && extent.iter().all(|n| n.is_multiple_of(16));
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("Farthest depth"),
            source: ShaderSource::Wgsl(include_str!("visibility/depth.wgsl").into()),
        });
        let first = pipeline(device, &module, if fused { "first_four" } else { "first" });
        let mut reduce = None;
        let texture = device.create_texture(&TextureDescriptor {
            label: Some("Farthest depth"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: count,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: TextureFormat::R32Float,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::STORAGE_BINDING,
            view_formats: &[],
        });
        let mut source = depth.clone();
        let mut steps = Vec::new();
        let mut mip = 0;
        while mip < count {
            let stage = if mip == 0 {
                &first
            } else {
                reduce.get_or_insert_with(|| pipeline(device, &module, "reduce"))
            };
            let span = if mip == 0 && fused { 4 } else { 1 };
            let outputs: Vec<_> = (mip..mip + span)
                .map(|level| {
                    texture.create_view(&TextureViewDescriptor {
                        base_mip_level: level,
                        mip_level_count: Some(1),
                        ..Default::default()
                    })
                })
                .collect();
            let mut entries = vec![BindGroupEntry {
                binding: u32::from(mip != 0),
                resource: BindingResource::TextureView(&source),
            }];
            entries.extend(outputs.iter().enumerate().map(|(i, view)| BindGroupEntry {
                binding: 2 + i as u32,
                resource: BindingResource::TextureView(view),
            }));
            let bindings = device.create_bind_group(&BindGroupDescriptor {
                label: Some("Reduce depth"),
                layout: &stage.get_bind_group_layout(0),
                entries: &entries,
            });
            let groups = [width, height].map(|n| (n >> mip).max(1).div_ceil(8));
            steps.push(Reduction { bindings, groups });
            source = outputs[span as usize - 1].clone();
            mip += span;
        }
        if let Some(err) = device.pop_error_scope().await {
            return Err(GpuError(format!("Depth pyramid: {err}")));
        }
        Ok(Self {
            first,
            reduce,
            steps,
            view: texture.create_view(&Default::default()),
        })
    }

    /// Record the entire reduction after drawing opaque occluders.
    pub fn encode(&self, encoder: &mut CommandEncoder) {
        let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
            label: Some("Farthest depth"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.first);
        for (i, step) in self.steps.iter().enumerate() {
            if let (1, Some(reduce)) = (i, &self.reduce) {
                pass.set_pipeline(reduce);
            }
            pass.set_bind_group(0, &step.bindings, &[]);
            pass.dispatch_workgroups(step.groups[0], step.groups[1], 1);
        }
    }

    /// Unfilterable R32Float texture with all levels.
    #[must_use]
    pub fn view(&self) -> &TextureView {
        &self.view
    }
}

/// Camera and conservative rejection thresholds for one batch.
#[derive(Clone, Copy, Debug)]
pub struct CullView {
    /// Column-major world-to-clip transform, WebGPU depth in 0..1.
    pub clip: [f32; 16],
    /// Resolution used to measure projected size and extend silhouettes.
    pub size: [u32; 2],
    /// Smallest visible box diameter in pixels, 0 for no size rejection.
    pub minimum: f32,
    /// Guard band in pixels. Include any jitter of the color pass here.
    pub margin: f32,
    /// Extra depth in 0..1 units before accepting an occlusion. Set to
    /// `None` when the depth pyramid cannot be used for this camera.
    /// Frustum and projected size tests still run in that case.
    pub depth_bias: Option<f32>,
}

/// An opaque indexed draw with one packed record per instance in a storage
/// buffer. The shader reads the compacted records via the instance index.
/// Order is unspecified, so do not use for sorted transparency.
pub struct InstanceSelector {
    source: Buffer,
    bounds: GpuBuffer,
    visible: GpuBuffer,
    command: GpuBuffer,
    frame: GpuBuffer,
    stride: u32,
    indices: u32,
    capacity: u32,
    count: u32,
    depth: bool,
    pipeline: ComputePipeline,
    bindings: BindGroup,
}

impl InstanceSelector {
    /// `stride` is in 32-bit words, `indices` the triangle index count of one
    /// instance. The source needs STORAGE and COPY_SRC, as provided by
    /// three-rs-wasm's nonuniform buffers. Pass no depth for a frustum-only
    /// draw, e.g. the one that renders the occluders.
    ///
    /// # Errors
    ///
    /// Invalid sizes, insufficient device limits or shader validation failure.
    pub async fn new(
        renderer: &Renderer,
        source: &GpuBuffer,
        stride: u32,
        indices: u32,
        depth: Option<&DepthPyramid>,
    ) -> Result<Self, GpuError> {
        let device = &renderer.device;
        let bytes = source.buffer.size();
        let row = u64::from(stride) * 4;
        let capacity = bytes.checked_div(row).unwrap_or(0);
        if capacity == 0
            || !bytes.is_multiple_of(row)
            || capacity.div_ceil(64)
                > u64::from(device.limits().max_compute_workgroups_per_dimension)
            || !source
                .buffer
                .usage()
                .contains(wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC)
        {
            return Err(GpuError("Invalid instance buffer or dispatch size".into()));
        }
        let buffer = |size, access| {
            GpuBuffer::zeroed(renderer, size, access).map_err(|e| GpuError(e.to_string()))
        };
        let bounds = buffer(capacity * 32, BufferAccess::Read)?;
        let frame = buffer(112, BufferAccess::Uniform)?;
        let visible = buffer(bytes, BufferAccess::Read)?;
        let command = buffer(32, BufferAccess::ReadWrite)?;
        let blank = depth.is_none().then(|| {
            device
                .create_texture(&TextureDescriptor {
                    label: Some("Unused occlusion input"),
                    size: wgpu::Extent3d {
                        width: 1,
                        height: 1,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: TextureFormat::R32Float,
                    usage: TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        });
        let view = depth
            .map(DepthPyramid::view)
            .or(blank.as_ref())
            .ok_or_else(|| GpuError("Missing depth binding".into()))?;
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("Opaque instance selection"),
            source: ShaderSource::Wgsl(include_str!("visibility/select.wgsl").into()),
        });
        let pipeline = pipeline(device, &module, "main");
        let resources = [
            frame.buffer.as_entire_binding(),
            bounds.buffer.as_entire_binding(),
            source.buffer.as_entire_binding(),
            visible.buffer.as_entire_binding(),
            command.buffer.as_entire_binding(),
            BindingResource::TextureView(view),
        ];
        let mut binding = 0;
        let entries = resources.map(|resource| {
            let entry = BindGroupEntry { binding, resource };
            binding += 1;
            entry
        });
        let bindings = device.create_bind_group(&BindGroupDescriptor {
            label: Some("Opaque instance selection"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        if let Some(err) = device.pop_error_scope().await {
            return Err(GpuError(format!("Instance selector: {err}")));
        }
        Ok(Self {
            source: source.buffer.clone(),
            bounds,
            visible,
            command,
            frame,
            stride,
            indices,
            capacity: capacity as u32,
            count: 0,
            depth: depth.is_some(),
            pipeline,
            bindings,
        })
    }

    /// Replace the world-space boxes in source order. The number of boxes
    /// determines the live prefix of the source, including an empty batch.
    ///
    /// # Errors
    ///
    /// Rejects oversized, inverted or nonfinite boxes.
    pub fn set_bounds(
        &mut self,
        renderer: &Renderer,
        bounds: impl ExactSizeIterator<Item = Bounds>,
    ) -> Result<(), GpuError> {
        let count = bounds.len();
        if count > self.capacity as usize {
            return Err(GpuError("Instance bounds exceed capacity".into()));
        }
        let mut bytes = Vec::with_capacity(count * 32);
        for Bounds { min, max } in bounds {
            for i in 0..3 {
                if min[i] > max[i] || !(min[i] as f32).is_finite() || !(max[i] as f32).is_finite() {
                    return Err(GpuError("Invalid instance bounds".into()));
                }
            }
            for corner in [min, max] {
                for value in corner {
                    bytes.extend((value as f32).to_le_bytes());
                }
                bytes.extend([0; 4]);
            }
        }
        if !bytes.is_empty() {
            self.bounds
                .write(renderer, 0, &bytes)
                .map_err(|e| GpuError(e.to_string()))?;
        }
        self.count = count as u32;
        Ok(())
    }

    /// Compact storage buffer for the draw shader.
    #[must_use]
    pub fn visible(&self) -> &GpuBuffer {
        &self.visible
    }

    /// The first 20 bytes are drawIndexedIndirect. Three more u32 words
    /// give the number hidden by depth, total candidates and subpixel rejects.
    #[must_use]
    pub fn command(&self) -> &Buffer {
        &self.command.buffer
    }

    /// Number of input instances, a synchronous upper bound for telemetry.
    #[must_use]
    pub fn candidates(&self) -> u32 {
        self.count
    }

    /// Encode once per queue submission, before using [`Self::command`].
    /// Pass `None` to keep all instances in original order when the view or
    /// culling data is unavailable. Invalid views take this same safe path.
    pub fn encode(
        &self,
        renderer: &Renderer,
        encoder: &mut CommandEncoder,
        view: Option<CullView>,
    ) {
        self.encode_range(renderer, encoder, 0..self.count, view);
    }

    /// Select from one contiguous interval of the resident table. Both the
    /// compute pass and the direct copy start their output at record zero.
    /// An invalid interval conservatively selects the entire live prefix.
    /// The indirect command reports the size of the interval as candidates.
    pub fn encode_range(
        &self,
        renderer: &Renderer,
        encoder: &mut CommandEncoder,
        range: std::ops::Range<u32>,
        view: Option<CullView>,
    ) {
        let (start, count) = if range.start <= range.end && range.end <= self.count {
            (range.start, range.end - range.start)
        } else {
            (0, self.count)
        };
        let view = view.filter(|v| {
            !v.size.contains(&0)
                && v.clip.iter().all(|n| n.is_finite())
                && [v.depth_bias.unwrap_or_default(), v.minimum, v.margin]
                    .iter()
                    .all(|&n| n >= 0. && n.is_finite())
        });
        let instances = if view.is_none() { count } else { 0 };
        let command = [self.indices, instances, 0, 0, 0, 0, count, 0].map(u32::to_le_bytes);
        renderer
            .queue
            .write_buffer(&self.command.buffer, 0, command.as_flattened());
        if count == 0 {
            return;
        }
        let Some(view) = view else {
            let stride = u64::from(self.stride) * 4;
            encoder.copy_buffer_to_buffer(
                &self.source,
                u64::from(start) * stride,
                &self.visible.buffer,
                0,
                u64::from(count) * stride,
            );
            return;
        };
        let mut frame = [0; 28];
        frame[24] = start;
        frame[..16].copy_from_slice(&view.clip.map(f32::to_bits));
        frame[16..20].copy_from_slice(&[
            count,
            self.stride,
            u32::from(self.depth && view.depth_bias.is_some()),
            view.depth_bias.unwrap_or_default().to_bits(),
        ]);
        frame[20..24].copy_from_slice(
            &[
                view.size[0] as f32,
                view.size[1] as f32,
                view.minimum,
                view.margin,
            ]
            .map(f32::to_bits),
        );
        renderer.queue.write_buffer(
            &self.frame.buffer,
            0,
            frame.map(u32::to_le_bytes).as_flattened(),
        );
        let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
            label: Some("Opaque instance selection"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bindings, &[]);
        pass.dispatch_workgroups(count.div_ceil(64), 1, 1);
    }
}
