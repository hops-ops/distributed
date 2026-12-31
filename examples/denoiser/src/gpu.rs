//! Shared GPU setup for the demo and the native benchmark.

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::JsValue;

use crate::camera::{camera_at, inv_view_proj, moving_sphere, Cam, FAR, NEAR};
use distributed_game_denoiser::{
    FrameCamera, FrameGuides, ReflectionDenoiser, ReflectionInputs, ReflectionOptions,
    ShadowDenoiser, ShadowInputs, ShadowOptions, Size,
};

/// Which signal the demo traces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    /// One-ray shadows.
    Shadows,
    /// One-ray glossy reflections.
    Reflections,
}

/// Adapter description for the page and the benchmark.
#[derive(Clone, Debug)]
pub struct AdapterReport {
    /// Adapter name.
    pub name: String,
    /// Backend, e.g. Metal or BrowserWebGpu.
    pub backend: String,
    /// Device type, e.g. DiscreteGpu or Cpu.
    pub device_type: String,
    /// True when the adapter is a software rasterizer.
    pub software: bool,
}

impl AdapterReport {
    fn from_info(info: wgpu::AdapterInfo) -> Self {
        let mut name = info.name.clone();
        if name.trim().is_empty() {
            name = format!("{} {}", info.driver, info.driver_info)
                .trim()
                .to_string();
        }
        if name.is_empty() {
            name = format!("{:?}", info.backend);
        }
        let blob = format!("{name} {} {}", info.driver, info.driver_info).to_ascii_lowercase();
        let software = matches!(info.device_type, wgpu::DeviceType::Cpu)
            || blob.contains("swiftshader")
            || blob.contains("llvmpipe")
            || name == format!("{:?}", info.backend);
        Self {
            name,
            backend: format!("{:?}", info.backend),
            device_type: format!("{:?}", info.device_type),
            software,
        }
    }
}

/// Per-frame quality numbers.
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameScore {
    /// PSNR of the noisy input against the reference, dB.
    pub noisy_psnr: f32,
    /// PSNR of the denoised output against the reference, dB.
    pub denoised_psnr: f32,
    /// Mean absolute frame-to-frame change of the noisy residual.
    pub noisy_flicker: f32,
    /// Mean absolute frame-to-frame change of the denoised residual.
    pub denoised_flicker: f32,
}

/// Running demo / bench state.
pub struct DemoGpu {
    /// Device.
    pub device: wgpu::Device,
    /// Queue.
    pub queue: wgpu::Queue,
    /// Adapter report.
    pub adapter: AdapterReport,
    width: u32,
    height: u32,
    signal: Signal,
    frame: u32,
    scene_params: wgpu::Buffer,
    guides_bind: wgpu::BindGroup,
    signal_bind: wgpu::BindGroup,
    guides_pipe: wgpu::ComputePipeline,
    noisy_pipe: wgpu::ComputePipeline,
    reference_pipe: wgpu::ComputePipeline,
    depth: wgpu::Texture,
    normal: wgpu::Texture,
    motion: wgpu::Texture,
    rough: wgpu::Texture,
    noisy: wgpu::Texture,
    hit: wgpu::Texture,
    reference: wgpu::Texture,
    shadows: ShadowDenoiser,
    reflections: ReflectionDenoiser,
    prev_cam: Cam,
    metrics_params: wgpu::Buffer,
    metrics_bind: wgpu::BindGroup,
    metrics_pipe: wgpu::ComputePipeline,
    err_noisy: wgpu::Texture,
    err_den: wgpu::Texture,
    partials: wgpu::Buffer,
    partials_read: wgpu::Buffer,
    last_score: FrameScore,
    last_denoise_ms: Option<f64>,
    /// True when the immediately previous frame wrote the residual textures.
    metrics_ready: bool,
}

