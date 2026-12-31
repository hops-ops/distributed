//! FidelityFX shadow denoiser host. Pass order follows `ffx_denoiser.cpp`.

use crate::error::DenoiserError;
use crate::gpu::{
    self, buffer_entry, compute_pipeline, linear_sampler, sampler_entry, storage_entry,
    storage_texture, tex_entry, uniform_entry, PassTimer,
};
use crate::math::{eye_from_view, invert, mul};
use crate::types::{
    check_size, is_depth_format, FrameCamera, FrameGuides, GpuTimings, ShadowInputs, Size,
};

/// Options for [`ShadowDenoiser`].
#[derive(Clone, Copy, Debug)]
pub struct ShadowOptions {
    /// Edge-stopping on linear depth, in view units. Default 1.
    pub depth_similarity_sigma: f32,
    /// Visibility at or above this counts as lit. Default 0.5.
    pub visibility_threshold: f32,
    /// Record per-pass timestamps when the device supports them. Default true.
    pub timestamps: bool,
}

impl Default for ShadowOptions {
    fn default() -> Self {
        Self {
            depth_similarity_sigma: 1.0,
            visibility_threshold: 0.5,
            timestamps: true,
        }
    }
}

/// Real-time 1-spp shadow denoiser.
pub struct ShadowDenoiser {
    device: wgpu::Device,
    queue: wgpu::Queue,
    opts: ShadowOptions,
    width: u32,
    height: u32,
    frame: u32,
    needs_reset: bool,
    params: wgpu::Buffer,
    sampler: wgpu::Sampler,
    layouts: Layouts,
    pipes: Pipes,
    shadow_mask: Option<wgpu::Buffer>,
    tile_meta: Option<wgpu::Buffer>,
    depth: Vec<wgpu::Texture>,
    moments: Vec<wgpu::Texture>,
    scratch: Vec<wgpu::Texture>,
    output: Option<wgpu::Texture>,
    timer: Option<PassTimer>,
    timestamp_readback: Option<wgpu::Buffer>,
    last_query_count: u32,
    last_timings: GpuTimings,
}

struct Layouts {
    prepare_depth: wgpu::BindGroupLayout,
    prepare_float: wgpu::BindGroupLayout,
    tile: wgpu::BindGroupLayout,
    filter: wgpu::BindGroupLayout,
}

struct Pipes {
    prepare_depth: wgpu::ComputePipeline,
    prepare_float: wgpu::ComputePipeline,
    tile: wgpu::ComputePipeline,
    filter0: wgpu::ComputePipeline,
    filter1: wgpu::ComputePipeline,
    filter2: wgpu::ComputePipeline,
}

impl ShadowDenoiser {
    /// Build pipelines on `device`. Call [`Self::configure`] before the first dispatch.
    #[must_use]
    pub fn new(device: wgpu::Device, queue: wgpu::Queue, options: ShadowOptions) -> Self {
        let layouts = Layouts::new(&device);
        let pipes = Pipes::new(&device, &layouts);
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ffx-shadows params"),
            size: 320,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = linear_sampler(&device);
        let timer = if options.timestamps {
            PassTimer::new(&device, 8)
        } else {
            None
        };
        let timestamp_readback = timer
            .as_ref()
            .map(|_| PassTimer::readback_buffer(&device, 16));
        Self {
            device,
            queue,
            opts: options,
            width: 0,
            height: 0,
            frame: 0,
            needs_reset: true,
            params,
            sampler,
            layouts,
            pipes,
            shadow_mask: None,
            tile_meta: None,
            depth: Vec::new(),
            moments: Vec::new(),
            scratch: Vec::new(),
            output: None,
            timer,
            timestamp_readback,
            last_query_count: 0,
            last_timings: GpuTimings::default(),
        }
    }

