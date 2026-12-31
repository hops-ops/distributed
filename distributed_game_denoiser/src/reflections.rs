//! FidelityFX reflection denoiser host. Pass order follows `ffx_denoiser.cpp`.

use crate::error::DenoiserError;
use crate::gpu::{
    self, compute_pipeline, linear_sampler, sampler_entry, storage_entry, storage_texture,
    tex_entry, uniform_entry, PassTimer,
};
use crate::math::{invert, mul};
use crate::types::{
    check_size, is_depth_format, FrameCamera, FrameGuides, GpuTimings, ReflectionInputs, Size,
};

/// Options for [`ReflectionDenoiser`]. Defaults match `@pmndrs/denoiser-ffx`.
#[derive(Clone, Copy, Debug)]
pub struct ReflectionOptions {
    /// History clip box scale. Default 0.3.
    pub temporal_stability_factor: f32,
    /// Pixels at or above this linear roughness pass through. Default 1.
    pub roughness_threshold: f32,
    /// `guides.roughness` is perceptual. Default true.
    pub roughness_is_perceptual: bool,
    /// Ray length for misses. `None` uses `camera.far`.
    pub miss_distance: Option<f32>,
    /// Motion to previous-uv scale. Default `[-0.5, 0.5]` for NDC current−previous.
    pub motion_vector_scale: [f32; 2],
    /// Read this frame's 8×8 averages. Default true.
    pub current_frame_statistics: bool,
    /// Keep firefly energy. Default true.
    pub preserve_energy: bool,
    /// Record timestamps when supported. Default true.
    pub timestamps: bool,
}

impl Default for ReflectionOptions {
    fn default() -> Self {
        Self {
            temporal_stability_factor: 0.3,
            roughness_threshold: 1.0,
            roughness_is_perceptual: true,
            miss_distance: None,
            motion_vector_scale: [-0.5, 0.5],
            current_frame_statistics: true,
            preserve_energy: true,
            timestamps: true,
        }
    }
}

/// Real-time 1-spp reflection denoiser.
pub struct ReflectionDenoiser {
    device: wgpu::Device,
    queue: wgpu::Queue,
    opts: ReflectionOptions,
    width: u32,
    height: u32,
    frame: u32,
    needs_reset: bool,
    params: wgpu::Buffer,
    sampler: wgpu::Sampler,
    no_hit_source: wgpu::Texture,
    layouts: Layouts,
    pipes: Pipes,
    depth: Vec<wgpu::Texture>,
    norm_rough: Vec<wgpu::Texture>,
    result: Vec<wgpu::Texture>,
    final_variance: Vec<wgpu::Texture>,
    sample_count: Vec<wgpu::Texture>,
    avg_radiance: Vec<wgpu::Texture>,
    reprojected: Option<wgpu::Texture>,
    reproj_variance: Option<wgpu::Texture>,
    prefiltered: Option<wgpu::Texture>,
    prefilter_variance: Option<wgpu::Texture>,
    last_variance: Option<usize>,
    timer: Option<PassTimer>,
    timestamp_readback: Option<wgpu::Buffer>,
    last_query_count: u32,
    last_timings: GpuTimings,
}

struct Layouts {
    prepare_depth: wgpu::BindGroupLayout,
    prepare_float: wgpu::BindGroupLayout,
    reproject: wgpu::BindGroupLayout,
    prefilter: wgpu::BindGroupLayout,
    resolve: wgpu::BindGroupLayout,
}

struct Pipes {
    prepare_depth: wgpu::ComputePipeline,
    prepare_float: wgpu::ComputePipeline,
    reproject: wgpu::ComputePipeline,
    prefilter: wgpu::ComputePipeline,
    resolve: wgpu::ComputePipeline,
}