impl DemoGpu {
    /// Create a device on `adapter` and allocate `width`×`height` targets.
    pub async fn new(
        adapter: wgpu::Adapter,
        width: u32,
        height: u32,
        signal: Signal,
    ) -> Result<Self, String> {
        let info = adapter.get_info();
        let mut features = wgpu::Features::empty();
        if adapter.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            features |= wgpu::Features::TIMESTAMP_QUERY;
        }
        let limits = wgpu::Limits::default();
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("denoiser-demo"),
                required_features: features,
                required_limits: limits,
                memory_hints: wgpu::MemoryHints::Performance,
                trace: wgpu::Trace::Off,
            })
            .await
            .map_err(|e| e.to_string())?;
        device.on_uncaptured_error(Box::new(|err| {
            #[cfg(target_arch = "wasm32")]
            web_sys::console::error_1(&JsValue::from_str(&format!("wgpu: {err}")));
            #[cfg(not(target_arch = "wasm32"))]
            eprintln!("wgpu: {err}");
        }));
        Self::from_device(
            device,
            queue,
            AdapterReport::from_info(info),
            width,
            height,
            signal,
        )
    }

    fn from_device(
        device: wgpu::Device,
        queue: wgpu::Queue,
        adapter: AdapterReport,
        width: u32,
        height: u32,
        signal: Signal,
    ) -> Result<Self, String> {
        let tex = |label: &str, format: wgpu::TextureFormat| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::STORAGE_BINDING
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            })
        };
        let depth = tex("depth", wgpu::TextureFormat::R32Float);
        let normal = tex("normal", wgpu::TextureFormat::Rgba16Float);
        let motion = tex("motion", wgpu::TextureFormat::Rg32Float);
        let rough = tex("rough", wgpu::TextureFormat::R32Float);
        let (noisy_fmt, ref_fmt) = match signal {
            Signal::Shadows => (wgpu::TextureFormat::R32Float, wgpu::TextureFormat::R32Float),
            Signal::Reflections => (
                wgpu::TextureFormat::Rgba16Float,
                wgpu::TextureFormat::Rgba16Float,
            ),
        };
        let noisy = tex("noisy", noisy_fmt);
        let hit = tex("hit", wgpu::TextureFormat::R32Float);
        let reference = tex("reference", ref_fmt);
        let (guides_src, signal_src) = match signal {
            Signal::Shadows => (
                include_str!("shadow_guides.wgsl"),
                include_str!("shadow_scene.wgsl"),
            ),
            Signal::Reflections => (
                include_str!("reflection_guides.wgsl"),
                include_str!("reflection_scene.wgsl"),
            ),
        };
        let guides_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("guides"),
            source: wgpu::ShaderSource::Wgsl(guides_src.into()),
        });
        let signal_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("signal"),
            source: wgpu::ShaderSource::Wgsl(signal_src.into()),
        });
        let guides_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("guides"),
            entries: &[
                uniform(0),
                storage(1, wgpu::TextureFormat::R32Float),
                storage(2, wgpu::TextureFormat::Rgba16Float),
                storage(3, wgpu::TextureFormat::Rg32Float),
                storage(4, wgpu::TextureFormat::R32Float),
            ],
        });
        let signal_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("signal"),
            entries: &[
                uniform(0),
                storage(1, noisy_fmt),
                storage(2, wgpu::TextureFormat::R32Float),
                storage(3, ref_fmt),
            ],
        });
        let guides_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("guides"),
            bind_group_layouts: &[&guides_layout],
            push_constant_ranges: &[],
        });
        let signal_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("signal"),
            bind_group_layouts: &[&signal_layout],
            push_constant_ranges: &[],
        });
        let guides_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("scene guides"),
            layout: Some(&guides_pl),
            module: &guides_module,
            entry_point: Some("guides"),
            compilation_options: Default::default(),
            cache: None,
        });
        let noisy_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("scene noisy"),
            layout: Some(&signal_pl),
            module: &signal_module,
            entry_point: Some("noisy"),
            compilation_options: Default::default(),
            cache: None,
        });
        let reference_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("scene reference"),
            layout: Some(&signal_pl),
            module: &signal_module,
            entry_point: Some("reference"),
            compilation_options: Default::default(),
            cache: None,
        });
        let scene_params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("scene params"),
            size: 256,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let gv: Vec<_> = [&depth, &normal, &motion, &rough]
            .iter()
            .map(|t| t.create_view(&Default::default()))
            .collect();
        let sv: Vec<_> = [&noisy, &hit, &reference]
            .iter()
            .map(|t| t.create_view(&Default::default()))
            .collect();
        let guides_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("guides"),
            layout: &guides_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: scene_params.as_entire_binding(),
                },
                view_entry(1, &gv[0]),
                view_entry(2, &gv[1]),
                view_entry(3, &gv[2]),
                view_entry(4, &gv[3]),
            ],
        });
        let signal_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("signal"),
            layout: &signal_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: scene_params.as_entire_binding(),
                },
                view_entry(1, &sv[0]),
                view_entry(2, &sv[1]),
                view_entry(3, &sv[2]),
            ],
        });

        let mut shadows =
            ShadowDenoiser::new(device.clone(), queue.clone(), ShadowOptions::default());
        let mut reflections =
            ReflectionDenoiser::new(device.clone(), queue.clone(), ReflectionOptions::default());
        shadows
            .configure(Size { width, height })
            .map_err(|e| e.to_string())?;
        reflections
            .configure(Size { width, height })
            .map_err(|e| e.to_string())?;

        let err_noisy = tex("err noisy", wgpu::TextureFormat::R32Float);
        let err_den = tex("err den", wgpu::TextureFormat::R32Float);
        let groups = width.div_ceil(16) * height.div_ceil(16);
        let partials = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("metrics partials"),
            size: u64::from(groups) * 3 * 16,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let partials_read = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("metrics read"),
            size: u64::from(groups) * 3 * 16,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let metrics_params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("metrics params"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let metrics_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("metrics"),
            source: wgpu::ShaderSource::Wgsl(include_str!("metrics.wgsl").into()),
        });
        let metrics_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("metrics"),
            entries: &[
                uniform(0),
                sampled(1),
                sampled(2),
                sampled(3),
                sampled(4),
                storage_rw(5, wgpu::TextureFormat::R32Float),
                storage_rw(6, wgpu::TextureFormat::R32Float),
                wgpu::BindGroupLayoutEntry {
                    binding: 7,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let metrics_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("metrics"),
            bind_group_layouts: &[&metrics_layout],
            push_constant_ranges: &[],
        });
        let metrics_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("metrics"),
            layout: Some(&metrics_pl),
            module: &metrics_module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let den_placeholder = match signal {
            Signal::Shadows => shadows.output().expect("configured").clone(),
            Signal::Reflections => {
                // First dispatch hasn't run; bind the noisy texture until then.
                noisy.clone()
            }
        };
        let metrics_bind = make_metrics_bind(
            &device,
            &metrics_layout,
            &metrics_params,
            &noisy,
            &den_placeholder,
            &reference,
            &depth,
            &err_noisy,
            &err_den,
            &partials,
        );

        let aspect = width as f32 / height as f32;
        Ok(Self {
            device,
            queue,
            adapter,
            width,
            height,
            signal,
            frame: 0,
            scene_params,
            guides_bind,
            signal_bind,
            guides_pipe,
            noisy_pipe,
            reference_pipe,
            depth,
            normal,
            motion,
            rough,
            noisy,
            hit,
            reference,
            shadows,
            reflections,
            prev_cam: camera_at(0, aspect),
            metrics_params,
            metrics_bind,
            metrics_pipe,
            err_noisy,
            err_den,
            partials,
            partials_read,
            last_score: FrameScore::default(),
            last_denoise_ms: None,
            metrics_ready: false,
        })
    }

    /// Working size.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Current signal textures for the three panels.
    #[must_use]
    pub fn panels(&self) -> (&wgpu::Texture, &wgpu::Texture, &wgpu::Texture) {
        let den = match self.signal {
            Signal::Shadows => self.shadows.output().unwrap_or(&self.noisy),
            Signal::Reflections => self.reflections.output().unwrap_or(&self.noisy),
        };
        (&self.noisy, den, &self.reference)
    }

    /// Read one panel as sRGB RGBA8 for a 2D canvas blit.
    pub async fn panel_rgba(&self, which: u32) -> Result<Vec<u8>, String> {
        let (noisy, den, reference) = self.panels();
        let tex = match which {
            0 => noisy,
            1 => den,
            _ => reference,
        };
        let raw = read_texture_f32(&self.device, &self.queue, tex, self.width, self.height).await?;
        let depth = if self.signal == Signal::Shadows {
            Some(
                read_texture_f32(
                    &self.device,
                    &self.queue,
                    &self.depth,
                    self.width,
                    self.height,
                )
                .await?,
            )
        } else {
            None
        };
        let hdr = self.signal == Signal::Reflections;
        let mut out = vec![0u8; (self.width * self.height * 4) as usize];
        for i in 0..(self.width * self.height) as usize {
            let sky = depth
                .as_ref()
                .is_some_and(|d| d[i * 4] <= 0.0 || d[i * 4] >= 1.0);
            let (r, g, b) = if sky {
                (1.0, 1.0, 1.0)
            } else if hdr {
                let tm = |x: f32| {
                    let y = x.max(0.0);
                    (y / (1.0 + y)).powf(1.0 / 2.2)
                };
                (tm(raw[i * 4]), tm(raw[i * 4 + 1]), tm(raw[i * 4 + 2]))
            } else {
                let v = raw[i * 4].clamp(0.0, 1.0).powf(1.0 / 2.2);
                (v, v, v)
            };
            out[i * 4] = (r * 255.0) as u8;
            out[i * 4 + 1] = (g * 255.0) as u8;
            out[i * 4 + 2] = (b * 255.0) as u8;
            out[i * 4 + 3] = 255;
        }
        Ok(out)
    }

    /// Last quality score.
    #[must_use]
    pub fn score(&self) -> FrameScore {
        self.last_score
    }

    /// Last denoiser GPU time in milliseconds, if timestamps worked.
    #[must_use]
    pub fn denoise_ms(&self) -> Option<f64> {
        self.last_denoise_ms
    }

    /// Reset temporal history.
    pub fn reset(&mut self) {
        self.shadows.reset_history();
        self.reflections.reset_history();
        self.frame = 0;
        self.metrics_ready = false;
    }

    /// Trace, denoise and score one frame. `spp` is the reference sample count.
    pub async fn step(&mut self, spp: u32, score: bool) -> Result<(), String> {
        let aspect = self.width as f32 / self.height as f32;
        let cam = camera_at(self.frame, aspect);
        let prev = if self.frame == 0 { cam } else { self.prev_cam };
        self.write_scene(cam, prev, spp);
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("demo frame"),
            });
        let groups = (self.width.div_ceil(8), self.height.div_ceil(8));
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("guides"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.guides_pipe);
            pass.set_bind_group(0, &self.guides_bind, &[]);
            pass.dispatch_workgroups(groups.0, groups.1, 1);
        }
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("noisy"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.noisy_pipe);
            pass.set_bind_group(0, &self.signal_bind, &[]);
            pass.dispatch_workgroups(groups.0, groups.1, 1);
        }
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("reference"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.reference_pipe);
            pass.set_bind_group(0, &self.signal_bind, &[]);
            pass.dispatch_workgroups(groups.0, groups.1, 1);
        }
        self.queue.submit(Some(encoder.finish()));

        let camera = FrameCamera {
            view: cam.view,
            projection: cam.proj,
            prev_view: prev.view,
            prev_projection: prev.proj,
            near: NEAR,
            far: FAR,
            position: Some(cam.eye),
            reversed_depth: false,
        };
        let guides = FrameGuides {
            depth: &self.depth,
            normal: &self.normal,
            motion: &self.motion,
            roughness: Some(&self.rough),
        };
        match self.signal {
            Signal::Shadows => {
                self.shadows
                    .dispatch(
                        ShadowInputs {
                            visibility: &self.noisy,
                        },
                        guides,
                        camera,
                    )
                    .map_err(|e| e.to_string())?;
                self.last_denoise_ms = self.read_shadow_timings().await;
            }
            Signal::Reflections => {
                self.reflections
                    .dispatch(
                        ReflectionInputs {
                            radiance: &self.noisy,
                            hit_distance: &self.hit,
                        },
                        guides,
                        camera,
                    )
                    .map_err(|e| e.to_string())?;
                self.last_denoise_ms = self.read_reflection_timings().await;
            }
        }

        if score {
            self.run_metrics().await?;
            self.metrics_ready = true;
        } else {
            self.metrics_ready = false;
        }
        self.prev_cam = cam;
        self.frame = self.frame.wrapping_add(1);
        Ok(())
    }

    async fn read_shadow_timings(&mut self) -> Option<f64> {
        let (buffer, n) = self.shadows.timestamp_readback()?;
        if n == 0 {
            return None;
        }
        let buffer = buffer.clone();
        let bytes = map_bytes(&self.device, &buffer, u64::from(n) * 16)
            .await
            .ok()?;
        self.shadows.publish_timings(&bytes);
        self.shadows.gpu_timings().total_ms()
    }

    async fn read_reflection_timings(&mut self) -> Option<f64> {
        let (buffer, n) = self.reflections.timestamp_readback()?;
        if n == 0 {
            return None;
        }
        let buffer = buffer.clone();
        let bytes = map_bytes(&self.device, &buffer, u64::from(n) * 16)
            .await
            .ok()?;
        self.reflections.publish_timings(&bytes);
        self.reflections.gpu_timings().total_ms()
    }

    fn write_scene(&self, cam: Cam, prev: Cam, spp: u32) {
        let mut bytes = [0u8; 256];
        write_mat(&mut bytes, 0, &inv_view_proj(&cam));
        write_mat(
            &mut bytes,
            16,
            &distributed_game_denoiser::mul(&cam.proj, &cam.view),
        );
        write_mat(
            &mut bytes,
            32,
            &distributed_game_denoiser::mul(&prev.proj, &prev.view),
        );
        write_f32(&mut bytes, 48, cam.eye[0]);
        write_f32(&mut bytes, 49, cam.eye[1]);
        write_f32(&mut bytes, 50, cam.eye[2]);
        write_u32(&mut bytes, 51, self.frame);
        write_u32(&mut bytes, 52, self.width);
        write_u32(&mut bytes, 53, self.height);
        write_u32(&mut bytes, 54, spp.max(1));
        write_u32(&mut bytes, 55, 0);
        let moving = moving_sphere(self.frame);
        let prev_moving = moving_sphere(self.frame.saturating_sub(1));
        for i in 0..4 {
            write_f32(&mut bytes, 56 + i, moving[i]);
            write_f32(&mut bytes, 60 + i, prev_moving[i]);
        }
        self.queue.write_buffer(&self.scene_params, 0, &bytes);
    }

    async fn run_metrics(&mut self) -> Result<(), String> {
        let den = match self.signal {
            Signal::Shadows => self.shadows.output().ok_or("no shadow output")?.clone(),
            Signal::Reflections => self
                .reflections
                .output()
                .ok_or("no reflection output")?
                .clone(),
        };
        let layout = self.metrics_pipe.get_bind_group_layout(0);
        self.metrics_bind = make_metrics_bind(
            &self.device,
            &layout,
            &self.metrics_params,
            &self.noisy,
            &den,
            &self.reference,
            &self.depth,
            &self.err_noisy,
            &self.err_den,
            &self.partials,
        );
        let mut params = [0u8; 16];
        write_u32(&mut params, 0, self.width);
        write_u32(&mut params, 1, self.height);
        write_u32(
            &mut params,
            2,
            if self.signal == Signal::Shadows { 0 } else { 1 },
        );
        write_u32(&mut params, 3, if self.metrics_ready { 1 } else { 0 });
        self.queue.write_buffer(&self.metrics_params, 0, &params);
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("metrics"),
            });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("metrics"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.metrics_pipe);
            pass.set_bind_group(0, &self.metrics_bind, &[]);
            pass.dispatch_workgroups(self.width.div_ceil(16), self.height.div_ceil(16), 1);
        }
        let bytes = u64::from(self.width.div_ceil(16) * self.height.div_ceil(16)) * 3 * 16;
        encoder.copy_buffer_to_buffer(&self.partials, 0, &self.partials_read, 0, bytes);
        self.queue.submit(Some(encoder.finish()));
        let slice = self.partials_read.slice(0..bytes);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = self.device.poll(wgpu::PollType::Wait);
            rx.recv()
                .map_err(|e| e.to_string())?
                .map_err(|e| e.to_string())?;
        }
        #[cfg(target_arch = "wasm32")]
        {
            // WebGPU delivers map callbacks from the browser event loop.
            loop {
                let _ = self.device.poll(wgpu::PollType::Poll);
                match rx.try_recv() {
                    Ok(result) => {
                        result.map_err(|e| e.to_string())?;
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        yield_to_browser().await;
                    }
                    Err(e) => return Err(e.to_string()),
                }
            }
        }
        let data = slice.get_mapped_range();
        let score = reduce_metrics(&data, self.signal);
        drop(data);
        self.partials_read.unmap();
        self.last_score = score?;
        Ok(())
    }
}