    /// Allocate history for `size` and drop previous history.
    pub fn configure(&mut self, size: Size) -> Result<(), DenoiserError> {
        if size.width == 0 || size.height == 0 {
            return Err(DenoiserError::EmptySize);
        }
        self.width = size.width;
        self.height = size.height;
        let tiles_x = size.width.div_ceil(8);
        self.shadow_mask = Some(self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ffx-shadows mask"),
            size: 4 * u64::from(tiles_x) * u64::from(size.height.div_ceil(4)),
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        }));
        self.tile_meta = Some(self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ffx-shadows tile metadata"),
            size: 4 * u64::from(tiles_x) * u64::from(size.height.div_ceil(8)),
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        }));
        let ra = wgpu::TextureUsages::RENDER_ATTACHMENT;
        self.depth = vec![
            storage_texture(
                &self.device,
                "ffx-shadows depth0",
                size.width,
                size.height,
                wgpu::TextureFormat::R32Float,
                wgpu::TextureUsages::empty(),
            ),
            storage_texture(
                &self.device,
                "ffx-shadows depth1",
                size.width,
                size.height,
                wgpu::TextureFormat::R32Float,
                wgpu::TextureUsages::empty(),
            ),
        ];
        self.moments = vec![
            storage_texture(
                &self.device,
                "ffx-shadows moments0",
                size.width,
                size.height,
                wgpu::TextureFormat::Rgba16Float,
                ra,
            ),
            storage_texture(
                &self.device,
                "ffx-shadows moments1",
                size.width,
                size.height,
                wgpu::TextureFormat::Rgba16Float,
                ra,
            ),
        ];
        self.scratch = vec![
            storage_texture(
                &self.device,
                "ffx-shadows scratch0",
                size.width,
                size.height,
                wgpu::TextureFormat::Rgba16Float,
                ra,
            ),
            storage_texture(
                &self.device,
                "ffx-shadows scratch1",
                size.width,
                size.height,
                wgpu::TextureFormat::Rgba16Float,
                ra,
            ),
        ];
        self.output = Some(storage_texture(
            &self.device,
            "ffx-shadows output",
            size.width,
            size.height,
            wgpu::TextureFormat::Rgba16Float,
            wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::RENDER_ATTACHMENT,
        ));
        self.needs_reset = true;
        self.frame = 0;
        Ok(())
    }

    /// Drop history on the next dispatch. Call on camera cuts.
    pub fn reset_history(&mut self) {
        self.needs_reset = true;
    }

    /// The denoised mask (`Rgba16Float`, `.r` = visibility). Valid until the next dispatch.
    #[must_use]
    pub fn output(&self) -> Option<&wgpu::Texture> {
        self.output.as_ref()
    }

    /// Timings from the last completed timestamp readback.
    #[must_use]
    pub fn gpu_timings(&self) -> &GpuTimings {
        &self.last_timings
    }

    /// Buffer holding the last dispatch's timestamp queries, if timestamps are on.
    #[must_use]
    pub fn timestamp_readback(&self) -> Option<(&wgpu::Buffer, u32)> {
        self.timestamp_readback
            .as_ref()
            .map(|b| (b, self.last_query_count))
    }

    /// Publish timings from a mapped timestamp readback.
    pub fn publish_timings(&mut self, bytes: &[u8]) {
        if let Some(timer) = self.timer.as_ref() {
            self.last_timings = timer.timings_from_bytes(bytes, self.queue.get_timestamp_period());
        }
    }

    /// Record and submit one frame. Returns the output texture.
    pub fn dispatch(
        &mut self,
        inputs: ShadowInputs<'_>,
        guides: FrameGuides<'_>,
        camera: FrameCamera,
    ) -> Result<&wgpu::Texture, DenoiserError> {
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("ffx-shadows"),
            });
        self.encode(&mut encoder, inputs, guides, camera)?;
        // Timestamp readback needs a mapped buffer. On WebGPU, `poll(Wait)` is a
        // no-op, so a blocking read would hang. Callers that need times can
        // resolve them after submit; the demo records wall-clock GPU work
        // separately when timestamps are unavailable.
        self.last_query_count = self.resolve_timestamps(&mut encoder);
        self.queue.submit(Some(encoder.finish()));
        Ok(self.output.as_ref().expect("configured"))
    }

    /// Record one frame into `encoder` without submitting.
    pub fn encode(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        inputs: ShadowInputs<'_>,
        guides: FrameGuides<'_>,
        camera: FrameCamera,
    ) -> Result<(), DenoiserError> {
        if self.output.is_none() {
            return Err(DenoiserError::NotConfigured);
        }
        check_size("visibility", inputs.visibility, self.width, self.height)?;
        check_size("depth", guides.depth, self.width, self.height)?;
        check_size("normal", guides.normal, self.width, self.height)?;
        check_size("motion", guides.motion, self.width, self.height)?;

        let first = self.needs_reset;
        // Each encode gets its own uniform buffer. `write_buffer` lands before
        // the next submit, so a shared buffer would make every recorded frame
        // read the last camera.
        self.params = self.upload_params(camera, first);
        // Sky pixels are not written by the filter; start from lit so they stay white.
        if let Some(output) = self.output.as_ref() {
            gpu::clear_texture_to(
                encoder,
                output,
                wgpu::Color {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 1.0,
                },
            );
        }
        if first {
            for t in self.moments.iter().chain(self.scratch.iter()) {
                gpu::clear_texture(encoder, t);
            }
        }
        if let Some(timer) = self.timer.as_mut() {
            timer.begin();
        }

        let cur = (self.frame & 1) as usize;
        let depth_cur = self.depth[cur].clone();
        let depth_prev = self.depth[cur ^ 1].clone();
        let moments_prev = self.moments[cur].clone();
        let moments_cur = self.moments[cur ^ 1].clone();
        let s0 = self.scratch[0].clone();
        let s1 = self.scratch[1].clone();
        let output = self.output.as_ref().expect("configured").clone();
        let shadow_mask = self.shadow_mask.as_ref().expect("configured").clone();
        let tile_meta = self.tile_meta.as_ref().expect("configured").clone();
        let prepare_pipe = if is_depth_format(guides.depth.format()) {
            self.pipes.prepare_depth.clone()
        } else {
            self.pipes.prepare_float.clone()
        };
        let tile_pipe = self.pipes.tile.clone();
        let filter0 = self.pipes.filter0.clone();
        let filter1 = self.pipes.filter1.clone();
        let filter2 = self.pipes.filter2.clone();
        let tiles_x = self.width.div_ceil(8);
        let groups = (tiles_x, self.height.div_ceil(8));
        let prepare_groups = (tiles_x, self.height.div_ceil(4));

        let vis = inputs.visibility.create_view(&Default::default());
        let depth_in = gpu::depth_view(guides.depth);
        let depth_cur_v = depth_cur.create_view(&Default::default());
        let depth_prev_v = depth_prev.create_view(&Default::default());
        let motion = guides.motion.create_view(&Default::default());
        let normal = guides.normal.create_view(&Default::default());
        let s0v = s0.create_view(&Default::default());
        let s1v = s1.create_view(&Default::default());
        let moments_prev_v = moments_prev.create_view(&Default::default());
        let moments_cur_v = moments_cur.create_view(&Default::default());
        let prepare_layout = if is_depth_format(guides.depth.format()) {
            &self.layouts.prepare_depth
        } else {
            &self.layouts.prepare_float
        };
        let prepare_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ffx-shadows prepare"),
            layout: prepare_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&vis),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&depth_in),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&depth_cur_v),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: shadow_mask.as_entire_binding(),
                },
            ],
        });
        self.run(
            encoder,
            "prepare",
            &prepare_pipe,
            &prepare_bg,
            prepare_groups,
        );

        let tile_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ffx-shadows tile"),
            layout: &self.layouts.tile,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&depth_cur_v),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&motion),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&normal),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&s1v),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&depth_prev_v),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(&moments_prev_v),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 8,
                    resource: tile_meta.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 9,
                    resource: wgpu::BindingResource::TextureView(&s0v),
                },
                wgpu::BindGroupEntry {
                    binding: 10,
                    resource: wgpu::BindingResource::TextureView(&moments_cur_v),
                },
                wgpu::BindGroupEntry {
                    binding: 11,
                    resource: shadow_mask.as_entire_binding(),
                },
            ],
        });
        self.run(encoder, "tile_classification", &tile_pipe, &tile_bg, groups);

        let filter0_bg = self.filter_bind_group(&depth_cur, guides.normal, &s0, &s1, &tile_meta);
        self.run(encoder, "filter_0", &filter0, &filter0_bg, groups);
        let filter1_bg = self.filter_bind_group(&depth_cur, guides.normal, &s1, &s0, &tile_meta);
        self.run(encoder, "filter_1", &filter1, &filter1_bg, groups);
        let filter2_bg =
            self.filter_bind_group(&depth_cur, guides.normal, &s0, &output, &tile_meta);
        self.run(encoder, "filter_2", &filter2, &filter2_bg, groups);
        self.needs_reset = false;
        self.frame = self.frame.wrapping_add(1);
        Ok(())
    }

    fn filter_bind_group(
        &self,
        depth: &wgpu::Texture,
        normal: &wgpu::Texture,
        input: &wgpu::Texture,
        output: &wgpu::Texture,
        tile_meta: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        let dv = depth.create_view(&Default::default());
        let nv = normal.create_view(&Default::default());
        let iv = input.create_view(&Default::default());
        let ov = output.create_view(&Default::default());
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ffx-shadows filter"),
            layout: &self.layouts.filter,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&dv),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&nv),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&iv),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: tile_meta.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&ov),
                },
            ],
        })
    }

    fn run(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        name: &str,
        pipeline: &wgpu::ComputePipeline,
        bind: &wgpu::BindGroup,
        groups: (u32, u32),
    ) {
        let timestamps = self.timer.as_mut().and_then(|t| t.pass(name));
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some(name),
            timestamp_writes: timestamps,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, bind, &[]);
        pass.dispatch_workgroups(groups.0, groups.1, 1);
    }

    fn upload_params(&self, camera: FrameCamera, first: bool) -> wgpu::Buffer {
        let view_proj = mul(&camera.projection, &camera.view);
        let view_proj_inv = invert(&view_proj);
        let proj_inv = invert(&camera.projection);
        // History depth was written with the previous projection. Predict and
        // decode that depth in the same space, including when the near plane moves.
        let reproj = mul(
            &camera.prev_projection,
            &mul(&camera.prev_view, &view_proj_inv),
        );
        let prev_proj_inv = invert(&camera.prev_projection);
        let eye = camera
            .position
            .unwrap_or_else(|| eye_from_view(&camera.view));
        let mut bytes = [0u8; 320];
        write_mat(&mut bytes, 0, &proj_inv);
        write_mat(&mut bytes, 16, &reproj);
        write_mat(&mut bytes, 32, &view_proj_inv);
        write_f32(&mut bytes, 48, eye[0]);
        write_f32(&mut bytes, 49, eye[1]);
        write_f32(&mut bytes, 50, eye[2]);
        write_i32(&mut bytes, 51, if first { 1 } else { 0 });
        write_i32(&mut bytes, 52, self.width as i32);
        write_i32(&mut bytes, 53, self.height as i32);
        write_f32(&mut bytes, 54, 1.0 / self.width as f32);
        write_f32(&mut bytes, 55, 1.0 / self.height as f32);
        write_f32(&mut bytes, 56, -0.5);
        write_f32(&mut bytes, 57, 0.5);
        write_f32(&mut bytes, 58, 1.0);
        write_f32(&mut bytes, 59, 0.0);
        write_f32(&mut bytes, 60, self.opts.depth_similarity_sigma);
        write_u32(&mut bytes, 61, if camera.reversed_depth { 1 } else { 0 });
        write_f32(&mut bytes, 62, self.opts.visibility_threshold);
        write_mat(&mut bytes, 64, &prev_proj_inv);
        let params = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ffx-shadows params"),
            size: 320,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.queue.write_buffer(&params, 0, &bytes);
        params
    }

    fn resolve_timestamps(&self, encoder: &mut wgpu::CommandEncoder) -> u32 {
        match (&self.timer, &self.timestamp_readback) {
            (Some(timer), Some(readback)) => timer.resolve_into(encoder, readback),
            _ => 0,
        }
    }

    #[allow(dead_code)]
    fn read_timestamps(&mut self, n: u32) {
        let Some(readback) = self.timestamp_readback.as_ref() else {
            return;
        };
        let slice = readback.slice(0..u64::from(n) * 16);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = self.device.poll(wgpu::PollType::Wait);
        if rx.recv().ok().and_then(Result::ok).is_some() {
            let data = slice.get_mapped_range();
            if let Some(timer) = self.timer.as_ref() {
                self.last_timings =
                    timer.timings_from_bytes(&data, self.queue.get_timestamp_period());
            }
            drop(data);
            readback.unmap();
        }
    }
}

