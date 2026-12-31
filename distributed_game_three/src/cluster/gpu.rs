//! Persistent storage and GPU assignment. All materials of a view share this
//! buffer. Updating a view does not change the binding layout or its handles.

use super::{Frame, GRID, STORAGE_BYTES};
use three_rs_wasm::{
    compute::{BufferAccess, GpuBuffer},
    renderer::Renderer,
    Error,
};

const PASS: &str = "local light clusters";

/// One reusable set of GPU light records and cell indices.
pub struct LightGrid {
    input: GpuBuffer,
    assign: wgpu::ComputePipeline,
    bindings: wgpu::BindGroup,
}

impl LightGrid {
    /// Allocate storage and validate the assignment kernel once per view.
    ///
    /// # Errors
    /// Returns a device error if storage or pipeline creation fails.
    pub async fn new(renderer: &Renderer) -> Result<Self, Error> {
        let device = &renderer.device;
        let input = GpuBuffer::zeroed(renderer, STORAGE_BYTES as u64, BufferAccess::Read)?;
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(PASS),
            source: wgpu::ShaderSource::Wgsl(super::assignment_shader().into()),
        });
        let assign = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(PASS),
            layout: None,
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(PASS),
            layout: &assign.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: input.buffer.as_entire_binding(),
            }],
        });
        if let Some(err) = device.pop_error_scope().await {
            return Err(Error::Gpu(err.to_string()));
        }
        Ok(Self {
            input,
            assign,
            bindings,
        })
    }

    /// Read-only application binding for [`super::shader`].
    #[must_use]
    pub fn buffer(&self) -> &GpuBuffer {
        &self.input
    }

    /// Update the light records and add the assignment work to an existing
    /// command buffer. Submit it before drawing or writing the next view.
    ///
    /// # Errors
    /// Returns an error if the frame is unprepared or its upload fails.
    pub fn encode(
        &self,
        renderer: &Renderer,
        frame: &Frame,
        encoder: &mut wgpu::CommandEncoder,
    ) -> Result<(), Error> {
        self.upload(renderer, frame)?;
        if !frame.direct() {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some(PASS),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.assign);
            pass.set_bind_group(0, &self.bindings, &[]);
            pass.dispatch_workgroups(1, GRID[0] as u32, GRID[1] as u32);
        }
        Ok(())
    }

    fn upload(&self, renderer: &Renderer, frame: &Frame) -> Result<(), Error> {
        if frame.packed().is_empty() {
            return Err(Error::Invalid(
                "call Frame::prepare before uploading the light grid",
            ));
        }
        self.input.write(renderer, 0, frame.packed())
    }

    /// Upload only active records and submit assignment if necessary.
    /// Must run before drawing the scene.
    ///
    /// # Errors
    /// Returns an error if the frame is unprepared or its upload fails.
    pub fn update(&self, renderer: &Renderer, frame: &Frame) -> Result<(), Error> {
        if frame.direct() {
            return self.upload(renderer, frame);
        }
        let mut encoder = renderer
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some(PASS) });
        self.encode(renderer, frame, &mut encoder)?;
        renderer.queue.submit([encoder.finish()]);
        Ok(())
    }
}