fn reduce_metrics(data: &[u8], signal: Signal) -> Result<FrameScore, String> {
    let mut noisy_mse = 0.0f32;
    let mut den_mse = 0.0f32;
    let mut n = 0.0f32;
    let mut noisy_f = 0.0f32;
    let mut den_f = 0.0f32;
    let mut nf = 0.0f32;
    let mut bad_in = 0.0f32;
    let mut bad_out = 0.0f32;
    let mut i = 0;
    while i + 48 <= data.len() {
        let a = read_vec4(data, i);
        let b = read_vec4(data, i + 16);
        noisy_mse += a[0];
        den_mse += a[1];
        noisy_f += a[2];
        den_f += a[3];
        n += b[0];
        nf += b[1];
        bad_in += b[2];
        bad_out += b[3];
        i += 48;
    }
    if bad_in > 0.0 || bad_out > 0.0 {
        return Err(format!(
            "non-finite samples: input {bad_in}, denoised {bad_out}"
        ));
    }
    let psnr = |mse: f32, count: f32| {
        if count <= 0.0 {
            0.0
        } else {
            let m = (mse / count).max(1e-12);
            10.0 * (1.0 / m).log10()
        }
    };
    let _ = signal;
    Ok(FrameScore {
        noisy_psnr: psnr(noisy_mse, n),
        denoised_psnr: psnr(den_mse, n),
        noisy_flicker: if nf > 0.0 { noisy_f / nf } else { 0.0 },
        denoised_flicker: if nf > 0.0 { den_f / nf } else { 0.0 },
    })
}