impl Layouts {
    fn new(device: &wgpu::Device) -> Self {
        let uni = uniform_entry(0);
        let uf = wgpu::TextureSampleType::Float { filterable: false };
        let ff = wgpu::TextureSampleType::Float { filterable: true };
        let depth = wgpu::TextureSampleType::Depth;
        Self {
            prepare_depth: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("ffx-shadows prepare depth"),
                entries: &[
                    uni,
                    tex_entry(1, uf),
                    tex_entry(2, depth),
                    storage_entry(3, wgpu::TextureFormat::R32Float),
                    buffer_entry(4, wgpu::BufferBindingType::Storage { read_only: false }),
                ],
            }),
            prepare_float: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("ffx-shadows prepare float"),
                entries: &[
                    uni,
                    tex_entry(1, uf),
                    tex_entry(2, uf),
                    storage_entry(3, wgpu::TextureFormat::R32Float),
                    buffer_entry(4, wgpu::BufferBindingType::Storage { read_only: false }),
                ],
            }),
            tile: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("ffx-shadows tile"),
                entries: &[
                    uni,
                    tex_entry(1, uf),
                    tex_entry(2, uf),
                    tex_entry(3, uf),
                    tex_entry(4, ff),
                    tex_entry(5, uf),
                    tex_entry(6, uf),
                    sampler_entry(7),
                    buffer_entry(8, wgpu::BufferBindingType::Storage { read_only: false }),
                    storage_entry(9, wgpu::TextureFormat::Rgba16Float),
                    storage_entry(10, wgpu::TextureFormat::Rgba16Float),
                    buffer_entry(11, wgpu::BufferBindingType::Storage { read_only: true }),
                ],
            }),
            filter: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("ffx-shadows filter"),
                entries: &[
                    uni,
                    tex_entry(1, uf),
                    tex_entry(2, uf),
                    tex_entry(3, uf),
                    buffer_entry(4, wgpu::BufferBindingType::Storage { read_only: true }),
                    storage_entry(5, wgpu::TextureFormat::Rgba16Float),
                ],
            }),
        }
    }
}