impl ReflectionDenoiser {
    /// Build pipelines on `device`. Call [`Self::configure`] before the first dispatch.
    #[must_use]
    pub fn new(device: wgpu::Device, queue: wgpu::Queue, options: ReflectionOptions) -> Self {
        let layouts = Layouts::new(&device);
        let pipes = Pipes::new(&device, &layouts);
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ffx-reflections params"),
            size: 336,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = linear_sampler(&device);
        let no_hit_source = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ffx-reflections no hit source"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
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
            no_hit_source,
            layouts,
            pipes,
            depth: Vec::new(),
            norm_rough: Vec::new(),
            result: Vec::new(),
            final_variance: Vec::new(),
            sample_count: Vec::new(),
            avg_radiance: Vec::new(),
            reprojected: None,
            reproj_variance: None,
            prefiltered: None,
            prefilter_variance: None,
            last_variance: None,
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
        let ra = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let pair = |label0: &str, label1: &str, format, extra, w, h| {
            vec![
                storage_texture(&self.device, label0, w, h, format, extra),
                storage_texture(&self.device, label1, w, h, format, extra),
            ]
        };
        self.depth = pair(
            "ffx-reflections depth0",
            "ffx-reflections depth1",
            wgpu::TextureFormat::R32Float,
            ra,
            size.width,
            size.height,
        );
        self.norm_rough = pair(
            "ffx-reflections nr0",
            "ffx-reflections nr1",
            wgpu::TextureFormat::Rgba16Float,
            ra,
            size.width,
            size.height,
        );
        self.result = pair(
            "ffx-reflections result0",
            "ffx-reflections result1",
            wgpu::TextureFormat::Rgba16Float,
            ra | wgpu::TextureUsages::COPY_SRC,
            size.width,
            size.height,
        );
        self.final_variance = pair(
            "ffx-reflections var0",
            "ffx-reflections var1",
            wgpu::TextureFormat::R32Float,
            ra,
            size.width,
            size.height,
        );
        self.sample_count = pair(
            "ffx-reflections count0",
            "ffx-reflections count1",
            wgpu::TextureFormat::R32Float,
            ra,
            size.width,
            size.height,
        );
        let aw = size.width.div_ceil(8);
        let ah = size.height.div_ceil(8);
        self.avg_radiance = pair(
            "ffx-reflections avg0",
            "ffx-reflections avg1",
            wgpu::TextureFormat::Rgba16Float,
            ra,
            aw,
            ah,
        );
        self.reprojected = Some(storage_texture(
            &self.device,
            "ffx-reflections reprojected",
            size.width,
            size.height,
            wgpu::TextureFormat::Rgba16Float,
            ra,
        ));
        self.reproj_variance = Some(storage_texture(
            &self.device,
            "ffx-reflections reproj var",
            size.width,
            size.height,
            wgpu::TextureFormat::R32Float,
            ra,
        ));
        self.prefiltered = Some(storage_texture(
            &self.device,
            "ffx-reflections prefiltered",
            size.width,
            size.height,
            wgpu::TextureFormat::Rgba16Float,
            ra,
        ));
        self.prefilter_variance = Some(storage_texture(
            &self.device,
            "ffx-reflections prefilter var",
            size.width,
            size.height,
            wgpu::TextureFormat::R32Float,
            ra,
        ));
        self.needs_reset = true;
        self.frame = 0;
        self.last_variance = None;
        Ok(())
    }

    /// Drop history on the next dispatch.
    pub fn reset_history(&mut self) {
        self.needs_reset = true;
    }

    /// Last resolved radiance (`Rgba16Float`). Valid until the next dispatch.
    #[must_use]
    pub fn output(&self) -> Option<&wgpu::Texture> {
        let cur = ((self.frame.wrapping_sub(1)) & 1) as usize;
        self.result.get(cur)
    }