fn read_vec4(data: &[u8], off: usize) -> [f32; 4] {
    let mut o = [0.0; 4];
    for i in 0..4 {
        o[i] = f32::from_le_bytes(data[off + i * 4..off + i * 4 + 4].try_into().unwrap());
    }
    o
}

#[allow(clippy::too_many_arguments)]
fn make_metrics_bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    params: &wgpu::Buffer,
    noisy: &wgpu::Texture,
    den: &wgpu::Texture,
    reference: &wgpu::Texture,
    depth: &wgpu::Texture,
    err_noisy: &wgpu::Texture,
    err_den: &wgpu::Texture,
    partials: &wgpu::Buffer,
) -> wgpu::BindGroup {
    let nv = noisy.create_view(&Default::default());
    let dv = den.create_view(&Default::default());
    let rv = reference.create_view(&Default::default());
    let zv = depth.create_view(&Default::default());
    let ev = err_noisy.create_view(&Default::default());
    let fv = err_den.create_view(&Default::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("metrics"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: params.as_entire_binding(),
            },
            view_entry(1, &nv),
            view_entry(2, &dv),
            view_entry(3, &rv),
            view_entry(4, &zv),
            view_entry(5, &ev),
            view_entry(6, &fv),
            wgpu::BindGroupEntry {
                binding: 7,
                resource: partials.as_entire_binding(),
            },
        ],
    })
}