impl Pipes {
    fn new(device: &wgpu::Device, layouts: &Layouts) -> Self {
        Self {
            prepare_depth: compute_pipeline(
                device,
                "ffx-shadows prepare depth",
                include_str!("shaders/shadows_prepare_depth.wgsl"),
                &layouts.prepare_depth,
            ),
            prepare_float: compute_pipeline(
                device,
                "ffx-shadows prepare float",
                include_str!("shaders/shadows_prepare_float.wgsl"),
                &layouts.prepare_float,
            ),
            tile: compute_pipeline(
                device,
                "ffx-shadows tile",
                include_str!("shaders/shadows_tile.wgsl"),
                &layouts.tile,
            ),
            filter0: compute_pipeline(
                device,
                "ffx-shadows filter0",
                include_str!("shaders/shadows_filter0.wgsl"),
                &layouts.filter,
            ),
            filter1: compute_pipeline(
                device,
                "ffx-shadows filter1",
                include_str!("shaders/shadows_filter1.wgsl"),
                &layouts.filter,
            ),
            filter2: compute_pipeline(
                device,
                "ffx-shadows filter2",
                include_str!("shaders/shadows_filter2.wgsl"),
                &layouts.filter,
            ),
        }
    }
}

fn write_mat(buf: &mut [u8], word: usize, m: &[f32; 16]) {
    for (i, v) in m.iter().enumerate() {
        write_f32(buf, word + i, *v);
    }
}

fn write_f32(buf: &mut [u8], word: usize, v: f32) {
    buf[word * 4..word * 4 + 4].copy_from_slice(&v.to_le_bytes());
}

fn write_i32(buf: &mut [u8], word: usize, v: i32) {
    buf[word * 4..word * 4 + 4].copy_from_slice(&v.to_le_bytes());
}

fn write_u32(buf: &mut [u8], word: usize, v: u32) {
    buf[word * 4..word * 4 + 4].copy_from_slice(&v.to_le_bytes());
}
