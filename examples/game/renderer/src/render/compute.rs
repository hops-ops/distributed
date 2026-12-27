//! Ordered dispatches that share an encoder and submission. three-rs's
//! standalone ComputeKernel submits a new command buffer on every call.
use super::{GpuApp, GpuBuffer};
use distributed_game_three::wgpu;

pub(super) struct Kernel<const SETS: usize> {
    pipeline: wgpu::ComputePipeline,
    bindings: [wgpu::BindGroup; SETS],
    groups: [u32; 3],
}

impl<const SETS: usize> Kernel<SETS> {
    /// All resources are consecutive buffers in group zero. Infer the
    /// access modes directly from WGSL, including ping-pong storage.
    pub async fn new<const N: usize>(
        gpu: &GpuApp,
        label: &str,
        source: &str,
        buffers: [[&GpuBuffer; N]; SETS],
        groups: [u32; 3],
    ) -> Result<Self, String> {
        let device = &gpu.renderer().device;
        let limit = device.limits().max_compute_workgroups_per_dimension;
        if groups.iter().any(|&n| n > limit) {
            return Err(format!("{label} exceeds compute workgroup limit"));
        }
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(label),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(label),
            layout: None,
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let layout = pipeline.get_bind_group_layout(0);
        let bindings = buffers.map(|set| {
            let entries: [_; N] = std::array::from_fn(|i| wgpu::BindGroupEntry {
                binding: i as u32,
                resource: set[i].buffer.as_entire_binding(),
            });
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &layout,
                entries: &entries,
            })
        });
        if let Some(error) = device.pop_error_scope().await {
            return Err(format!("{label} failed validation: {error}"));
        }
        Ok(Self {
            pipeline,
            bindings,
            groups,
        })
    }

    pub fn run(&self, pass: &mut wgpu::ComputePass, sets: impl IntoIterator<Item = usize>) {
        let [x, y, z] = self.groups;
        pass.set_pipeline(&self.pipeline);
        for i in sets {
            pass.set_bind_group(0, &self.bindings[i], &[]);
            pass.dispatch_workgroups(x, y, z);
        }
    }
}

pub(super) fn submit(gpu: &GpuApp, label: &str, record: impl FnOnce(&mut wgpu::ComputePass)) {
    let renderer = gpu.renderer();
    let mut encoder = renderer.device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some(label),
            timestamp_writes: None,
        });
        record(&mut pass);
    }
    renderer.queue.submit([encoder.finish()]);
}