    /// Temporal variance of the last dispatch.
    #[must_use]
    pub fn variance(&self) -> Option<&wgpu::Texture> {
        self.last_variance.and_then(|i| self.final_variance.get(i))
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

    /// Record and submit one frame.
    pub fn dispatch(
        &mut self,
        inputs: ReflectionInputs<'_>,
        guides: FrameGuides<'_>,
        camera: FrameCamera,
    ) -> Result<&wgpu::Texture, DenoiserError> {
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("ffx-reflections"),
            });
        self.encode(&mut encoder, inputs, guides, camera)?;
        self.last_query_count = self.resolve_timestamps(&mut encoder);
        self.queue.submit(Some(encoder.finish()));
        let cur = ((self.frame.wrapping_sub(1)) & 1) as usize;
        Ok(&self.result[cur])
    }

    /// Record one frame into `encoder` without submitting.
    pub fn encode(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        inputs: ReflectionInputs<'_>,
        guides: FrameGuides<'_>,
        camera: FrameCamera,
    ) -> Result<(), DenoiserError> {
        if self.reprojected.is_none() {
            return Err(DenoiserError::NotConfigured);
        }
        let roughness = guides.roughness.ok_or(DenoiserError::MissingRoughness)?;
        check_size("radiance", inputs.radiance, self.width, self.height)?;
        check_size("hitDistance", inputs.hit_distance, self.width, self.height)?;
        check_size("depth", guides.depth, self.width, self.height)?;
        check_size("normal", guides.normal, self.width, self.height)?;
        check_size("motion", guides.motion, self.width, self.height)?;
        check_size("roughness", roughness, self.width, self.height)?;

        // Each encode gets its own uniform buffer so two recorded frames keep
        // their own cameras until the caller submits.
        self.params = self.upload_params(camera);
        if self.needs_reset {
            for t in self
                .sample_count
                .iter()
                .chain(self.avg_radiance.iter())
                .chain(self.result.iter())
                .chain(self.final_variance.iter())
                .chain(self.depth.iter())
                .chain(self.norm_rough.iter())
            {
                gpu::clear_texture(encoder, t);
            }
            if let Some(t) = &self.reprojected {
                gpu::clear_texture(encoder, t);
            }
        }
        if let Some(timer) = self.timer.as_mut() {
            timer.begin();
        }

        let cur = (self.frame & 1) as usize;
        let prev = cur ^ 1;
        let stat = if self.opts.current_frame_statistics {
            cur
        } else {
            prev
        };
        let groups = (self.width.div_ceil(8), self.height.div_ceil(8));
        let prepare_pipe = if is_depth_format(guides.depth.format()) {
            self.pipes.prepare_depth.clone()
        } else {
            self.pipes.prepare_float.clone()
        };
        let reproject_pipe = self.pipes.reproject.clone();
        let prefilter_pipe = self.pipes.prefilter.clone();
        let resolve_pipe = self.pipes.resolve.clone();

        let depth_in = gpu::depth_view(guides.depth);
        let normal = guides.normal.create_view(&Default::default());
        let rough = roughness.create_view(&Default::default());
        let motion = guides.motion.create_view(&Default::default());
        let radiance = inputs.radiance.create_view(&Default::default());
        let hit = inputs.hit_distance.create_view(&Default::default());
        let no_src = self.no_hit_source.create_view(&Default::default());

        let depth_cur = self.depth[cur].create_view(&Default::default());
        let depth_prev = self.depth[prev].create_view(&Default::default());
        let nr_cur = self.norm_rough[cur].create_view(&Default::default());
        let nr_prev = self.norm_rough[prev].create_view(&Default::default());
        let result_prev = self.result[prev].create_view(&Default::default());
        let result_cur = self.result[cur].create_view(&Default::default());
        let var_prev = self.final_variance[prev].create_view(&Default::default());
        let var_cur = self.final_variance[cur].create_view(&Default::default());
        let count_prev = self.sample_count[prev].create_view(&Default::default());
        let count_cur = self.sample_count[cur].create_view(&Default::default());
        let avg_cur = self.avg_radiance[cur].create_view(&Default::default());
        let avg_stat = self.avg_radiance[stat].create_view(&Default::default());
        let count_stat = self.sample_count[stat].create_view(&Default::default());
        let reprojected = self
            .reprojected
            .as_ref()
            .unwrap()
            .create_view(&Default::default());
        let reproj_var = self
            .reproj_variance
            .as_ref()
            .unwrap()
            .create_view(&Default::default());
        let prefiltered = self
            .prefiltered
            .as_ref()
            .unwrap()
            .create_view(&Default::default());
        let prefilter_var = self
            .prefilter_variance
            .as_ref()
            .unwrap()
            .create_view(&Default::default());

        let prepare_layout = if is_depth_format(guides.depth.format()) {
            &self.layouts.prepare_depth
        } else {
            &self.layouts.prepare_float
        };
        let prepare_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ffx-reflections prepare"),
            layout: prepare_layout,
            entries: &[
                bind_buf(0, &self.params),
                bind_view(1, &depth_in),
                bind_view(2, &normal),
                bind_view(3, &rough),
                bind_view(4, &depth_cur),
                bind_view(5, &nr_cur),
            ],
        });
        self.run(encoder, "prepare", &prepare_pipe, &prepare_bg, groups);

        let reproject_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ffx-reflections reproject"),
            layout: &self.layouts.reproject,
            entries: &[
                bind_buf(0, &self.params),
                bind_view(1, &depth_cur),
                bind_view(2, &nr_cur),
                bind_view(3, &motion),
                bind_view(4, &radiance),
                bind_view(5, &hit),
                bind_view(6, &result_prev),
                bind_view(7, &depth_prev),
                bind_view(8, &nr_prev),
                bind_view(9, &var_prev),
                bind_view(10, &count_prev),
                wgpu::BindGroupEntry {
                    binding: 11,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                bind_view(12, &reprojected),
                bind_view(13, &reproj_var),
                bind_view(14, &count_cur),
                bind_view(15, &avg_cur),
            ],
        });
        self.run(encoder, "reproject", &reproject_pipe, &reproject_bg, groups);

        let prefilter_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ffx-reflections prefilter"),
            layout: &self.layouts.prefilter,
            entries: &[
                bind_buf(0, &self.params),
                bind_view(1, &depth_cur),
                bind_view(2, &nr_cur),
                bind_view(3, &radiance),
                bind_view(4, &reproj_var),
                bind_view(5, &avg_stat),
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                bind_view(7, &prefiltered),
                bind_view(8, &prefilter_var),
                bind_view(9, &hit),
                bind_view(10, &no_src),
            ],
        });
        self.run(encoder, "prefilter", &prefilter_pipe, &prefilter_bg, groups);

        let resolve_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ffx-reflections resolve"),
            layout: &self.layouts.resolve,
            entries: &[
                bind_buf(0, &self.params),
                bind_view(1, &nr_cur),
                bind_view(2, &prefiltered),
                bind_view(3, &prefilter_var),
                bind_view(4, &count_stat),
                bind_view(5, &avg_stat),
                bind_view(6, &reprojected),
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                bind_view(8, &result_cur),
                bind_view(9, &var_cur),
                bind_view(10, &hit),
                bind_view(11, &no_src),
            ],
        });
        self.run(
            encoder,
            "resolve_temporal",
            &resolve_pipe,
            &resolve_bg,
            groups,
        );

        self.needs_reset = false;
        self.frame = self.frame.wrapping_add(1);
        self.last_variance = Some(cur);
        Ok(())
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

    fn upload_params(&self, camera: FrameCamera) -> wgpu::Buffer {
        let prev_vp = mul(&camera.prev_projection, &camera.prev_view);
        let mut bytes = [0u8; 336];
        write_mat(&mut bytes, 0, &invert(&camera.projection));
        write_mat(&mut bytes, 16, &invert(&camera.view));
        write_mat(&mut bytes, 32, &prev_vp);
        write_u32(&mut bytes, 48, self.width);
        write_u32(&mut bytes, 49, self.height);
        write_f32(&mut bytes, 50, 1.0 / self.width as f32);
        write_f32(&mut bytes, 51, 1.0 / self.height as f32);
        write_f32(&mut bytes, 52, self.opts.motion_vector_scale[0]);
        write_f32(&mut bytes, 53, self.opts.motion_vector_scale[1]);
        write_f32(&mut bytes, 54, 1.0);
        write_f32(&mut bytes, 55, 0.0);
        write_u32(
            &mut bytes,
            56,
            if self.opts.roughness_is_perceptual {
                1
            } else {
                0
            },
        );
        write_f32(&mut bytes, 57, self.opts.temporal_stability_factor);
        write_f32(&mut bytes, 58, self.opts.roughness_threshold);
        write_f32(
            &mut bytes,
            59,
            self.opts.miss_distance.unwrap_or(camera.far),
        );
        write_u32(&mut bytes, 60, 0);
        write_u32(&mut bytes, 61, 0);
        write_u32(&mut bytes, 62, 0);
        write_f32(&mut bytes, 63, 0.0);
        write_u32(
            &mut bytes,
            64,
            if self.opts.preserve_energy { 6 } else { 0 },
        );
        write_mat(&mut bytes, 68, &invert(&camera.prev_projection));
        let params = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ffx-reflections params"),
            size: 336,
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
                label: Some("ffx-reflections prepare depth"),
                entries: &[
                    uni,
                    tex_entry(1, depth),
                    tex_entry(2, uf),
                    tex_entry(3, uf),
                    storage_entry(4, wgpu::TextureFormat::R32Float),
                    storage_entry(5, wgpu::TextureFormat::Rgba16Float),
                ],
            }),
            prepare_float: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("ffx-reflections prepare float"),
                entries: &[
                    uni,
                    tex_entry(1, uf),
                    tex_entry(2, uf),
                    tex_entry(3, uf),
                    storage_entry(4, wgpu::TextureFormat::R32Float),
                    storage_entry(5, wgpu::TextureFormat::Rgba16Float),
                ],
            }),
            reproject: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("ffx-reflections reproject"),
                entries: &[
                    uni,
                    tex_entry(1, uf),
                    tex_entry(2, uf),
                    tex_entry(3, uf),
                    tex_entry(4, uf),
                    tex_entry(5, uf),
                    tex_entry(6, ff),
                    tex_entry(7, uf),
                    tex_entry(8, ff),
                    tex_entry(9, uf),
                    tex_entry(10, uf),
                    sampler_entry(11),
                    storage_entry(12, wgpu::TextureFormat::Rgba16Float),
                    storage_entry(13, wgpu::TextureFormat::R32Float),
                    storage_entry(14, wgpu::TextureFormat::R32Float),
                    storage_entry(15, wgpu::TextureFormat::Rgba16Float),
                ],
            }),
            prefilter: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("ffx-reflections prefilter"),
                entries: &[
                    uni,
                    tex_entry(1, uf),
                    tex_entry(2, uf),
                    tex_entry(3, uf),
                    tex_entry(4, uf),
                    tex_entry(5, ff),
                    sampler_entry(6),
                    storage_entry(7, wgpu::TextureFormat::Rgba16Float),
                    storage_entry(8, wgpu::TextureFormat::R32Float),
                    tex_entry(9, uf),
                    tex_entry(10, uf),
                ],
            }),
            resolve: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("ffx-reflections resolve"),
                entries: &[
                    uni,
                    tex_entry(1, uf),
                    tex_entry(2, uf),
                    tex_entry(3, uf),
                    tex_entry(4, uf),
                    tex_entry(5, ff),
                    tex_entry(6, uf),
                    sampler_entry(7),
                    storage_entry(8, wgpu::TextureFormat::Rgba16Float),
                    storage_entry(9, wgpu::TextureFormat::R32Float),
                    tex_entry(10, uf),
                    tex_entry(11, uf),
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
                "ffx-reflections prepare depth",
                include_str!("shaders/reflections_prepare_depth.wgsl"),
                &layouts.prepare_depth,
            ),
            prepare_float: compute_pipeline(
                device,
                "ffx-reflections prepare float",
                include_str!("shaders/reflections_prepare_float.wgsl"),
                &layouts.prepare_float,
            ),
            reproject: compute_pipeline(
                device,
                "ffx-reflections reproject",
                include_str!("shaders/reflections_reproject.wgsl"),
                &layouts.reproject,
            ),
            prefilter: compute_pipeline(
                device,
                "ffx-reflections prefilter",
                include_str!("shaders/reflections_prefilter.wgsl"),
                &layouts.prefilter,
            ),
            resolve: compute_pipeline(
                device,
                "ffx-reflections resolve",
                include_str!("shaders/reflections_resolve.wgsl"),
                &layouts.resolve,
            ),
        }
    }
}

fn bind_buf(binding: u32, buffer: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: buffer.as_entire_binding(),
    }
}

fn bind_view(binding: u32, view: &wgpu::TextureView) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: wgpu::BindingResource::TextureView(view),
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

fn write_u32(buf: &mut [u8], word: usize, v: u32) {
    buf[word * 4..word * 4 + 4].copy_from_slice(&v.to_le_bytes());
}