fn uniform(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn sampled(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn storage(binding: u32, format: wgpu::TextureFormat) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::StorageTexture {
            access: wgpu::StorageTextureAccess::WriteOnly,
            format,
            view_dimension: wgpu::TextureViewDimension::D2,
        },
        count: None,
    }
}

fn storage_rw(binding: u32, format: wgpu::TextureFormat) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::StorageTexture {
            access: wgpu::StorageTextureAccess::ReadWrite,
            format,
            view_dimension: wgpu::TextureViewDimension::D2,
        },
        count: None,
    }
}

fn view_entry(binding: u32, view: &wgpu::TextureView) -> wgpu::BindGroupEntry<'_> {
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

async fn read_texture_f32(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    width: u32,
    height: u32,
) -> Result<Vec<f32>, String> {
    let bpp = match texture.format() {
        wgpu::TextureFormat::R32Float => 4u32,
        wgpu::TextureFormat::Rgba16Float => 8u32,
        other => return Err(format!("unsupported panel format {other:?}")),
    };
    let bytes_per_row = (width * bpp).div_ceil(256) * 256;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("panel read"),
        size: u64::from(bytes_per_row * height),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("panel read"),
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bytes_per_row),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    queue.submit(Some(encoder.finish()));
    let bytes = map_bytes(device, &buffer, u64::from(bytes_per_row * height)).await?;
    let mut out = vec![0.0f32; (width * height * 4) as usize];
    for y in 0..height {
        let row = &bytes[(y * bytes_per_row) as usize..];
        for x in 0..width {
            let i = (y * width + x) as usize;
            if bpp == 4 {
                let o = (x * 4) as usize;
                out[i * 4] = f32::from_le_bytes(row[o..o + 4].try_into().unwrap());
            } else {
                for c in 0..4u32 {
                    let o = ((x * 4 + c) * 2) as usize;
                    let bits = u16::from_le_bytes([row[o], row[o + 1]]);
                    out[i * 4 + c as usize] = half::f16::from_bits(bits).to_f32();
                }
            }
        }
    }
    Ok(out)
}

async fn map_bytes(
    device: &wgpu::Device,
    buffer: &wgpu::Buffer,
    size: u64,
) -> Result<Vec<u8>, String> {
    let slice = buffer.slice(0..size);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = device.poll(wgpu::PollType::Wait);
        rx.recv()
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_arch = "wasm32")]
    {
        loop {
            let _ = device.poll(wgpu::PollType::Poll);
            match rx.try_recv() {
                Ok(result) => {
                    result.map_err(|e| e.to_string())?;
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => yield_to_browser().await,
                Err(e) => return Err(e.to_string()),
            }
        }
    }
    let data = slice.get_mapped_range().to_vec();
    buffer.unmap();
    Ok(data)
}

#[cfg(target_arch = "wasm32")]
pub async fn yield_to_browser() {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let window = web_sys::window().expect("window");
        let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 0);
    });
    let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
}

/// Request the high-performance adapter and keep the instance that created it.
pub async fn request_adapter() -> Result<(wgpu::Instance, wgpu::Adapter), String> {
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
        })
        .await
        .map_err(|e| e.to_string())?;
    Ok((instance, adapter))
}
